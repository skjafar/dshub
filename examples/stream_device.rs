//! A test device for the data stream, with the channels of the SCE-CC source
//! "ADC": 16 channels at 48 kHz. It is written from the protocol document and
//! uses no DSHub code, so an error in the DSHub protocol code cannot hide.
//! `tests/stream.rs` uses it as a module.
//!
//! `cargo run --example stream_device -- [PORT]` listens on 127.0.0.1. The
//! standard input accepts one command on each line:
//!
//! | Command | Effect |
//! |---|---|
//! | `gap N` | the source skips N frames |
//! | `drop N` | the device does not send N packets, and counts them |
//! | `lose N` | the network loses N packets |
//! | `double`, `late`, `bad` | the next packet comes two times, after its successor, or damaged |
//! | `freeze`, `stop`, `run` | the state of the source |
//! | `scale X` | a new scale for ADC0..ADC7 |
//! | `ignore KIND N` | no reply to the next N requests of this kind (1 to 5) |
//! | `refuse KIND STATUS` | the next request of this kind gets this status |
//! | `silent 1`, `silent 0` | the device is off, or on again |
//! | `restart` | the device starts again: no subscriber, index 0 |
#![allow(dead_code)]
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const CHANNELS: usize = 16;
pub const RATE: u64 = 48_000;
const NAMES: [&str; CHANNELS] = [
    "ADC0", "ADC1", "ADC2", "ADC3", "ADC4", "ADC5", "ADC6", "ADC7", "VIN", "VOUT", "VOUT_REF", "P",
    "I", "FF", "DUTY", "FLAGS",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fault {
    Gap(u64),
    Drop(u32),
    Lose(u32),
    Double,
    Late,
    Bad,
    /// The state of the source: 0 running, 1 frozen, 2 stopped.
    State(u8),
    Scale(f32),
    Ignore(u8, u32),
    Refuse(u8, u8),
    Silent(bool),
    Restart,
    End,
}

/// What a test can see of the device.
#[derive(Default)]
pub struct Seen {
    pub renewals: AtomicU32,
    /// DESCRIBE and SUBSCRIBE requests.
    pub requests: AtomicU32,
    pub subscribed: AtomicBool,
    /// SUBSCRIBE requests with the reply OK.
    pub subscriptions: AtomicU32,
}

pub struct Device {
    pub address: SocketAddr,
    pub seen: Arc<Seen>,
    faults: mpsc::Sender<Fault>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Device {
    /// Starts a device on 127.0.0.1. Port 0 selects a free port.
    pub fn start(port: u16) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(("127.0.0.1", port))?;
        // Make the table before the clock of the device starts.
        sample(0, 0);
        socket.set_nonblocking(true)?;
        let address = socket.local_addr()?;
        let seen = Arc::new(Seen::default());
        let (faults, commands) = mpsc::channel();
        let mut board = Board::new(socket, seen.clone());
        let thread = std::thread::spawn(move || board.run(&commands));
        Ok(Self {
            address,
            seen,
            faults,
            thread: Some(thread),
        })
    }
    pub fn fault(&self, fault: Fault) {
        let _ = self.faults.send(fault);
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.fault(Fault::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A number from 0 to 1 that depends only on the frame and the channel.
fn noise(index: u64, channel: usize) -> f32 {
    let mut x = index.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (channel as u64) << 56;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (x >> 40) as f32 / (1u32 << 24) as f32
}

/// The sample of channel `c` in frame `index`, as it is sent.
///
/// All signals repeat after one second, so they come from a table: a debug
/// build is then fast enough for many devices at the same time.
pub fn sample(index: u64, c: usize) -> u32 {
    static SECOND: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    let second = SECOND.get_or_init(|| {
        (0..RATE)
            .flat_map(|i| (0..CHANNELS).map(move |c| signal(i, c)))
            .collect()
    });
    let word = second[(index % RATE) as usize * CHANNELS + c];
    if c == 15 {
        // The setpoint source changes each second, thus it is not in the table.
        word | ((index / RATE % 7) as u32) << 8
    } else {
        word
    }
}

/// The signals in the first second.
fn signal(index: u64, c: usize) -> u32 {
    // The phase of a signal of `hz`, with no loss of precision at a high index.
    let wave = |hz: u64, shift: f32| {
        let phase = (index * hz % RATE) as f32 / RATE as f32;
        ((phase + shift) * std::f32::consts::TAU).sin()
    };
    match c {
        0..=7 => {
            let hz = [50, 100, 1, 5, 400, 1000, 10, 2][c];
            let value = wave(hz, c as f32 / 8.) * 100_000. + noise(index, c) * 8_000.;
            (value as i32 + c as i32 * 20_000) as u32
        }
        8 => (24. + 0.2 * noise(index, c)).to_bits(),
        9 => (12. + 0.5 * wave(3, 0.) + 0.05 * noise(index, c)).to_bits(),
        // The loop values change at each fourth frame only.
        10 => (12. + 0.5 * wave(3, 0.02)).to_bits(),
        11..=14 => (wave(3, c as f32 / 10.) * 0.3 + noise(index / 4, c) * 0.02 + 0.4).to_bits(),
        _ => {
            let regulation = u32::from(index.is_multiple_of(4));
            let limit = u32::from(index < 200) << 3;
            regulation | 1 << 1 | limit
        }
    }
}

fn is_integer(c: usize) -> bool {
    c < 8
}

struct Subscriber {
    address: SocketAddr,
    mask: u32,
    decimation: u64,
    mean: bool,
    lease: Duration,
    expires: Instant,
    next: u64,
    /// The first index of the group in work.
    group: u64,
    sequence: u32,
    gap: u32,
    flag: bool,
    version: u8,
    frames: Vec<u32>,
    first: u64,
    started: Instant,
}

struct Board {
    socket: UdpSocket,
    seen: Arc<Seen>,
    subscriber: Option<Subscriber>,
    /// The index after the newest frame.
    head: u64,
    /// The frames that the source skipped.
    hole: std::ops::Range<u64>,
    state: u8,
    scale: f32,
    version: u8,
    /// frames_read, frames_gap, packets_sent, packets_dropped_tx.
    counters: [u32; 4],
    drop: u32,
    lose: u32,
    double: bool,
    late: bool,
    held: Option<Vec<u8>>,
    bad: bool,
    ignore: [u32; 8],
    refuse: [u8; 8],
    silent: bool,
}

impl Board {
    fn new(socket: UdpSocket, seen: Arc<Seen>) -> Self {
        Self {
            socket,
            seen,
            subscriber: None,
            head: 0,
            hole: 0..0,
            state: 0,
            scale: 1e-5,
            version: 0,
            counters: [0; 4],
            drop: 0,
            lose: 0,
            double: false,
            late: false,
            held: None,
            bad: false,
            ignore: [0; 8],
            refuse: [0; 8],
            silent: false,
        }
    }

    fn run(&mut self, commands: &mpsc::Receiver<Fault>) {
        let mut last = Instant::now();
        let mut part = 0;
        loop {
            while let Ok(fault) = commands.try_recv() {
                match fault {
                    Fault::Gap(n) => {
                        self.hole = self.head..self.head + n;
                        self.head += n;
                    }
                    Fault::Drop(n) => self.drop = n,
                    Fault::Lose(n) => self.lose = n,
                    Fault::Double => self.double = true,
                    Fault::Late => self.late = true,
                    Fault::Bad => self.bad = true,
                    Fault::State(state) => self.state = state,
                    Fault::Scale(scale) => {
                        self.scale = scale;
                        self.version = self.version.wrapping_add(1);
                    }
                    Fault::Ignore(kind, n) => self.ignore[usize::from(kind & 7)] = n,
                    Fault::Refuse(kind, status) => self.refuse[usize::from(kind & 7)] = status,
                    Fault::Silent(silent) => self.silent = silent,
                    Fault::Restart => {
                        self.subscriber = None;
                        self.head = 0;
                        self.hole = 0..0;
                        self.version = 0;
                        self.counters = [0; 4];
                    }
                    Fault::End => return,
                }
            }
            // The frames that are due by the clock.
            let now = Instant::now();
            if self.state == 0 {
                part += (now - last).as_nanos() as u64 * RATE;
                self.head += part / 1_000_000_000;
                part %= 1_000_000_000;
            }
            last = now;
            let mut request = [0; 256];
            loop {
                match self.socket.recv_from(&mut request) {
                    Ok((size, from)) if !self.silent => self.answer(&request[..size], from, now),
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    // A host that closed its socket.
                    Err(_) => {}
                }
            }
            self.stream(now);
            let active = self.subscriber.is_some();
            self.seen.subscribed.store(active, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn source_entry(&self, out: &mut Vec<u8>) {
        out.extend([1, CHANNELS as u8, self.version, self.state]);
        out.extend((RATE as f32).to_le_bytes());
        out.extend(b"ADC\0\0\0\0\0\0\0\0\0\0\0\0\0");
    }

    fn answer(&mut self, request: &[u8], from: SocketAddr, now: Instant) {
        if request.len() < 8 || request[..4] != *b"DSST" {
            return;
        }
        let (kind, body) = (request[5], &request[8..]);
        if kind >= 16 {
            return;
        }
        if kind <= 2 {
            self.seen.requests.fetch_add(1, Ordering::Relaxed);
        }
        let slot = usize::from(kind & 7);
        if self.ignore[slot] > 0 {
            self.ignore[slot] -= 1;
            return;
        }
        let mut out = b"DSST\x01".to_vec();
        out.extend([kind | 0x80, 1, 0]);
        let refuse = std::mem::take(&mut self.refuse[slot]);
        let own = self.subscriber.as_ref().is_some_and(|s| s.address == from);
        if request[4] != 1 {
            out.extend([4, 0, 0, 0]);
        } else if refuse != 0 {
            out.extend([refuse, 0, 0, 0]);
        } else {
            match kind {
                1 => match body.first().copied().unwrap_or(0) {
                    0 => {
                        out.extend([0, 1, 0, 0]);
                        self.source_entry(&mut out);
                    }
                    1 => {
                        out.extend([0; 4]);
                        self.source_entry(&mut out);
                        for (c, name) in NAMES.iter().enumerate() {
                            let mut entry = [0; 32];
                            entry[..name.len()].copy_from_slice(name.as_bytes());
                            if c < 11 {
                                entry[12] = b'V';
                            }
                            entry[20] = match c {
                                0..=7 => 2,
                                15 => 4,
                                _ => 3,
                            };
                            let scale = if is_integer(c) { self.scale } else { 1. };
                            entry[24..28].copy_from_slice(&scale.to_le_bytes());
                            out.extend(entry);
                        }
                    }
                    _ => out.extend([1, 0, 0, 0]),
                },
                2 => {
                    let status = self.subscribe(body, from, now);
                    out.push(status);
                    match self.subscriber.as_ref().filter(|_| status == 0) {
                        Some(s) => {
                            let mode = u16::from(s.mean) << 15;
                            out.push(0);
                            out.extend((s.lease.as_millis() as u16).to_le_bytes());
                            out.extend(s.mask.to_le_bytes());
                            out.extend((s.decimation as u16 | mode).to_le_bytes());
                            out.extend((packet_frames(s.mask) as u16).to_le_bytes());
                        }
                        None => out.extend([0; 11]),
                    }
                }
                3 | 4 if !own => out.extend([5, 0, 0, 0]),
                3 => {
                    self.seen.renewals.fetch_add(1, Ordering::Relaxed);
                    let s = self.subscriber.as_mut().expect("the subscriber");
                    s.expires = now + s.lease;
                    out.extend([0, 0]);
                    out.extend((s.lease.as_millis() as u16).to_le_bytes());
                }
                4 => {
                    self.subscriber = None;
                    out.extend([0; 4]);
                }
                5 => {
                    out.extend([0, u8::from(self.subscriber.is_some()), 1, 0]);
                    out.extend([1, self.state, 0, 0]);
                    out.extend(self.counters.iter().flat_map(|c| c.to_le_bytes()));
                }
                _ => out.extend([7, 0, 0, 0]),
            }
        }
        let _ = self.socket.send_to(&out, from);
    }

    fn subscribe(&mut self, body: &[u8], from: SocketAddr, now: Instant) -> u8 {
        if body.len() < 12 {
            return 7;
        }
        let word = |at: usize| u16::from_le_bytes([body[at], body[at + 1]]);
        let mask = u32::from(word(4)) | u32::from(word(6)) << 16;
        let decimation = word(2);
        if body[0] != 1 {
            return 1;
        }
        if mask == 0 || mask >> CHANNELS != 0 {
            return 2;
        }
        if decimation == 0 || decimation > 32767 || body[1] > 1 {
            return 6;
        }
        if self.subscriber.as_ref().is_some_and(|s| s.address != from) {
            return 3;
        }
        let lease = match word(8) {
            0 => 2000,
            ms => ms.clamp(100, 60_000),
        };
        let lease = Duration::from_millis(lease.into());
        self.held = None;
        self.seen.subscriptions.fetch_add(1, Ordering::Relaxed);
        self.subscriber = Some(Subscriber {
            address: from,
            mask,
            decimation: decimation.into(),
            mean: body[1] == 1,
            lease,
            expires: now + lease,
            next: self.head,
            group: self.head,
            sequence: 0,
            gap: 0,
            flag: false,
            version: self.version,
            frames: vec![],
            first: 0,
            started: now,
        });
        0
    }

    /// Sends the new frames to the subscriber.
    fn stream(&mut self, now: Instant) {
        let Some(mut s) = self.subscriber.take() else {
            return;
        };
        if now >= s.expires {
            return;
        }
        let channels: Vec<usize> = (0..CHANNELS).filter(|c| s.mask & 1 << c != 0).collect();
        if s.version != self.version {
            self.flush(&mut s);
            s.version = self.version;
            s.flag = true;
        }
        while s.next < self.head {
            if self.hole.contains(&s.next) {
                self.flush(&mut s);
                let lost = (self.hole.end - s.next) as u32;
                s.gap = lost;
                self.counters[1] = self.counters[1].wrapping_add(lost);
                s.next = self.hole.end;
                s.group = s.next;
                continue;
            }
            let end = s.group + s.decimation;
            if s.next + 1 == end {
                // The group is complete.
                if s.frames.is_empty() {
                    s.first = s.group;
                    s.started = now;
                }
                for &c in &channels {
                    s.frames.push(if !s.mean {
                        sample(s.group, c)
                    } else if c == 15 {
                        sample(s.next, c)
                    } else {
                        let sum: f64 = (s.group..end).map(|i| raw(i, c)).sum();
                        ((sum / s.decimation as f64) as f32).to_bits()
                    });
                }
                s.group = end;
                if s.frames.len() == packet_frames(s.mask) * channels.len() {
                    self.flush(&mut s);
                }
            }
            s.next += 1;
            self.counters[0] = self.counters[0].wrapping_add(1);
        }
        if now - s.started >= Duration::from_millis(10) {
            self.flush(&mut s);
        }
        self.subscriber = Some(s);
    }

    fn flush(&mut self, s: &mut Subscriber) {
        if s.frames.is_empty() {
            return;
        }
        let count = s.frames.len() / s.mask.count_ones() as usize;
        let mode = u16::from(s.mean) << 15;
        let mut out = b"DSST\x01\x10".to_vec();
        out.extend((u16::from(s.flag) | u16::from(self.state == 1) << 1).to_le_bytes());
        out.extend([1, s.version, 0, 0]);
        out.extend(s.mask.to_le_bytes());
        out.extend((s.decimation as u16 | mode).to_le_bytes());
        out.extend((count as u16).to_le_bytes());
        out.extend(s.sequence.to_le_bytes());
        out.extend(s.first.to_le_bytes());
        out.extend(s.gap.to_le_bytes());
        out.extend(s.frames.drain(..).flat_map(u32::to_le_bytes));
        s.sequence = s.sequence.wrapping_add(1);
        s.gap = 0;
        s.flag = false;
        if self.drop > 0 {
            self.drop -= 1;
            self.counters[3] = self.counters[3].wrapping_add(1);
            return;
        }
        self.counters[2] = self.counters[2].wrapping_add(1);
        if self.lose > 0 {
            self.lose -= 1;
            return;
        }
        if self.silent {
            return;
        }
        if std::mem::take(&mut self.late) {
            self.held = Some(out);
            return;
        }
        if std::mem::take(&mut self.bad) {
            let _ = self.socket.send_to(&out[..out.len() - 3], s.address);
        }
        let _ = self.socket.send_to(&out, s.address);
        if std::mem::take(&mut self.double) {
            let _ = self.socket.send_to(&out, s.address);
        }
        if let Some(held) = self.held.take() {
            let _ = self.socket.send_to(&held, s.address);
        }
    }
}

/// Frames in a full packet.
fn packet_frames(mask: u32) -> usize {
    (1472 - 36) / (mask.count_ones() as usize * 4)
}

/// The raw number of a sample that is not a U32.
pub fn raw(index: u64, c: usize) -> f64 {
    let word = sample(index, c);
    if is_integer(c) {
        f64::from(word as i32)
    } else {
        f64::from(f32::from_bits(word))
    }
}

fn main() -> std::io::Result<()> {
    let port = std::env::args()
        .nth(1)
        .map_or(Ok(22012), |p| p.parse())
        .map_err(std::io::Error::other)?;
    let device = Device::start(port)?;
    println!(
        "stream_device: {}, 16 channels at {RATE} Hz",
        device.address
    );
    for line in std::io::stdin().lines() {
        let line = line?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| {
            words
                .get(i)
                .and_then(|w| w.parse::<f32>().ok())
                .unwrap_or(1.)
        };
        let fault = match words.first().copied() {
            Some("gap") => Fault::Gap(number(1) as u64),
            Some("drop") => Fault::Drop(number(1) as u32),
            Some("lose") => Fault::Lose(number(1) as u32),
            Some("double") => Fault::Double,
            Some("late") => Fault::Late,
            Some("bad") => Fault::Bad,
            Some("run") => Fault::State(0),
            Some("freeze") => Fault::State(1),
            Some("stop") => Fault::State(2),
            Some("scale") => Fault::Scale(number(1)),
            Some("ignore") => Fault::Ignore(number(1) as u8, number(2) as u32),
            Some("refuse") => Fault::Refuse(number(1) as u8, number(2) as u8),
            Some("silent") => Fault::Silent(number(1) != 0.),
            Some("restart") => Fault::Restart,
            _ => {
                eprintln!("unknown command: {line}");
                continue;
            }
        };
        device.fault(fault);
    }
    // With no input, for example in the background, the device continues.
    loop {
        std::thread::park();
    }
}
