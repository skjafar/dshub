/* Runs the real datastream.c on the PC. Each line of stdin is "task type
 * address value"; task 1 is TCP, 2 is UDP, 3 is the control panel. Type -1
 * tells the library that the client of the task left. Each reply is one line:
 * "status address value owner". */
#include <stdio.h>
#include <string.h>
#include <math.h>
#include "datastream.h"
#include "dsRegisters.h"
#include "dsParameters.h"
int mock_mutex_taken;
static TaskHandle_t current;
TaskHandle_t xTaskGetCurrentTaskHandle(void) { return current; }
bool dsRegisterValidateCallback(uint16_t a, uint32_t v) { return !(a == 14 && (int32_t)v < 0); }
bool dsParameterValidateCallback(uint16_t a, uint32_t v)
{
    float f; memcpy(&f, &v, 4);
    if (a >= 6 && a <= 17) return isfinite(f) && f >= 0 && !(a >= 15 && f == 0);
    return a > 21 || (int32_t)v > 0;
}
int main(void)
{
    int task, type; unsigned address; long long value;
    dsInitialize();
    dsRegisterControlTask((TaskHandle_t)1, ds_control_TCP_DATASTREAM, "TCP");
    dsRegisterControlTask((TaskHandle_t)2, ds_control_UDP_DATASTREAM, "UDP");
    dsRegisterControlTask((TaskHandle_t)3, 103, "Panel");
    while (scanf("%d %d %u %lld", &task, &type, &address, &value) == 4) {
        dsRxPacket rx; dsTxPacket tx;
        memset(&rx, 0, sizeof rx); memset(&tx, 0x55, sizeof tx);
        current = (TaskHandle_t)(intptr_t)task;
        if (type < 0) { dsControlClientLost(); printf("lost 0 0 %u\n", (unsigned)SYS_REGS.byName.CONTROL_INTERFACE); continue; }
        rx.contents.type = type; rx.contents.address = address; rx.contents.value = (uint32_t)value;
        dsProcessPacket(&rx, &tx);
        printf("%d %u %d %u\n", tx.contents.status, tx.contents.address, (int32_t)tx.contents.value, (unsigned)SYS_REGS.byName.CONTROL_INTERFACE);
    }
    return 0;
}
