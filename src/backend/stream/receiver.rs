//! The task that subscribes to a stream and receives it.
//!
//! One Tokio task has the socket. The interface sends commands to it, and
//! reads its state from [`Stream::view`] and the samples from
//! [`Stream::snapshot`]. The device identifies the subscriber by its address
//! and port, so one socket sends all requests and receives the data.
//!
//! Replies have no request number. The device answers in the sequence of the
//! requests, so data that comes before the reply to SUBSCRIBE belongs to an
//! older stream. Each reply to SUBSCRIBE starts a new stream, also a late
//! reply to a repeated request.
use super::protocol::{
    decode, Data, Descriptor, Kind, Message, Refusal, Request, Source, SourceState, SourceStatus,
    Subscribe, Subscription,
};
use super::record::{Disk, Format, Recorder, Recording};
use super::store::{Cause, Layout, Snapshot, Store};
use std::{
    collections::{BTreeMap, VecDeque},
    net::SocketAddr,
    path::PathBuf,
    sync::{mpsc as blocking, Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{net::UdpSocket, sync::mpsc, time::Instant};

/// The receive buffer that DSHub asks for, in bytes.
pub const WANTED_BUFFER: usize = 4 << 20;
/// Datagrams that the task reads before it looks at its timers.
const BATCH: usize = 64;
/// The rates are the mean of this number of STATUS times.
const RATE_TIMES: usize = 5;
/// The longest wait for the file of a recording when the application closes.
const LAST_WRITE: Duration = Duration::from_secs(10);

/// The times of the receiver. The tests use shorter ones.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// The wait for a reply before the request goes out again.
    pub reply: Duration,
    /// The number of times that a request goes out.
    pub tries: u32,
    /// The time between two STATUS requests.
    pub status: Duration,
    /// With no data for this time, the state is "No data".
    pub silence: Duration,
    /// The time between two tries to subscribe again.
    pub again: Duration,
    /// After this time with no stream, DSHub stops.
    pub give_up: Duration,
    /// The time between two tries while another host has the stream.
    pub free: Duration,
    /// The shortest time between two frames that new data asks for.
    pub notify: Duration,
}
impl Default for Timing {
    fn default() -> Self {
        Self {
            reply: Duration::from_millis(500),
            tries: 3,
            status: Duration::from_secs(1),
            silence: Duration::from_secs(1),
            again: Duration::from_secs(1),
            give_up: Duration::from_secs(30),
            free: Duration::from_secs(2),
            notify: Duration::from_millis(40),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub address: SocketAddr,
    pub subscribe: Subscribe,
    /// The time of raw samples in memory, in seconds.
    pub raw_seconds: f64,
    /// Try again until no other host has the stream.
    pub wait_until_free: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quiet {
    /// The device gives no reason.
    Unknown,
    Frozen,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum State {
    #[default]
    Stopped,
    Starting,
    Streaming,
    NoData(Quiet),
    /// The stream was lost, and this is try `attempt` to get it back.
    Reconnecting {
        attempt: u32,
    },
    /// Another host has the stream; DSHub tries again until it is free.
    WaitingUntilFree,
    Refused(Refusal),
    NoAnswer,
    /// The stream was lost, and DSHub stopped its tries.
    Lost,
    /// This computer cannot make or use the socket.
    Failed(String),
}
impl State {
    /// True while the receiver has or wants a subscription.
    pub fn active(&self) -> bool {
        matches!(
            self,
            Self::Starting
                | Self::Streaming
                | Self::NoData(_)
                | Self::Reconnecting { .. }
                | Self::WaitingUntilFree
        )
    }
}

/// Why the device has no description.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    NoAnswer,
    Refused(Refusal),
    Socket(String),
}

/// The counters since the last SUBSCRIBE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    pub packets: u64,
    /// Received frames, after the decimation.
    pub frames: u64,
    pub lost_packets: u64,
    /// Source frames that are missing for any cause.
    pub lost_frames: u64,
    /// The part of `lost_frames` that the device skipped.
    pub skipped_frames: u64,
    /// Late or double packets. They are not used.
    pub late: u64,
    /// Datagrams that are not correct.
    pub bad: u64,
    /// Data packets that do not agree with the subscription.
    pub foreign: u64,
}

/// The counters of the device since the last SUBSCRIBE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceCounters {
    pub state: SourceState,
    pub frames_gap: u32,
    /// Lost packets that the device did not send.
    pub packets_dropped: u32,
}

/// What the interface shows. It has no samples.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    pub state: State,
    pub address: Option<SocketAddr>,
    pub describing: bool,
    pub problem: Option<Problem>,
    pub sources: Vec<Source>,
    pub descriptors: BTreeMap<u8, Arc<Descriptor>>,
    /// The settings of the present or the last stream.
    pub settings: Option<Settings>,
    pub subscription: Option<Subscription>,
    pub counters: Counters,
    pub device: Option<DeviceCounters>,
    pub packets_per_s: f64,
    /// Received frames in a second, after the decimation.
    pub frames_per_s: f64,
    /// How many times DSHub subscribed again by itself since Start.
    pub interruptions: u32,
    /// The size that the system uses for the receive buffer, in bytes.
    pub buffer: usize,
}

/// Finds each loss from the sequence and the index of the packets.
#[derive(Debug, Default)]
struct Tracker {
    /// The sequence and the index of the next packet.
    expected: Option<(u32, u64)>,
    counters: Counters,
}

#[derive(Debug, PartialEq)]
enum Verdict {
    /// Use the packet. The cause tells why it does not continue the last one.
    Use(Option<Cause>),
    /// Late or double.
    Drop,
}

impl Tracker {
    fn check(&mut self, data: &Data) -> Verdict {
        let count = &mut self.counters;
        let mut cause = None;
        match self.expected {
            None => {
                // Packets of this stream that got lost before the first one.
                count.lost_packets += u64::from(data.sequence);
                count.skipped_frames += u64::from(data.gap_frames);
                count.lost_frames += u64::from(data.gap_frames);
            }
            Some((sequence, index)) => {
                let packets = data.sequence.wrapping_sub(sequence);
                if packets > u32::MAX / 2 {
                    count.late += 1;
                    return Verdict::Drop;
                }
                count.lost_packets += u64::from(packets);
                match data.first_index.checked_sub(index) {
                    None => cause = Some(Cause::Restarted),
                    Some(0) => {}
                    Some(frames) => {
                        let skipped = if packets == 0 {
                            frames
                        } else {
                            frames.min(data.gap_frames.into())
                        };
                        count.lost_frames += frames;
                        count.skipped_frames += skipped;
                        cause = Some(Cause::Lost {
                            packets,
                            frames,
                            skipped,
                        });
                    }
                }
            }
        }
        count.packets += 1;
        count.frames += u64::from(data.frames);
        self.expected = Some((data.sequence.wrapping_add(1), data.end_index()));
        Verdict::Use(cause)
    }
}

enum Command {
    Describe(SocketAddr),
    Start(Settings),
    Stop,
    Record(Recorder),
    StopRecord,
    Close(blocking::Sender<()>),
}

struct Shared {
    view: Mutex<View>,
    store: Mutex<Store>,
    /// The present or the last recording.
    recording: Mutex<Option<Recording>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The handle of the interface. The stream ends when it is dropped.
pub struct Stream {
    commands: mpsc::UnboundedSender<Command>,
    shared: Arc<Shared>,
}

impl Stream {
    /// Starts the task. `notify` asks for a new frame of the interface.
    pub fn new(
        runtime: &tokio::runtime::Handle,
        timing: Timing,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let (commands, inbox) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            view: Mutex::default(),
            store: Mutex::default(),
            recording: Mutex::default(),
        });
        runtime.spawn(Receiver::new(timing, shared.clone(), Box::new(notify)).run(inbox));
        Self { commands, shared }
    }

    /// Reads all sources and channels of a device. During a stream, it works
    /// only for the device of the stream.
    pub fn describe(&self, address: SocketAddr) {
        let _ = self.commands.send(Command::Describe(address));
    }
    /// Starts a new stream, also in place of the present one.
    pub fn start(&self, settings: Settings) {
        let _ = self.commands.send(Command::Start(settings));
    }
    /// Stops the stream. The data stays.
    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }
    /// Records the received data of the present stream. The recording ends
    /// with the stream. An interruption does not end it.
    pub fn record(&self, path: PathBuf, format: Format, disk: Disk) {
        let recorder = Recorder::new(path, format, disk);
        *lock(&self.shared.recording) = Some(recorder.handle());
        let _ = self.commands.send(Command::Record(recorder));
    }
    /// Ends the recording. The stream continues.
    pub fn stop_record(&self) {
        let _ = self.commands.send(Command::StopRecord);
    }
    /// The present or the last recording.
    pub fn recording(&self) -> Option<Recording> {
        lock(&self.shared.recording).clone()
    }
    /// Sends UNSUBSCRIBE and waits until it is sent, at most 200 ms. Then it
    /// waits until the file of a recording is complete. Use it when the
    /// application closes.
    pub fn close(&self) {
        let (done, wait) = blocking::channel();
        if self.commands.send(Command::Close(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_millis(200));
        }
        let end = std::time::Instant::now() + LAST_WRITE;
        while self.recording().is_some_and(|r| r.running()) && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub fn view(&self) -> View {
        lock(&self.shared.view).clone()
    }
    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared.store).snapshot()
    }
    /// The memory of the received data, in bytes.
    pub fn bytes(&self) -> usize {
        lock(&self.shared.store).bytes()
    }
}

/// Without the wait, the runtime can end before the task sends UNSUBSCRIBE.
impl Drop for Stream {
    fn drop(&mut self) {
        self.close();
    }
}

/// A request that waits for its reply.
struct Pending {
    request: Request,
    /// How many times the request can still go out.
    left: u32,
    again: Instant,
}

/// The steps to a running stream.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    /// DESCRIBE: the types and scales of the channels.
    Describe,
    /// STATUS: the counters of the device before the stream.
    Baseline,
    Subscribe,
    Live,
    /// Try again at this time.
    Wait(Instant),
}

struct Link {
    address: SocketAddr,
    socket: UdpSocket,
    /// The same socket, for a send that does not wait.
    out: socket2::Socket,
    buffer: usize,
}

impl Link {
    fn open(address: SocketAddr) -> std::io::Result<Self> {
        let domain = socket2::Domain::for_address(address);
        let socket = socket2::Socket::new(domain, socket2::Type::DGRAM, None)?;
        // The system can refuse the size or use a smaller one. The stream
        // still works, so this is no error; the interface shows the size.
        let _ = socket.set_recv_buffer_size(WANTED_BUFFER);
        let buffer = socket.recv_buffer_size()?;
        socket.set_nonblocking(true)?;
        // A connected socket accepts datagrams only from this address.
        socket.connect(&address.into())?;
        let out = socket.try_clone()?;
        Ok(Self {
            address,
            socket: UdpSocket::from_std(socket.into())?,
            out,
            buffer,
        })
    }
    fn send(&self, request: &Request) {
        // A lost request goes out again, so an error needs no action here.
        let _ = self.out.send(&request.encode());
    }
    /// True if datagrams wait in the receive buffer.
    fn has_more(&self) -> bool {
        let peek = self.out.peek(&mut [std::mem::MaybeUninit::uninit()]);
        // Windows gives an error for a datagram that is longer than the
        // buffer here, but this datagram is there too.
        !peek.is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
    }
}

async fn receive(link: Option<&Link>, buffer: &mut [u8]) -> std::io::Result<usize> {
    match link {
        Some(link) => link.socket.recv(buffer).await,
        None => std::future::pending().await,
    }
}

struct Receiver {
    timing: Timing,
    shared: Arc<Shared>,
    notify: Box<dyn Fn() + Send>,
    link: Option<Link>,
    pending: Vec<Pending>,
    /// DESCRIBE requests that wait. Only one goes out at a time.
    questions: VecDeque<Request>,
    phase: Phase,
    settings: Option<Settings>,
    descriptor: Option<Arc<Descriptor>>,
    /// The datagram of `descriptor`, for a recording.
    description: Vec<u8>,
    recorder: Option<Recorder>,
    /// The next reply to SUBSCRIBE starts with an empty store.
    fresh: bool,
    /// The next packet comes after an interruption.
    interrupted: bool,
    tracker: Tracker,
    baseline: Option<SourceStatus>,
    lease: Duration,
    renew: Instant,
    /// The next STATUS and the next calculation of the rates.
    second: Instant,
    /// The counters of the last seconds, for the rates.
    counted: VecDeque<(Instant, Counters)>,
    last_data: Instant,
    last_status: Option<(Instant, SourceState)>,
    /// When the stream was lost, and the tries since then.
    lost: Option<(Instant, u32)>,
    changed: bool,
    next_notify: Instant,
}

impl Receiver {
    fn new(timing: Timing, shared: Arc<Shared>, notify: Box<dyn Fn() + Send>) -> Self {
        let now = Instant::now();
        Self {
            timing,
            shared,
            notify,
            link: None,
            pending: vec![],
            questions: VecDeque::new(),
            phase: Phase::Idle,
            settings: None,
            descriptor: None,
            description: vec![],
            recorder: None,
            fresh: true,
            interrupted: false,
            tracker: Tracker::default(),
            baseline: None,
            lease: Duration::from_secs(2),
            renew: now,
            second: now,
            counted: VecDeque::new(),
            last_data: now,
            last_status: None,
            lost: None,
            changed: false,
            next_notify: now,
        }
    }

    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Command>) {
        let mut buffer = [0; 2048];
        loop {
            let wake = self.next_wake();
            tokio::select! {
                command = inbox.recv() => match command {
                    None => return self.leave(),
                    Some(Command::Record(recorder)) => self.record(recorder),
                    Some(Command::StopRecord) => self.recorder = None,
                    Some(Command::Close(done)) => {
                        self.recorder = None;
                        self.leave();
                        let _ = done.send(());
                        return;
                    }
                    Some(Command::Describe(address)) => self.describe(address),
                    Some(Command::Start(settings)) => self.start(settings),
                    Some(Command::Stop) => self.stop(),
                },
                result = receive(self.link.as_ref(), &mut buffer) => {
                    let mut result = result;
                    for left in (0..BATCH).rev() {
                        match result {
                            Ok(size) => self.datagram(&buffer[..size]),
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            // The system tells here that a request did not
                            // arrive (for example, a closed port). The wait
                            // for the reply finds this too. The short sleep
                            // prevents a loop on a permanent error.
                            Err(_) => {
                                tokio::time::sleep(Duration::from_millis(1)).await;
                                break;
                            }
                        }
                        // Read only what this loop still uses: a datagram
                        // that is read here and not used is lost.
                        let Some(link) = self.link.as_ref().filter(|_| left > 0) else {
                            break;
                        };
                        result = link.socket.try_recv(&mut buffer);
                    }
                }
                _ = tokio::time::sleep_until(wake) => {}
            }
            self.timers();
        }
    }

    /// Changes what the interface shows.
    fn show(&mut self, change: impl FnOnce(&mut View)) {
        change(&mut lock(&self.shared.view));
        self.changed = true;
    }
    fn set_state(&mut self, state: State) {
        if lock(&self.shared.view).state != state {
            self.show(|v| v.state = state);
            // A new state shows at once.
            self.next_notify = Instant::now();
        }
    }

    fn connect(&mut self, address: SocketAddr) -> Result<(), String> {
        if self.link.as_ref().is_some_and(|l| l.address == address) {
            return Ok(());
        }
        self.leave();
        self.link = None;
        self.pending.clear();
        self.questions.clear();
        self.phase = Phase::Idle;
        let link = Link::open(address).map_err(|e| e.to_string())?;
        let buffer = link.buffer;
        self.link = Some(link);
        self.show(|v| {
            v.address = Some(address);
            v.buffer = buffer;
            v.sources.clear();
            v.descriptors.clear();
            v.describing = false;
            v.problem = None;
        });
        Ok(())
    }

    /// Tells the device that this host leaves. There is no wait for a reply:
    /// if the request is lost, the lease ends the stream.
    fn leave(&self) {
        if let Some(link) = self.link.as_ref().filter(|_| self.phase != Phase::Idle) {
            link.send(&Request::Unsubscribe);
            link.send(&Request::Unsubscribe);
        }
    }

    fn ask(&mut self, request: Request) {
        let kind = request.kind();
        self.pending.retain(|p| p.request.kind() != kind);
        if let Some(link) = &self.link {
            link.send(&request);
        }
        self.pending.push(Pending {
            request,
            left: self.timing.tries.saturating_sub(1),
            again: Instant::now() + self.timing.reply,
        });
    }

    /// Sends the next DESCRIBE, if no DESCRIBE waits for its reply.
    fn next_question(&mut self) {
        if self.waits_for(Kind::Describe) {
            return;
        }
        match self.questions.pop_front() {
            Some(request) => self.ask(request),
            None => {
                if lock(&self.shared.view).describing {
                    self.show(|v| v.describing = false);
                }
            }
        }
    }
    fn waits_for(&self, kind: Kind) -> bool {
        self.pending.iter().any(|p| p.request.kind() == kind)
    }

    fn describe(&mut self, address: SocketAddr) {
        let other = self.link.as_ref().is_some_and(|l| l.address != address);
        if other && self.phase != Phase::Idle {
            return;
        }
        if let Err(e) = self.connect(address) {
            return self.show(|v| {
                v.address = Some(address);
                v.problem = Some(Problem::Socket(e));
            });
        }
        self.show(|v| {
            v.describing = true;
            v.problem = None;
        });
        if !self.questions.contains(&Request::Sources) {
            self.questions.push_back(Request::Sources);
        }
        self.next_question();
    }

    fn record(&mut self, recorder: Recorder) {
        if self.phase == Phase::Live {
            recorder.description(&self.description);
        }
        // With no stream, the recording ends here.
        self.recorder = (self.phase != Phase::Idle).then_some(recorder);
    }
    /// Gives a datagram to the recording, if there is one.
    fn keep(&mut self, write: impl FnOnce(&Recorder) -> bool) {
        // After an error, the recording is not there any more. The interface
        // shows the error.
        if self.recorder.as_ref().is_some_and(|r| !write(r)) {
            self.recorder = None;
            self.changed = true;
        }
    }

    fn start(&mut self, settings: Settings) {
        self.recorder = None;
        self.lost = None;
        self.fresh = true;
        self.settings = Some(settings);
        let connected = self.connect(settings.address);
        self.show(|v| {
            v.settings = Some(settings);
            v.interruptions = 0;
        });
        match connected {
            Ok(()) => self.begin(),
            Err(e) => self.set_state(State::Failed(e)),
        }
    }

    /// The first step to a stream: DESCRIBE, STATUS, SUBSCRIBE.
    fn begin(&mut self) {
        let Some(settings) = self.settings else {
            return;
        };
        self.pending.clear();
        self.phase = Phase::Describe;
        let request = Request::Describe(settings.subscribe.source);
        self.questions.retain(|q| *q != request);
        self.ask(request);
        self.set_state(match self.lost {
            Some((_, attempt)) => State::Reconnecting { attempt },
            None => State::Starting,
        });
    }

    /// Ends the stream with this state. The data stays.
    fn end(&mut self, state: State) {
        self.recorder = None;
        self.phase = Phase::Idle;
        self.lost = None;
        self.pending.clear();
        self.show(|v| {
            v.subscription = None;
            v.packets_per_s = 0.;
            v.frames_per_s = 0.;
        });
        self.set_state(state);
        self.next_question();
    }

    fn stop(&mut self) {
        if self.phase != Phase::Idle {
            self.end(State::Stopped);
            self.ask(Request::Unsubscribe);
        } else {
            self.set_state(State::Stopped);
        }
    }

    /// The stream is lost: subscribe again, now or after the usual wait.
    fn reconnect(&mut self, now: Instant) {
        let (since, attempt) = self.lost.unwrap_or((now, 0));
        if now - since >= self.timing.give_up {
            self.leave();
            return self.end(State::Lost);
        }
        self.lost = Some((since, attempt + 1));
        if attempt == 0 {
            // One change, so that the interface never shows a new
            // interruption together with the old state.
            self.show(|v| {
                v.interruptions += 1;
                v.state = State::Reconnecting { attempt: 1 };
            });
            self.begin();
        } else {
            self.pending.clear();
            self.phase = Phase::Wait(now + self.timing.again);
            self.set_state(State::Reconnecting {
                attempt: attempt + 1,
            });
        }
    }

    fn datagram(&mut self, datagram: &[u8]) {
        let now = Instant::now();
        match decode(datagram) {
            Err(_) => {
                self.tracker.counters.bad += 1;
                self.changed = true;
            }
            Ok(Message::Data(data)) => self.data(&data, datagram, now),
            Ok(Message::Sources(sources)) => {
                self.answered(Kind::Describe);
                for source in &sources {
                    let request = Request::Describe(source.id);
                    if !self.questions.contains(&request) {
                        self.questions.push_back(request);
                    }
                }
                self.show(|v| {
                    v.descriptors
                        .retain(|id, _| sources.iter().any(|s| s.id == *id));
                    v.sources = sources;
                });
                self.next_question();
            }
            Ok(Message::Descriptor(descriptor)) => self.descriptor(Arc::new(descriptor), datagram),
            Ok(Message::Status { sources, .. }) => self.status(&sources, now),
            Ok(Message::Subscribed(subscription)) => self.subscribed(subscription, now),
            Ok(Message::Renewed { lease_ms }) => {
                if lease_ms > 0 {
                    self.lease = Duration::from_millis(lease_ms.into());
                }
            }
            Ok(Message::Unsubscribed) => self.answered(Kind::Unsubscribe),
            Ok(Message::Refused(kind, refusal)) => self.refused(kind, refusal, now),
        }
    }

    fn answered(&mut self, kind: Kind) {
        self.pending.retain(|p| p.request.kind() != kind);
    }

    fn source(&self) -> Option<u8> {
        self.settings.map(|s| s.subscribe.source)
    }

    fn descriptor(&mut self, descriptor: Arc<Descriptor>, datagram: &[u8]) {
        let id = descriptor.source.id;
        self.pending.retain(|p| p.request != Request::Describe(id));
        self.show(|v| {
            v.descriptors.insert(id, descriptor.clone());
            if let Some(source) = v.sources.iter_mut().find(|s| s.id == id) {
                *source = descriptor.source.clone();
            }
        });
        if self.source() == Some(id) {
            self.descriptor = Some(descriptor.clone());
            self.description = datagram.to_vec();
            match self.phase {
                Phase::Describe => {
                    self.phase = Phase::Baseline;
                    self.ask(Request::Status);
                }
                Phase::Live => {
                    self.keep(|r| r.description(datagram));
                    let fits = lock(&self.shared.store).describe(descriptor.clone());
                    if !fits {
                        // The rate or a type is a new one: a new time line.
                        self.reset_store(descriptor);
                    }
                }
                _ => {}
            }
        }
        self.next_question();
    }

    fn reset_store(&mut self, descriptor: Arc<Descriptor>) {
        if let Some(settings) = self.settings {
            let s = settings.subscribe;
            let layout = Layout::new(&descriptor, s.mask, s.decimation, s.mode);
            lock(&self.shared.store).reset(layout, descriptor, settings.raw_seconds);
        }
    }

    fn status(&mut self, sources: &[SourceStatus], now: Instant) {
        self.answered(Kind::Status);
        let own = self.source();
        let status = sources.iter().find(|s| Some(s.id) == own).copied();
        match self.phase {
            Phase::Baseline => {
                self.baseline = status;
                self.phase = Phase::Subscribe;
                if let Some(settings) = self.settings {
                    self.ask(Request::Subscribe(settings.subscribe));
                }
            }
            Phase::Live => {
                let (Some(status), Some(base)) = (status, self.baseline) else {
                    return;
                };
                self.last_status = Some((now, status.state));
                self.show(|v| {
                    v.device = Some(DeviceCounters {
                        state: status.state,
                        frames_gap: status.frames_gap.wrapping_sub(base.frames_gap),
                        packets_dropped: status
                            .packets_dropped_tx
                            .wrapping_sub(base.packets_dropped_tx),
                    });
                });
            }
            _ => {}
        }
    }

    fn subscribed(&mut self, subscription: Subscription, now: Instant) {
        let (Some(settings), Some(descriptor)) = (self.settings, self.descriptor.clone()) else {
            return;
        };
        let wanted = settings.subscribe;
        let agrees = (
            subscription.mask,
            subscription.decimation,
            subscription.mode,
        ) == (wanted.mask, wanted.decimation, wanted.mode);
        // A late reply to a request with other settings, or after a Stop.
        if !agrees || !matches!(self.phase, Phase::Subscribe | Phase::Live) {
            return;
        }
        self.answered(Kind::Subscribe);
        let keep = !std::mem::take(&mut self.fresh) && {
            let mut store = lock(&self.shared.store);
            let fits = store.fits(&descriptor);
            if fits {
                store.resubscribed(descriptor.clone());
            }
            fits
        };
        if !keep {
            self.reset_store(descriptor);
        }
        self.interrupted = keep;
        let description = std::mem::take(&mut self.description);
        self.keep(|r| r.description(&description));
        self.description = description;
        self.phase = Phase::Live;
        self.tracker = Tracker::default();
        self.lease = Duration::from_millis(subscription.lease_ms.into());
        self.renew = now + self.lease / 4;
        self.second = now + self.timing.status;
        self.counted = [(now, Counters::default())].into();
        self.last_data = now;
        self.last_status = None;
        self.show(|v| {
            v.subscription = Some(subscription);
            v.counters = Counters::default();
            v.device = None;
        });
    }

    fn refused(&mut self, kind: Option<Kind>, refusal: Refusal, now: Instant) {
        match kind {
            Some(Kind::Renew) => {
                if self.phase == Phase::Live && refusal == Refusal::NotSubscribed {
                    self.reconnect(now);
                }
            }
            Some(Kind::Subscribe) if self.phase == Phase::Subscribe => {
                self.answered(Kind::Subscribe);
                if refusal == Refusal::Full && self.settings.is_some_and(|s| s.wait_until_free) {
                    self.phase = Phase::Wait(now + self.timing.free);
                    self.set_state(State::WaitingUntilFree);
                } else {
                    self.end(State::Refused(refusal));
                }
            }
            Some(Kind::Describe) if self.waits_for(Kind::Describe) => {
                self.answered(Kind::Describe);
                if self.phase == Phase::Describe {
                    return self.end(State::Refused(refusal));
                }
                self.show(|v| v.problem = Some(Problem::Refused(refusal)));
                self.next_question();
            }
            Some(Kind::Unsubscribe) => self.answered(Kind::Unsubscribe),
            Some(Kind::Status) if self.phase == Phase::Baseline => {
                self.end(State::Refused(refusal));
            }
            _ => {}
        }
    }

    fn data(&mut self, data: &Data, datagram: &[u8], now: Instant) {
        let (Phase::Live, Some(settings)) = (self.phase, self.settings) else {
            return;
        };
        let wanted = settings.subscribe;
        if (data.source, data.mask, data.decimation, data.mode)
            != (wanted.source, wanted.mask, wanted.decimation, wanted.mode)
        {
            self.tracker.counters.foreign += 1;
            return;
        }
        let Verdict::Use(mut cause) = self.tracker.check(data) else {
            return;
        };
        self.keep(|r| r.data(datagram));
        if std::mem::take(&mut self.interrupted) {
            cause = Some(Cause::Interrupted { frames: 0 });
        }
        let elapsed = (now - self.last_data).as_secs_f64();
        let unknown = {
            let mut store = lock(&self.shared.store);
            store.push(data, cause, elapsed);
            store.needs_descriptor()
        };
        if unknown && !self.waits_for(Kind::Describe) {
            self.ask(Request::Describe(wanted.source));
        }
        self.last_data = now;
        self.lost = None;
        self.changed = true;
        self.set_state(State::Streaming);
    }

    /// The time with no data after which the state is "No data".
    fn silence(&self) -> Duration {
        let rate = self.descriptor.as_ref().map_or(1., |d| d.source.rate_hz);
        let n = self.settings.map_or(1, |s| s.subscribe.decimation);
        let group = Duration::try_from_secs_f32(3. * f32::from(n) / rate);
        self.timing.silence.max(group.unwrap_or_default())
    }

    fn next_wake(&self) -> Instant {
        let mut wake = Instant::now() + Duration::from_secs(3600);
        for p in &self.pending {
            wake = wake.min(p.again);
        }
        match self.phase {
            Phase::Live => wake = wake.min(self.renew).min(self.second),
            Phase::Wait(until) => wake = wake.min(until),
            _ => {}
        }
        if self.changed {
            wake = wake.min(self.next_notify);
        }
        wake
    }

    fn timers(&mut self) {
        let now = Instant::now();
        // On a slow computer, a reply can wait behind much data in the
        // receive buffer. It is not late: read the buffer first.
        let late = self.pending.iter().any(|p| p.again <= now)
            && !self.link.as_ref().is_some_and(Link::has_more);
        for i in (0..self.pending.len()).rev().filter(|_| late) {
            let p = &mut self.pending[i];
            if p.again > now {
                continue;
            }
            if p.left == 0 {
                let request = self.pending.swap_remove(i).request;
                self.no_answer(request, now);
                // The list can be a new one.
                break;
            }
            p.left -= 1;
            p.again = now + self.timing.reply;
            if let Some(link) = &self.link {
                link.send(&p.request);
            }
        }
        if matches!(self.phase, Phase::Wait(until) if until <= now) {
            self.begin();
        }
        if self.phase == Phase::Live {
            self.live_timers(now);
        }
        if self.changed && self.next_notify <= now {
            self.changed = false;
            self.next_notify = now + self.timing.notify;
            lock(&self.shared.view).counters = self.tracker.counters;
            (self.notify)();
        }
    }

    fn live_timers(&mut self, now: Instant) {
        let Some(link) = &self.link else { return };
        if self.renew <= now {
            link.send(&Request::Renew);
            // From the planned time, so that a late wake does not add up.
            let next = self.renew + self.lease / 4;
            self.renew = if next > now {
                next
            } else {
                now + self.lease / 4
            };
        }
        if self.second <= now {
            link.send(&Request::Status);
            self.second = now + self.timing.status;
            // The packets come in groups, so a short time gives a rate that
            // is not exact.
            let counters = self.tracker.counters;
            let (from, before) = *self.counted.front().unwrap_or(&(now, counters));
            let seconds = (now - from).as_secs_f64().max(1e-3);
            self.counted.push_back((now, counters));
            if self.counted.len() > RATE_TIMES {
                self.counted.pop_front();
            }
            self.show(|v| {
                v.packets_per_s = (counters.packets - before.packets) as f64 / seconds;
                v.frames_per_s = (counters.frames - before.frames) as f64 / seconds;
            });
        }
        let silence = now - self.last_data;
        let limit = self.silence();
        // After a stop of this computer, the data can still be in the buffer.
        if silence < limit || self.link.as_ref().is_some_and(Link::has_more) {
            return;
        }
        // The last STATUS tells why no data comes, if it is newer than the
        // data and not old itself.
        let quiet = match self.last_status {
            Some((at, state)) if at > self.last_data && now - at < self.timing.status * 7 / 2 => {
                match state {
                    SourceState::Frozen => Quiet::Frozen,
                    SourceState::Stopped => Quiet::Stopped,
                    _ => Quiet::Unknown,
                }
            }
            _ => Quiet::Unknown,
        };
        if quiet != Quiet::Unknown {
            self.lost = None;
            self.set_state(State::NoData(quiet));
        } else if silence >= limit + self.timing.status * 3 / 2 {
            self.reconnect(now);
        } else if self.lost.is_none() {
            self.set_state(State::NoData(quiet));
        }
    }

    fn no_answer(&mut self, request: Request, now: Instant) {
        let own = matches!(
            (self.phase, request),
            (Phase::Describe, Request::Describe(_))
                | (Phase::Baseline, Request::Status)
                | (Phase::Subscribe, Request::Subscribe(_))
        );
        if own {
            if self.lost.is_some() {
                self.reconnect(now);
            } else {
                self.leave();
                self.end(State::NoAnswer);
            }
        } else if request.kind() == Kind::Describe && self.phase != Phase::Live {
            self.questions.clear();
            self.show(|v| {
                v.describing = false;
                v.problem = Some(Problem::NoAnswer);
            });
        }
        // During a stream, the next packet asks again.
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::testing;
    use super::*;

    /// Checks a packet with 10 frames of one channel.
    fn check(t: &mut Tracker, n: u16, sequence: u32, index: u64, gap: u32) -> Verdict {
        let mut bytes = testing::packet(0, 1, n, sequence, index, 0..10);
        bytes[32..36].copy_from_slice(&gap.to_le_bytes());
        match decode(&bytes) {
            Ok(Message::Data(d)) => t.check(&d),
            other => panic!("{other:?}"),
        }
    }
    fn lost(packets: u32, frames: u64, skipped: u64) -> Verdict {
        Verdict::Use(Some(Cause::Lost {
            packets,
            frames,
            skipped,
        }))
    }
    const GOOD: Verdict = Verdict::Use(None);

    #[test]
    fn packets_with_no_loss_have_no_break() {
        for n in [1, 10] {
            let mut t = Tracker::default();
            for k in 0..100 {
                let index = 77 + u64::from(k) * 10 * u64::from(n);
                assert_eq!(check(&mut t, n, k, index, 0), GOOD);
            }
            let expected = Counters {
                packets: 100,
                frames: 1000,
                ..Default::default()
            };
            assert_eq!(t.counters, expected);
        }
    }

    #[test]
    fn a_jump_of_the_sequence_is_a_lost_packet() {
        let mut t = Tracker::default();
        assert_eq!(check(&mut t, 1, 0, 0, 0), GOOD);
        assert_eq!(check(&mut t, 1, 3, 30, 0), lost(2, 20, 0));
        // The count continues over the end of u32.
        t.expected = Some((u32::MAX, 40));
        assert_eq!(check(&mut t, 1, u32::MAX, 40, 0), GOOD);
        assert_eq!(check(&mut t, 1, 0, 50, 0), GOOD);
        t.expected = Some((u32::MAX, 60));
        assert_eq!(check(&mut t, 1, 1, 80, 0), lost(2, 20, 0));
        assert_eq!((t.counters.lost_packets, t.counters.lost_frames), (4, 40));
        assert_eq!(t.counters.skipped_frames, 0);
    }

    #[test]
    fn late_and_double_packets_are_dropped() {
        let mut t = Tracker::default();
        check(&mut t, 1, 0, 0, 0);
        assert_eq!(check(&mut t, 1, 2, 20, 0), lost(1, 10, 0));
        assert_eq!(check(&mut t, 1, 1, 10, 0), Verdict::Drop);
        assert_eq!(check(&mut t, 1, 2, 20, 0), Verdict::Drop);
        assert_eq!(check(&mut t, 1, 3, 30, 0), GOOD);
        assert_eq!((t.counters.late, t.counters.packets), (2, 3));
        // Across the end of u32.
        t.expected = Some((0, 1000));
        assert_eq!(check(&mut t, 1, u32::MAX, 990, 0), Verdict::Drop);
    }

    #[test]
    fn a_gap_of_the_device_is_skipped_frames() {
        let mut t = Tracker::default();
        check(&mut t, 1, 0, 0, 0);
        assert_eq!(check(&mut t, 1, 1, 1010, 1000), lost(0, 1000, 1000));
        // With N = 10, the frames of the group in work are lost too.
        let mut t = Tracker::default();
        check(&mut t, 10, 0, 0, 0);
        assert_eq!(check(&mut t, 10, 1, 1007, 903), lost(0, 907, 907));
        assert_eq!(check(&mut t, 10, 2, 1107, 0), GOOD);
        assert_eq!(t.counters.lost_packets, 0);
    }

    #[test]
    fn a_gap_and_a_lost_packet_are_separate() {
        let mut t = Tracker::default();
        check(&mut t, 1, 0, 0, 0);
        assert_eq!(check(&mut t, 1, 2, 520, 500), lost(1, 510, 500));
        // The packet with the gap is lost: the cause is not known, so the
        // frames belong to the lost packet.
        assert_eq!(check(&mut t, 1, 4, 1540, 0), lost(1, 1010, 0));
        assert_eq!(t.counters.skipped_frames, 500);
        assert_eq!(t.counters.lost_frames, 1520);
    }

    #[test]
    fn an_index_that_goes_back_is_a_new_time_line() {
        let mut t = Tracker::default();
        check(&mut t, 1, 0, 5000, 0);
        assert_eq!(
            check(&mut t, 1, 1, 100, 0),
            Verdict::Use(Some(Cause::Restarted))
        );
        assert_eq!(check(&mut t, 1, 2, 110, 0), GOOD);
        assert_eq!(t.counters.lost_frames, 0);
    }

    #[test]
    fn packets_lost_before_the_first_one_are_counted() {
        let mut t = Tracker::default();
        assert_eq!(check(&mut t, 1, 4, 900, 0), GOOD);
        assert_eq!(t.counters.lost_packets, 4);
    }
}
