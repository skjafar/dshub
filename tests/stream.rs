//! The data stream against a test device on a free local port (T4 and T5 of
//! the spec "Stream pane"). No test here uses the ports of the emulator.
#[path = "../examples/stream_device.rs"]
#[allow(clippy::duplicate_mod)]
mod stream_device;

use dshub::backend::stream::{
    protocol::{Mode, Refusal, SourceState, Subscribe},
    receiver::{Problem, Quiet, Settings, State, Stream, Timing, View},
    record::{Conversion, Disk, Format, Outcome, Progress, Recorder},
    store::{Cause, Column, Columns},
};
use std::{
    io::Write,
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Condvar, Mutex},
    time::{Duration, Instant},
};
use stream_device::{raw, sample, Device, Fault, CHANNELS};

const ALL: u32 = 0xFFFF;

fn timing() -> Timing {
    let ms = Duration::from_millis;
    Timing {
        reply: ms(100),
        tries: 3,
        status: ms(200),
        silence: ms(300),
        again: ms(100),
        give_up: ms(2000),
        free: ms(200),
        notify: ms(40),
    }
}

/// A device, and one of the 3 places for a test. A debug build of many streams
/// at the same time can be slower than real time, and then replies come late.
struct TestDevice {
    device: Device,
    _place: Place,
}
struct Place;
static PLACES: (Mutex<u32>, Condvar) = (Mutex::new(3), Condvar::new());
impl Drop for Place {
    fn drop(&mut self) {
        *PLACES.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        PLACES.1.notify_one();
    }
}
impl TestDevice {
    fn start() -> Self {
        let free = PLACES.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut free = PLACES
            .1
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(|e| e.into_inner());
        *free -= 1;
        Self {
            device: Device::start(0).unwrap(),
            _place: Place,
        }
    }
}
impl std::ops::Deref for TestDevice {
    type Target = Device;
    fn deref(&self) -> &Device {
        &self.device
    }
}

/// A receiver with its own runtime, as in the application.
struct Host {
    stream: Stream,
    runtime: tokio::runtime::Runtime,
}
impl Host {
    fn new() -> Self {
        Self::with(timing())
    }
    fn with(timing: Timing) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        Self {
            stream: Stream::new(runtime.handle(), timing, || {}),
            runtime,
        }
    }
    fn start(&self, address: SocketAddr, mask: u32, decimation: u16, mode: Mode) {
        self.stream.start(settings(address, mask, decimation, mode));
    }
    /// Waits until the view agrees with `want`, at most 6 s.
    #[track_caller]
    fn until(&self, what: &str, want: impl Fn(&View) -> bool) -> View {
        let end = Instant::now() + Duration::from_secs(6);
        loop {
            let view = self.stream.view();
            if want(&view) {
                return view;
            }
            assert!(Instant::now() < end, "{what}: {view:#?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[track_caller]
    fn state(&self, state: State) -> View {
        self.until(&format!("{state:?}"), |v| v.state == state)
    }
    /// A running stream with some data.
    #[track_caller]
    fn streaming(&self) -> View {
        self.until("streaming", |v| {
            v.state == State::Streaming && v.counters.packets > 20
        })
    }
    /// Each received frame, as columns with one frame. The position is the
    /// source index, if the index did not go back.
    fn frames(&self) -> (Vec<Vec<Column>>, u64) {
        let data = self.stream.snapshot();
        let step = data.layout.step;
        let mut columns = Columns::default();
        // The first index can be at any position in a group of N.
        columns.update(&data, 1, data.oldest..data.end);
        let lists = columns.columns.into_iter().map(Vec::from).collect();
        (lists, step)
    }
}

fn settings(address: SocketAddr, mask: u32, decimation: u16, mode: Mode) -> Settings {
    Settings {
        address,
        subscribe: Subscribe {
            source: 1,
            mode,
            decimation,
            mask,
            lease_ms: 400,
        },
        raw_seconds: 30.,
        wait_until_free: false,
    }
}

/// Checks each received value against the device.
#[track_caller]
fn check_values(host: &Host, mask: u32, n: u64, mean: bool) {
    let (columns, step) = host.frames();
    assert_eq!(step, n);
    let channels: Vec<usize> = (0..CHANNELS).filter(|c| mask & 1 << c != 0).collect();
    assert_eq!(columns.len(), channels.len());
    for (list, c) in columns.iter().zip(channels) {
        assert!(list.len() > 50, "{} frames", list.len());
        for column in list {
            let i = column.cell;
            let scale = if c < 8 { f64::from(1e-5f32) } else { 1. };
            let expected = match (c, mean) {
                (15, false) => f64::from(sample(i, c)),
                (15, true) => f64::from(sample(i + n - 1, c)),
                (_, false) => raw(i, c) * scale,
                (_, true) => {
                    let sum: f64 = (i..i + n).map(|i| raw(i, c)).sum();
                    f64::from((sum / n as f64) as f32) * scale
                }
            };
            assert_eq!(column.last, expected, "channel {c}, index {i}");
        }
    }
}

#[track_caller]
fn no_loss(view: &View) {
    let c = view.counters;
    assert_eq!(
        (c.lost_packets, c.lost_frames, c.late, c.bad),
        (0, 0, 0, 0),
        "{c:?}"
    );
}

#[test]
fn describe_gives_all_names_units_and_types() {
    let device = TestDevice::start();
    let host = Host::new();
    host.stream.describe(device.address);
    let view = host.until("the description", |v| {
        !v.describing && !v.sources.is_empty()
    });
    assert_eq!(view.state, State::Stopped);
    assert_eq!(view.sources.len(), 1);
    let source = &view.descriptors[&1];
    assert_eq!(source.source.name, "ADC");
    assert_eq!(source.source.rate_hz, 48_000.);
    let text: Vec<String> = source
        .channels
        .iter()
        .map(|c| format!("{} {:?} {}", c.name, c.kind, c.unit))
        .collect();
    assert_eq!(text[0], "ADC0 I32 V");
    assert_eq!(text[10], "VOUT_REF F32 V");
    assert_eq!(text[11], "P F32 ");
    assert_eq!(text[15], "FLAGS U32 ");
    assert!(!device.seen.subscribed.load(Ordering::Relaxed));
    assert!(view.buffer > 0);
}

#[test]
fn describe_tells_why_there_is_no_description() {
    let device = TestDevice::start();
    let host = Host::new();
    device.fault(Fault::Refuse(1, 4));
    std::thread::sleep(Duration::from_millis(10));
    host.stream.describe(device.address);
    let view = host.until("a problem", |v| v.problem.is_some());
    assert_eq!(view.problem, Some(Problem::Refused(Refusal::BadVersion)));
    device.fault(Fault::Silent(true));
    host.stream.describe(device.address);
    host.until("no answer", |v| v.problem == Some(Problem::NoAnswer));
    // A lost request goes out again.
    device.fault(Fault::Silent(false));
    device.fault(Fault::Ignore(1, 2));
    host.stream.describe(device.address);
    let view = host.until("the description", |v| {
        !v.describing && !v.sources.is_empty()
    });
    assert_eq!(view.problem, None);
}

#[test]
fn a_stream_has_the_values_of_the_device() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    let view = host.until("one second", |v| v.frames_per_s > 0. && v.device.is_some());
    no_loss(&view);
    check_values(&host, ALL, 1, false);
    let subscription = view.subscription.unwrap();
    assert_eq!((subscription.lease_ms, subscription.max_frames), (400, 22));
    assert_eq!(view.device.unwrap().state, SourceState::Running);

    // Other settings start a new stream on the same socket: never FULL.
    host.start(device.address, 0x8101, 10, Mode::Pick);
    host.until("the new stream", |v| {
        v.subscription.is_some_and(|s| s.mask == 0x8101) && v.counters.packets > 5
    });
    check_values(&host, 0x8101, 10, false);
    host.start(device.address, ALL, 48, Mode::Mean);
    let view = host.until("the mean", |v| {
        v.subscription.is_some_and(|s| s.mode == Mode::Mean) && v.counters.packets > 10
    });
    check_values(&host, ALL, 48, true);
    no_loss(&view);
    assert_eq!(view.interruptions, 0);

    host.stream.stop();
    let view = host.state(State::Stopped);
    assert_eq!(view.subscription, None);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!device.seen.subscribed.load(Ordering::Relaxed));
    // The data stays after a stop.
    check_values(&host, ALL, 48, true);
}

#[test]
fn the_lease_is_renewed() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    std::thread::sleep(Duration::from_millis(1200));
    let view = host.streaming();
    no_loss(&view);
    // 1.2 s with a lease of 0.4 s: at least 9 renewals at lease / 3.
    assert!(device.seen.renewals.load(Ordering::Relaxed) >= 9);
    assert_eq!(device.seen.subscriptions.load(Ordering::Relaxed), 1);
    assert_eq!(view.interruptions, 0);
}

#[test]
fn a_burst_of_packets_has_no_loss() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    for _ in 0..5 {
        // This blocks the only thread of the runtime, so that about 218
        // packets wait in the receive buffer.
        host.runtime
            .spawn(async { std::thread::sleep(Duration::from_millis(100)) });
        std::thread::sleep(Duration::from_millis(200));
    }
    no_loss(&host.stream.view());
}

#[test]
fn a_reply_in_the_receive_buffer_is_not_late() {
    let device = TestDevice::start();
    let host = Host::with(Timing {
        reply: Duration::from_millis(300),
        ..timing()
    });
    // The lease must not end while the receiver stops.
    let mut settings = settings(device.address, ALL, 1, Mode::Pick);
    settings.subscribe.lease_ms = 5000;
    for round in 1..=8 {
        host.stream.start(settings);
        // The first request is out. The receiver now stops for longer than
        // the wait for a reply, and the reply waits in the buffer.
        std::thread::sleep(Duration::from_millis(1));
        host.runtime
            .spawn(async { std::thread::sleep(Duration::from_millis(400)) });
        std::thread::sleep(Duration::from_millis(450));
        host.streaming();
        assert_eq!(device.seen.requests.load(Ordering::Relaxed), round * 2);
    }
}

#[test]
fn a_stop_of_the_receiver_is_not_a_lost_stream() {
    let device = TestDevice::start();
    let host = Host::new();
    let mut settings = settings(device.address, ALL, 1, Mode::Pick);
    settings.subscribe.lease_ms = 5000;
    for _ in 0..5 {
        host.stream.start(settings);
        host.streaming();
        // Longer than the time to "No data" and a new try, but the receive
        // buffer still holds all data.
        host.runtime
            .spawn(async { std::thread::sleep(Duration::from_millis(700)) });
        std::thread::sleep(Duration::from_millis(900));
        let view = host.streaming();
        assert_eq!(view.interruptions, 0);
        if view.buffer >= 8 << 20 {
            no_loss(&view);
        }
    }
}

#[test]
fn each_loss_is_counted_with_its_cause() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    device.fault(Fault::Gap(1000));
    let view = host.until("the gap", |v| v.counters.skipped_frames > 0);
    assert_eq!(view.counters.skipped_frames, 1000);
    assert_eq!(view.counters.lost_packets, 0);
    device.fault(Fault::Lose(2));
    let view = host.until("the lost packets", |v| v.counters.lost_packets > 0);
    assert_eq!(view.counters.lost_packets, 2);
    assert_eq!(view.counters.skipped_frames, 1000);
    device.fault(Fault::Drop(3));
    let view = host.until("the counters of the device", |v| {
        v.counters.lost_packets > 2 && v.device.is_some_and(|d| d.packets_dropped > 0)
    });
    assert_eq!(view.counters.lost_packets, 5);
    assert_eq!(view.device.unwrap().packets_dropped, 3);
    assert_eq!(view.device.unwrap().frames_gap, 1000);
    device.fault(Fault::Double);
    let view = host.until("the double packet", |v| v.counters.late > 0);
    assert_eq!((view.counters.late, view.counters.lost_packets), (1, 5));
    device.fault(Fault::Bad);
    host.until("the bad packet", |v| v.counters.bad == 1);
    let breaks = host.stream.snapshot().breaks.len();
    assert_eq!(breaks, 3);
    device.fault(Fault::Late);
    let view = host.until("the late packet", |v| v.counters.late > 1);
    assert_eq!((view.counters.late, view.counters.lost_packets), (2, 6));
    assert_eq!(view.state, State::Streaming);
    // The values around each loss are correct too.
    check_values(&host, ALL, 1, false);
}

#[test]
fn a_new_scale_applies_only_to_the_data_after_it() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, 1, 1, Mode::Pick);
    host.streaming();
    // The first DESCRIBE reply after the change is lost.
    device.fault(Fault::Ignore(1, 1));
    device.fault(Fault::Scale(3e-5));
    host.until("the new scale", |v| {
        v.descriptors[&1].channels[0].scale == 3e-5
    });
    let view = host.until("more packets", |v| v.counters.packets > 100);
    no_loss(&view);
    let (columns, _) = host.frames();
    let scales: Vec<bool> = columns[0]
        .iter()
        .map(|c| {
            let raw = raw(c.cell, 0);
            let old = c.last == raw * f64::from(1e-5f32);
            assert!(old || c.last == raw * f64::from(3e-5f32), "{c:?}");
            old
        })
        .collect();
    let change = scales.iter().position(|old| !old).unwrap();
    assert!(change > 0);
    assert!(scales[change..].iter().filter(|old| **old).count() < 3);
    assert_eq!(host.stream.snapshot().unknown_scale().count(), 0);
}

#[test]
fn another_host_gets_full_and_can_wait() {
    let device = TestDevice::start();
    let (first, second) = (Host::new(), Host::new());
    first.start(device.address, ALL, 1, Mode::Pick);
    first.streaming();
    second.start(device.address, 1, 1, Mode::Pick);
    second.state(State::Refused(Refusal::Full));
    // No automatic retry without the permission of the user.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(second.stream.view().state, State::Refused(Refusal::Full));
    second.stream.start(Settings {
        wait_until_free: true,
        ..settings(device.address, 1, 1, Mode::Pick)
    });
    second.state(State::WaitingUntilFree);
    no_loss(&first.streaming());
    first.stream.close();
    second.streaming();
    // A dropped receiver leaves too.
    drop(second);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!device.seen.subscribed.load(Ordering::Relaxed));
}

#[test]
fn a_lost_lease_starts_the_stream_again() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    device.fault(Fault::Ignore(3, 8));
    host.until("a new subscription", |v| v.interruptions == 1);
    let view = host.streaming();
    // The counters are for the new stream.
    no_loss(&view);
    let data = host.stream.snapshot();
    assert_eq!(data.breaks.len(), 1);
    let b = data.breaks[0];
    assert_eq!(
        b.cause,
        Cause::Interrupted {
            frames: b.to - b.from
        }
    );
    assert!(b.to - b.from > 4_800, "{b:?}");
    check_values(&host, ALL, 1, false);
}

#[test]
fn a_device_that_starts_again_gives_a_new_time_line() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.until("some data", |v| v.counters.frames > 48_000);
    device.fault(Fault::Restart);
    host.until("a new subscription", |v| v.interruptions == 1);
    host.streaming();
    let data = host.stream.snapshot();
    assert_eq!(data.breaks.len(), 1);
    assert_eq!(data.breaks[0].cause, Cause::Restarted);
    assert!(data.end > data.breaks[0].to);
}

#[test]
fn a_device_that_is_off_ends_the_tries() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    device.fault(Fault::Silent(true));
    host.state(State::NoData(Quiet::Unknown));
    host.until("a try", |v| matches!(v.state, State::Reconnecting { .. }));
    host.until("the second try", |v| {
        matches!(v.state, State::Reconnecting { attempt: 2.. })
    });
    let view = host.state(State::Lost);
    assert!(!view.state.active());
    assert!(host.stream.snapshot().end > 0, "the data stays");
    // At the next Start, the device does not answer.
    host.start(device.address, ALL, 1, Mode::Pick);
    host.state(State::Starting);
    host.state(State::NoAnswer);
    device.fault(Fault::Silent(false));
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
}

#[test]
fn a_frozen_source_is_not_a_lost_stream() {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    device.fault(Fault::State(1));
    host.state(State::NoData(Quiet::Frozen));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(host.stream.view().state, State::NoData(Quiet::Frozen));
    device.fault(Fault::State(2));
    host.state(State::NoData(Quiet::Stopped));
    device.fault(Fault::State(0));
    let view = host.state(State::Streaming);
    no_loss(&view);
    assert_eq!(view.interruptions, 0);
    assert_eq!(device.seen.subscriptions.load(Ordering::Relaxed), 1);
    assert!(host.stream.snapshot().breaks.is_empty());
}

#[test]
fn each_refusal_has_its_reason() {
    let device = TestDevice::start();
    let host = Host::new();
    let start = |source, mask| {
        let mut s = settings(device.address, mask, 1, Mode::Pick);
        s.subscribe.source = source;
        host.stream.start(s);
    };
    start(9, 1);
    host.state(State::Refused(Refusal::BadSource));
    start(1, 1 << 20);
    host.state(State::Refused(Refusal::BadMask));
    for (status, refusal) in [
        (6, Refusal::BadDecimation),
        (7, Refusal::BadRequest),
        (99, Refusal::Unknown(99)),
    ] {
        device.fault(Fault::Refuse(2, status));
        std::thread::sleep(Duration::from_millis(10));
        start(1, 1);
        host.state(State::Refused(refusal));
    }
    // Lost replies to SUBSCRIBE: the third request works.
    device.fault(Fault::Ignore(2, 2));
    start(1, 1);
    no_loss(&host.streaming());
}

#[test]
fn a_port_with_no_device_gives_no_answer() {
    let free = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let host = Host::new();
    host.start(free, 1, 1, Mode::Pick);
    host.state(State::NoAnswer);
    // A Stop during the start, and commands with no stream, do no harm.
    host.start(free, 1, 1, Mode::Pick);
    host.stream.stop();
    host.state(State::Stopped);
    host.stream.stop();
    host.stream.close();
    host.stream.stop();
}

/// T5: `sim_board` has other code than DSHub and the device above. Get it with
/// `docs/specs/scripts/get_stream_boards.sh`.
/// A folder for the recordings of one test.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("dshub-stream-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits until the writer or the conversion ended, at most 20 s.
#[track_caller]
fn ended(progress: impl Fn() -> Progress) -> Progress {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let now = progress();
        if now.outcome != Outcome::Running {
            return now;
        }
        assert!(Instant::now() < end, "{now:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[track_caller]
fn recorded(host: &Host) -> Progress {
    let recording = host.stream.recording().unwrap();
    ended(|| recording.progress())
}
#[track_caller]
fn convert(from: &Path) -> Progress {
    let conversion = Conversion::new(from.into(), Disk::default());
    ended(|| conversion.progress())
}

/// The datagrams of a raw file, read as section 4.3 of the spec tells.
#[track_caller]
fn records(file: &Path) -> Vec<Vec<u8>> {
    let bytes = std::fs::read(file).unwrap();
    assert_eq!(&bytes[..8], b"DSRAW001");
    let start = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64;
    assert!((now - 60_000_000..=now).contains(&start), "{start}");
    let mut rest = &bytes[16..];
    let mut list = vec![];
    while !rest.is_empty() {
        let length = usize::from(u16::from_le_bytes([rest[0], rest[1]]));
        list.push(rest[2..2 + length].to_vec());
        rest = &rest[2 + length..];
    }
    list
}
fn write_records(file: &Path, records: &[Vec<u8>]) {
    let mut bytes = b"DSRAW001".to_vec();
    bytes.extend([0; 8]);
    for r in records {
        bytes.extend((r.len() as u16).to_le_bytes());
        bytes.extend(r);
    }
    std::fs::write(file, bytes).unwrap();
}
/// Byte 5 has the kind of a message: 0x81 is a DESCRIBE reply, 16 is data.
fn is_data(record: &[u8]) -> bool {
    record[5] == 16
}

/// Checks all rows of a CSV with all channels against the device. Returns the
/// indexes. `scales` has the possible scales of the ADC channels.
#[track_caller]
fn check_csv(text: &str, scales: &[f32]) -> Vec<u64> {
    let mut lines = text.lines();
    let header = lines.next().unwrap();
    assert!(
        header.starts_with("index,time_s,\"ADC0 (V)\",\"ADC1 (V)\""),
        "{header}"
    );
    assert!(header.ends_with(",\"FLAGS\""), "{header}");
    lines
        .map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            assert_eq!(fields.len(), 2 + CHANNELS, "{line}");
            let index: u64 = fields[0].parse().unwrap();
            let time: f64 = fields[1].parse().unwrap();
            assert!((time - index as f64 / 48_000.).abs() < 1e-8, "{line}");
            for (c, field) in fields[2..].iter().enumerate() {
                let raw = raw(index, c);
                if c == 15 {
                    assert_eq!(field.parse(), Ok(sample(index, c)), "{line}");
                } else if c < 8 {
                    let value: f32 = field.parse().unwrap();
                    assert!(
                        scales.iter().any(|s| (raw * f64::from(*s)) as f32 == value),
                        "channel {c}: {line}"
                    );
                } else {
                    assert_eq!(field.parse(), Ok(raw as f32), "channel {c}: {line}");
                }
            }
            index
        })
        .collect()
}

#[test]
fn a_raw_recording_has_all_data_and_becomes_csv() {
    let folder = Folder::new("raw");
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    let raw_file = folder.file("a.dsraw");
    host.stream
        .record(raw_file.clone(), Format::Raw, Disk::default());
    let before = host.stream.view().counters.packets;
    host.until("data", |v| v.counters.packets > before + 200);
    // One after the other: the lost packets must not have the gap.
    device.fault(Fault::Lose(3));
    host.until("the loss", |v| v.counters.lost_packets == 3);
    device.fault(Fault::Gap(500));
    host.until("the gap", |v| v.counters.skipped_frames >= 500);
    device.fault(Fault::Ignore(1, 1));
    device.fault(Fault::Scale(3e-5));
    host.until("the new scale", |v| {
        v.descriptors[&1].channels[0].scale == 3e-5
    });
    // A new subscription: the recording continues.
    device.fault(Fault::Ignore(3, 8));
    host.until("a new subscription", |v| v.interruptions == 1);
    host.streaming();
    host.stream.stop();
    let progress = recorded(&host);
    assert_eq!(progress.outcome, Outcome::Done);
    assert_eq!(progress.dropped, 0);
    assert_eq!(progress.files, std::slice::from_ref(&raw_file));
    assert_eq!(
        progress.bytes,
        std::fs::metadata(&raw_file).unwrap().len(),
        "the shown size"
    );
    let records = records(&raw_file);
    assert_eq!(records[0][5], 0x81);
    assert!(records.iter().all(|r| is_data(r) || r[5] == 0x81));
    // The start, the new scale, and the new subscription.
    assert_eq!(records.iter().filter(|r| !is_data(r)).count(), 3);
    let data = records.iter().filter(|r| is_data(r)).count() as u64;
    assert_eq!(progress.packets, data);

    let converted = convert(&raw_file);
    assert_eq!(converted.outcome, Outcome::Done, "{converted:?}");
    assert!(!converted.damaged);
    assert_eq!(converted.packets, data);
    let text = std::fs::read_to_string(folder.file("a.csv")).unwrap();
    let rows = check_csv(&text, &[1e-5, 3e-5]);
    let jumps: Vec<u64> = rows
        .windows(2)
        .map(|w| w[1] - w[0] - 1)
        .filter(|gap| *gap > 0)
        .collect();
    assert_eq!(jumps.len(), 3, "{jumps:?}");
    assert!(jumps.contains(&500) && jumps.contains(&66), "{jumps:?}");

    // A direct CSV of the same stream.
    let direct = Recorder::new(folder.file("b.csv"), Format::Csv, Disk::default());
    for r in &records {
        assert!(if is_data(r) {
            direct.data(r)
        } else {
            direct.description(r)
        });
    }
    let handle = direct.handle();
    drop(direct);
    assert_eq!(ended(|| handle.progress()).outcome, Outcome::Done);
    assert!(std::fs::read(folder.file("b.csv")).unwrap() == text.as_bytes());
}

#[test]
fn a_csv_recording_continues_until_the_application_closes() {
    let folder = Folder::new("csv");
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    // The folder does not exist yet.
    let file = folder.file("new").join("a.csv");
    host.stream
        .record(file.clone(), Format::Csv, Disk::default());
    host.until("data", |v| v.counters.frames > 48_000);
    let recording = host.stream.recording().unwrap();
    host.stream.close();
    let progress = recording.progress();
    assert_eq!(progress.outcome, Outcome::Done, "the close did not wait");
    let text = std::fs::read_to_string(file).unwrap();
    assert_eq!(progress.bytes, text.len() as u64);
    let rows = check_csv(&text, &[1e-5]);
    assert!(rows.len() > 24_000);
    assert!(rows.windows(2).all(|w| w[1] == w[0] + 1));
}

/// A disk that needs some time for each write.
struct Slow(std::fs::File, Duration);
impl Write for Slow {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.1);
        self.0.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

#[test]
fn a_slow_disk_loses_recording_data_and_not_the_stream() {
    let folder = Folder::new("slow");
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    let file = folder.file("a.dsraw");
    let disk = Disk {
        create: Box::new(|path| {
            let file = std::fs::File::create_new(path)?;
            Ok(Box::new(Slow(file, Duration::from_millis(600))) as Box<dyn Write>)
        }),
        queue: 200_000,
        ..Disk::default()
    };
    host.stream.record(file.clone(), Format::Raw, disk);
    let recording = host.stream.recording().unwrap();
    // Long enough that packets come into the file after the dropped ones.
    let view = host.until("dropped packets", |_| recording.progress().dropped > 4000);
    // Longer than the lease, and no effect on the stream.
    assert_eq!(view.interruptions, 0);
    no_loss(&view);
    let received = view.counters.packets;
    host.stream.stop_record();
    let progress = recorded(&host);
    assert_eq!(progress.outcome, Outcome::Done);
    no_loss(&host.until("more data", |v| v.counters.packets > received + 100));
    // All packets that are not dropped are in the file, and each is complete.
    let data = records(&file).iter().filter(|r| is_data(r)).count() as u64;
    assert_eq!(data, progress.packets);
    assert_eq!(convert(&file).outcome, Outcome::Done);
    let text = std::fs::read_to_string(folder.file("a.csv")).unwrap();
    let rows = check_csv(&text, &[1e-5]);
    assert!(rows.windows(2).any(|w| w[1] > w[0] + 1));
}

#[test]
fn a_full_disk_ends_the_recording_and_not_the_stream() {
    let folder = Folder::new("full");
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    // The free space goes below the limit at the second look.
    let mut free = vec![999_999_999, 2_000_000_000];
    let disk = Disk {
        free: Box::new(move |_| Ok(free.pop().unwrap_or(0))),
        ..Disk::default()
    };
    let file = folder.file("a.dsraw");
    host.stream.record(file.clone(), Format::Raw, disk);
    let progress = recorded(&host);
    let Outcome::Failed(error) = &progress.outcome else {
        panic!("{progress:?}");
    };
    assert!(error.contains("less than 1.0 GB"), "{error}");
    let data = records(&file).iter().filter(|r| is_data(r)).count() as u64;
    assert_eq!(data, progress.packets);
    assert!(data > 500, "{data}");

    // The system refuses a write.
    let disk = Disk {
        create: Box::new(|_| {
            struct Full;
            impl Write for Full {
                fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                    Err(std::io::ErrorKind::StorageFull.into())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            Ok(Box::new(Full) as Box<dyn Write>)
        }),
        ..Disk::default()
    };
    host.stream.record(folder.file("b.csv"), Format::Csv, disk);
    let progress = recorded(&host);
    assert!(
        matches!(progress.outcome, Outcome::Failed(_)),
        "{progress:?}"
    );
    let packets = host.stream.view().counters.packets;
    let view = host.until("more data", |v| v.counters.packets > packets + 100);
    assert_eq!(view.interruptions, 0);
    no_loss(&view);

    // A file that exists stays as it is.
    std::fs::write(folder.file("c.dsraw"), "mine").unwrap();
    host.stream
        .record(folder.file("c.dsraw"), Format::Raw, Disk::default());
    assert!(matches!(recorded(&host).outcome, Outcome::Failed(_)));
    assert_eq!(std::fs::read(folder.file("c.dsraw")).unwrap(), b"mine");
}

/// Some records of a real stream: the description and `count` data packets.
fn some_records(folder: &Folder, count: usize) -> Vec<Vec<u8>> {
    let device = TestDevice::start();
    let host = Host::new();
    host.start(device.address, ALL, 1, Mode::Pick);
    host.streaming();
    let file = folder.file("source.dsraw");
    host.stream
        .record(file.clone(), Format::Raw, Disk::default());
    let recording = host.stream.recording().unwrap();
    host.until("records", |_| recording.progress().packets > count as u64);
    host.stream.stop();
    recorded(&host);
    let mut list = records(&file);
    list.truncate(count + 1);
    list
}

#[test]
fn a_damaged_recording_keeps_its_complete_records() {
    let folder = Folder::new("damaged");
    let list = some_records(&folder, 10);
    let file = folder.file("a.dsraw");
    write_records(&file, &list);
    let whole = std::fs::read(&file).unwrap();
    let last = list[10].len() + 2;
    // The end is missing: in the last packet, and in its length.
    for (cut, name) in [(5, "b"), (last - 1, "c")] {
        let file = folder.file(&format!("{name}.dsraw"));
        std::fs::write(&file, &whole[..whole.len() - cut]).unwrap();
        let progress = convert(&file);
        assert_eq!(progress.outcome, Outcome::Done);
        assert!(progress.damaged);
        assert_eq!(progress.packets, 9);
        let text = std::fs::read_to_string(folder.file(&format!("{name}.csv"))).unwrap();
        assert_eq!(check_csv(&text, &[1e-5]).len(), 9 * 22);
    }

    // The user has a CSV with this name.
    std::fs::write(folder.file("a.csv"), "mine").unwrap();
    assert!(matches!(convert(&file).outcome, Outcome::Failed(_)));
    assert_eq!(std::fs::read(folder.file("a.csv")).unwrap(), b"mine");

    // No recording, no data, and no description.
    std::fs::write(folder.file("d.dsraw"), "index,time_s\n1,2\n3,4\n").unwrap();
    write_records(&folder.file("e.dsraw"), &list[..1]);
    write_records(&folder.file("f.dsraw"), &list[1..]);
    for (name, text) in [
        ("d", "not a raw recording"),
        ("e", "no data"),
        ("f", "no description"),
    ] {
        let outcome = convert(&folder.file(&format!("{name}.dsraw"))).outcome;
        assert!(
            matches!(&outcome, Outcome::Failed(e) if e.contains(text)),
            "{outcome:?}"
        );
        assert!(!folder.file(&format!("{name}.csv")).exists());
    }
}

#[test]
fn a_cancelled_conversion_leaves_no_file() {
    let folder = Folder::new("cancel");
    let list = some_records(&folder, 100);
    let mut long = list.clone();
    for _ in 0..50 {
        long.extend_from_slice(&list[1..]);
    }
    let file = folder.file("a.dsraw");
    write_records(&file, &long);
    let conversion = Conversion::new(file, Disk::default());
    while conversion.progress().packets == 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(folder.file("a.csv").exists());
    conversion.cancel();
    let progress = ended(|| conversion.progress());
    assert_eq!(progress.outcome, Outcome::Cancelled);
    assert!(!folder.file("a.csv").exists());
}

#[test]
fn a_csv_never_guesses_a_scale() {
    let folder = Folder::new("scale");
    let list = some_records(&folder, 7);
    let describe = |version: u8, rate: f32| {
        let mut d = list[0].clone();
        let old = 48_000f32.to_le_bytes();
        let at = d.windows(4).position(|w| w == old).unwrap();
        d[at - 2] = version;
        d[at..at + 4].copy_from_slice(&rate.to_le_bytes());
        d
    };
    // Packet `i` with another version and sequence.
    let data = |i: usize, version: u8, sequence: u32| {
        let mut d = list[i].clone();
        d[9] = version;
        d[20..24].copy_from_slice(&sequence.to_le_bytes());
        d
    };
    let first = |i: usize| u64::from_le_bytes(list[i][24..32].try_into().unwrap());
    let file = folder.file("a.dsraw");
    write_records(
        &file,
        &[
            describe(1, 48_000.),
            data(1, 1, 100),
            // The user reads the description again, before the data has it.
            describe(2, 24_000.),
            data(2, 1, 101),
            // The new rate: a new file.
            data(3, 2, 102),
            // Two changes before one reply: version 3 is not known.
            data(4, 3, 103),
            data(5, 4, 104),
            describe(4, 24_000.),
            data(6, 4, 105),
            data(7, 5, 106),
            // A new subscription with the same version number.
            describe(5, 24_000.),
            data(1, 5, 0),
        ],
    );
    let progress = convert(&file);
    assert_eq!(progress.outcome, Outcome::Done, "{progress:?}");
    assert_eq!(
        progress.files,
        [folder.file("a.csv"), folder.file("a-2.csv")]
    );
    let text = std::fs::read_to_string(&progress.files[0]).unwrap();
    assert_eq!(check_csv(&text, &[1e-5]).len(), 2 * 22);
    let text = std::fs::read_to_string(&progress.files[1]).unwrap();
    let rows: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(rows.len(), 6 * 22);
    for (packet, (i, known)) in [
        (3, true),
        (4, false),
        (5, true),
        (6, true),
        (7, false),
        (1, true),
    ]
    .into_iter()
    .enumerate()
    {
        let row = rows[packet * 22];
        let start = format!("{},{:.9},", first(i), first(i) as f64 / 24_000.);
        assert!(row.starts_with(&start), "{row}");
        let empty = row.split(',').skip(2).filter(|f| f.is_empty()).count();
        assert_eq!(empty, if known { 0 } else { CHANNELS }, "{row}");
    }
}

#[test]
#[ignore = "needs sim_board: run docs/specs/scripts/get_stream_boards.sh"]
fn sim_board_agrees() {
    struct Board(std::process::Child);
    impl Drop for Board {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let folder = std::env::var("DSHUB_DATASTREAM").unwrap_or_else(|_| {
        let cache = std::env::var("XDG_CACHE_HOME")
            .unwrap_or_else(|_| format!("{}/.cache", std::env::var("HOME").unwrap()));
        format!("{cache}/dshub-datastream")
    });
    let free = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let _board = Board(
        std::process::Command::new(format!("{folder}/bin/sim_board"))
            .arg(free.port().to_string())
            .spawn()
            .expect("sim_board"),
    );
    std::thread::sleep(Duration::from_millis(200));
    let host = Host::new();
    let scale = f64::from(1e-5f32);
    for (mask, n, mode) in [
        (0xFF, 1, Mode::Pick),
        (0b1010_0001, 1, Mode::Pick),
        (0xFF, 10, Mode::Pick),
        (0xFF, 48, Mode::Mean),
    ] {
        host.start(free, mask, n, mode);
        std::thread::sleep(Duration::from_secs(1));
        // The rate comes from the source index and the clock of this computer.
        let (from, started) = (host.stream.snapshot().end, Instant::now());
        std::thread::sleep(Duration::from_secs(2));
        let to = host.stream.snapshot().end;
        let rate = (to - from) as f64 / started.elapsed().as_secs_f64();
        let view = host.stream.view();
        assert_eq!(view.state, State::Streaming);
        assert!(view
            .subscription
            .is_some_and(|s| s.mask == mask && s.decimation == n));
        no_loss(&view);
        assert!((47_000. ..49_000.).contains(&rate), "{rate} frames/s");
        let (columns, _) = host.frames();
        let channels = (0..8u64).filter(|c| mask & 1 << c != 0);
        let mut checked = 0;
        for (list, c) in columns.iter().zip(channels) {
            for (k, column) in list.iter().enumerate() {
                let i = column.cell;
                assert_eq!(i, list[0].cell + k as u64 * u64::from(n));
                let first = (i * 8 + c) as f64 - 100_000.;
                let value = match mode {
                    Mode::Pick => first,
                    Mode::Mean => f64::from((first + f64::from(n - 1) * 4.) as f32),
                };
                assert_eq!(column.last, value * scale, "channel {c}, index {i}");
                checked += 1;
            }
        }
        println!("mask {mask:#x} {mode:?} {n}: {checked} values, {rate:.0} frames/s, no loss");
    }
}
