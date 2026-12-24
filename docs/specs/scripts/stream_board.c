/*
 * A stream device for this computer, with the channels of the SCE-CC source
 * "ADC": 16 channels at 48 kHz. It calls the stream core of the datastream
 * library (get_stream_boards.sh builds it), so it is a check of DSHub that
 * does not use DSHub code.
 *
 * Usage: stream_board PORT      (it listens on 127.0.0.1 only)
 *
 * Values of frame i:
 *   ADC0..ADC7           I32   i * 8 + c - 100000 (scale 1e-5)
 *   VIN, VOUT, VOUT_REF,
 *   P, I, FF, DUTY       F32   (i mod 4800) * 0.25 + c
 *   FLAGS                U32   (i / 64) mod 16, and (i / 4096) mod 7 in bits 8..11
 *
 * Commands on the standard input, one on each line:
 *   gap N      the source skips N frames (gap_frames)
 *   drop N     the device does not send the next N packets (packets_dropped_tx)
 *   lose N     the next N packets get lost on the network (no counter)
 *   freeze | stop | run     the state of the source; frozen and stopped add no frames
 *   scale X    a new scale for ADC0..ADC7 (descriptor change)
 *   quit
 */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#include "dsStream.h"

enum { CHANNELS = 16, RATE = 48000, KEEP = 8192 };

static int sock;
static uint64_t head;               /* index after the newest frame */
static uint64_t hole_from, hole_to; /* the frames that the source skipped */
static unsigned drop, lose;

static uint32_t sample(uint64_t i, int c)
{
    if (c < 8)
        return (uint32_t)(i * 8 + (uint64_t)c) - 100000u;
    if (c < 15) {
        float value = (float)(i % 4800) * 0.25f + (float)c;
        uint32_t word;
        memcpy(&word, &value, sizeof word);
        return word;
    }
    return (uint32_t)((i / 64) % 16 | ((i / 4096) % 7) << 8);
}

static uint32_t read_frames(void *ctx, uint64_t index, void *dst, uint32_t max, uint64_t *first)
{
    (void)ctx;
    if (head > KEEP && index < head - KEEP)
        index = head - KEEP;
    if (index >= hole_from && index < hole_to)
        index = hole_to;
    uint64_t end = index < hole_from ? hole_from : head;
    if (end > head)
        end = head;
    if (index >= end)
        return 0;
    uint32_t count = end - index < max ? (uint32_t)(end - index) : max;
    uint32_t *out = dst;
    for (uint32_t k = 0; k < count; k++)
        for (int c = 0; c < CHANNELS; c++)
            *out++ = sample(index + k, c);
    *first = index;
    return count;
}

static uint64_t newest(void *ctx)
{
    (void)ctx;
    return head;
}

#define ADC(n) {"ADC" #n, "V", DS_ST_I32, 1e-5f, 0.0f}
static ds_stream_channel_t channels[CHANNELS] = {
    ADC(0), ADC(1), ADC(2), ADC(3), ADC(4), ADC(5), ADC(6), ADC(7),
    {"VIN", "V", DS_ST_F32, 1, 0},  {"VOUT", "V", DS_ST_F32, 1, 0},
    {"VOUT_REF", "V", DS_ST_F32, 1, 0},
    {"P", "", DS_ST_F32, 1, 0},     {"I", "", DS_ST_F32, 1, 0},
    {"FF", "", DS_ST_F32, 1, 0},    {"DUTY", "", DS_ST_F32, 1, 0},
    {"FLAGS", "", DS_ST_U32, 1, 0},
};
static ds_stream_source_t source = {1, "ADC", CHANNELS, RATE, channels, read_frames, newest, NULL};

static int32_t send_packet(const dsSockaddr_t *to, const void *data, size_t length)
{
    if (drop > 0) {
        drop--;
        return -1;
    }
    if (lose > 0) {
        lose--;
        return (int32_t)length;
    }
    struct sockaddr_in address = {.sin_family = AF_INET, .sin_port = to->sin_port};
    address.sin_addr.s_addr = to->sin_address.ulIP_IPv4;
    return (int32_t)sendto(sock, data, length, MSG_DONTWAIT, (struct sockaddr *)&address, sizeof address);
}

static uint64_t micros(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000 + (uint64_t)t.tv_nsec / 1000;
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        fprintf(stderr, "usage: stream_board PORT\n");
        return 2;
    }
    sock = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in own = {.sin_family = AF_INET, .sin_port = htons((uint16_t)atoi(argv[1]))};
    own.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(sock, (struct sockaddr *)&own, sizeof own) < 0) {
        perror("bind");
        return 1;
    }
    fcntl(STDIN_FILENO, F_SETFL, O_NONBLOCK);
    int handle = dsStreamRegisterSource(&source);
    dsStreamCoreInit(send_packet);
    printf("stream_board: port %s, source 1 ADC, 16 channels at %d Hz\n", argv[1], RATE);
    fflush(stdout);

    uint64_t start = micros(), last = start, credit = 0;
    int running = 1;
    char line[64];
    size_t used = 0;
    for (;;) {
        uint64_t now = micros();
        if (running)
            credit += (now - last) * RATE;
        last = now;
        head += credit / 1000000;
        credit %= 1000000;
        uint32_t ms = (uint32_t)((now - start) / 1000);

        char c;
        while (read(STDIN_FILENO, &c, 1) == 1) {
            if (c != '\n') {
                if (used < sizeof line - 1)
                    line[used++] = c;
                continue;
            }
            line[used] = 0;
            used = 0;
            double value = 0;
            char word[16] = "";
            sscanf(line, "%15s %lf", word, &value);
            if (!strcmp(word, "gap")) {
                hole_from = head;
                head += (uint64_t)value;
                hole_to = head;
            } else if (!strcmp(word, "drop")) {
                drop = (unsigned)value;
            } else if (!strcmp(word, "lose")) {
                lose = (unsigned)value;
            } else if (!strcmp(word, "scale")) {
                for (int k = 0; k < 8; k++)
                    channels[k].scale = (float)value;
                dsStreamDescriptorChanged(handle);
            } else if (!strcmp(word, "freeze") || !strcmp(word, "stop") || !strcmp(word, "run")) {
                running = word[0] == 'r';
                dsStreamSetState(handle, running ? DS_SRC_RUNNING : word[0] == 'f' ? DS_SRC_FROZEN : DS_SRC_STOPPED);
            } else if (!strcmp(word, "quit")) {
                return 0;
            }
        }

        uint8_t rx[64], tx[DS_STREAM_MAX_PAYLOAD];
        struct sockaddr_in from;
        socklen_t size = sizeof from;
        ssize_t n;
        while ((n = recvfrom(sock, rx, sizeof rx, MSG_DONTWAIT, (struct sockaddr *)&from, &size)) >= 0) {
            dsSockaddr_t host;
            memset(&host, 0, sizeof host);
            host.sin_port = from.sin_port;
            host.sin_address.ulIP_IPv4 = from.sin_addr.s_addr;
            size_t length = dsStreamCoreControl(rx, (size_t)n, &host, tx, sizeof tx, ms);
            if (length > 0)
                sendto(sock, tx, length, 0, (struct sockaddr *)&from, size);
            size = sizeof from;
        }
        while (dsStreamCorePoll(ms)) {
        }
        nanosleep(&(struct timespec){0, 1000000}, NULL);
    }
}
