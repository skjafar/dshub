use crate::runtime::{AppHandle, Event};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::communicator::{
    emit_log, make_control_packet, make_read_packet, make_sys_cmd_packet, make_write_packet,
    owner_request, run_communicator, ControlStep, DeviceRequest, Link, Origin, RELEASE_TIME,
};
use crate::types::*;

/// Upper bound for opening a transport, including the first reply.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// Upper bound for the first reply on TCP.
const FIRST_REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// The error when the device closes a new TCP connection before its first reply.
pub const CLIENT_LIMIT: &str = "The device closed the connection at once. Possibly another client \
     has it: a device has one TCP client at a time";
const RECONNECT_MIN_DELAY: Duration = Duration::from_secs(1);
const RECONNECT_MAX_DELAY: Duration = Duration::from_secs(10);
/// Capacity of the per-connection request queue (matches the original MAX_QUEUE_SIZE).
const QUEUE_CAPACITY: usize = 100;

// ── Reconnect parameters ──────────────────────────────────────────────────────

#[derive(Clone)]
pub struct ReconnectParams {
    pub ip: String,
    pub port: u16,
    pub interface_type: InterfaceType,
    pub device_name: Option<String>,
}

// ── Managed application state ─────────────────────────────────────────────────

/// Spaces outbound device requests at the user's `requestRateLimit`.
///
/// Each caller reserves the next free slot and sleeps until it, so the limit
/// holds however many poll tasks ask at once. (A token bucket that let every
/// waiting caller sleep the same deficit admitted them all together.)
pub struct RateLimiter {
    /// The earliest instant the next request may be sent.
    next: std::sync::Mutex<tokio::time::Instant>,
}

impl RateLimiter {
    fn new() -> Self {
        RateLimiter {
            next: std::sync::Mutex::new(tokio::time::Instant::now()),
        }
    }

    /// Waits until one request may be sent. A `limit` of 0 disables limiting.
    pub async fn acquire(&self, limit: u32) {
        if limit == 0 {
            return;
        }
        let interval = Duration::from_secs_f64(1. / limit as f64);
        let at = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            let at = (*next).max(tokio::time::Instant::now());
            *next = at + interval;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

/// Link health for the status bar, updated by the communicator without locks.
#[derive(Default)]
pub struct LinkMetrics {
    /// Round-trip time of the last answered request, in microseconds.
    pub round_trip_us: std::sync::atomic::AtomicU64,
    /// Requests answered since start.
    pub answered: std::sync::atomic::AtomicU64,
    /// Requests that timed out since start.
    pub timeouts: std::sync::atomic::AtomicU64,
}

pub struct AppState {
    pub metrics: LinkMetrics,
    /// Sender half of the communicator channel; None when not connected
    pub communicator_tx: tokio::sync::Mutex<Option<mpsc::Sender<DeviceRequest>>>,
    /// Liveness heartbeat for the current connection; aborted on disconnect.
    pub heartbeat: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    /// Asks the communicator to release Control and to close the connection. The
    /// inner sender reports the end.
    pub close: tokio::sync::Mutex<Option<oneshot::Sender<oneshot::Sender<()>>>>,
    /// The value of CONTROL_INTERFACE while this connection has the Control
    /// that it took; else 0.
    pub control_taken: AtomicI32,
    /// Current device connection info (for takeControl to know interface type)
    pub connection: tokio::sync::Mutex<Option<DeviceConnection>>,
    /// Lock-free log filter, read by the communicator on every request
    pub log_filter: Arc<LogFilter>,
    /// Enforces the user's `requestRateLimit` setting
    pub rate_limiter: RateLimiter,
    /// Prevents concurrent scans (shared as Arc for spawned tasks)
    pub is_scanning: Arc<tokio::sync::Mutex<bool>>,
    /// Stop token for the *current* connection's supervisor.
    ///
    /// Replaced wholesale on every connect rather than cleared, so a supervisor
    /// belonging to a previous connection can never be re-enabled and race the
    /// new one for `communicator_tx`.
    pub connection_token: tokio::sync::Mutex<Arc<AtomicBool>>,
    /// Per-address poll subscriber bookkeeping — which widgets want which
    /// addresses, at what rate. Survives every connect, disconnect and
    /// reconnect; only an explicit unsubscribe removes an entry.
    pub poll_subscriptions: tokio::sync::Mutex<crate::poll::PollSubscriptions>,
    /// Live poll tasks for `poll_subscriptions`' current entries, aborted on
    /// disconnect and respawned by `poll::resume_poll_subscriptions`.
    pub poll_tasks: tokio::sync::Mutex<crate::poll::PollTasks>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        AppState {
            metrics: LinkMetrics::default(),
            communicator_tx: tokio::sync::Mutex::new(None),
            heartbeat: tokio::sync::Mutex::new(None),
            close: tokio::sync::Mutex::new(None),
            control_taken: AtomicI32::new(0),
            connection: tokio::sync::Mutex::new(None),
            log_filter: Arc::new(LogFilter::new()),
            rate_limiter: RateLimiter::new(),
            is_scanning: Arc::new(tokio::sync::Mutex::new(false)),
            connection_token: tokio::sync::Mutex::new(Arc::new(AtomicBool::new(true))),
            poll_subscriptions: tokio::sync::Mutex::new(crate::poll::PollSubscriptions::new()),
            poll_tasks: tokio::sync::Mutex::new(Default::default()),
        }
    }
}

impl AppState {
    /// Requests waiting in the queue and its capacity, or `None` when not
    /// connected or the sender is momentarily locked. Never blocks.
    pub fn queue_depth(&self) -> Option<(usize, usize)> {
        let guard = self.communicator_tx.try_lock().ok()?;
        let tx = guard.as_ref()?;
        Some((tx.max_capacity() - tx.capacity(), tx.max_capacity()))
    }
}

// ── Connection lifecycle ──────────────────────────────────────────────────────

/// The requests for a connection, and the request to close it.
type Queue = (
    mpsc::Receiver<DeviceRequest>,
    oneshot::Receiver<oneshot::Sender<()>>,
);

async fn disconnect_internal(state: &AppState) {
    if let Some(handle) = state.heartbeat.lock().await.take() {
        handle.abort();
    }

    // Abort all active address-poll tasks. Their subscriber bookkeeping
    // (`poll_subscriptions`) is untouched, so `resume_poll_subscriptions` can
    // respawn every entry once a connection exists again.
    let mut polls = state.poll_tasks.lock().await;
    for (_, (handle, _)) in polls.drain() {
        handle.abort();
    }
    drop(polls);

    // Control must not stay with a connection that ends.
    if let Some(close) = state.close.lock().await.take() {
        let (done, closed) = oneshot::channel();
        if close.send(done).is_ok() {
            let _ = timeout(RELEASE_TIME, closed).await;
        }
    }

    // Drop the main sender → background task's rx will return None → task exits
    *state.communicator_tx.lock().await = None;
    *state.connection.lock().await = None;
}

/// Resolves `host:port`; works for IPv4, IPv6 literals and host names.
async fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("Cannot resolve {host}: {e}"))?
        .next()
        .ok_or_else(|| format!("Cannot resolve {host}"))
}

/// Confirms a Device answers on a fresh UDP socket. UDP has no handshake, so
/// without this a wrong address would be reported as connected.
async fn probe_udp(socket: &UdpSocket) -> Result<(), String> {
    let packet = make_read_packet(CMD_READ_SYS_REG, 2);
    let mut buf = [0u8; 64];
    for _ in 0..3 {
        socket
            .send(&packet)
            .await
            .map_err(|e| format!("UDP send failed: {e}"))?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match timeout(remaining, socket.recv(&mut buf)).await {
                Ok(Ok(n)) if n >= 8 && buf[2..4] == 2u16.to_le_bytes() => return Ok(()),
                Ok(Ok(_)) => continue,
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
                Ok(Err(e)) => return Err(format!("UDP receive failed: {e}")),
                Err(_) => break,
            }
        }
    }
    Err("No response from the device over UDP".into())
}

/// Waits for the first reply on a fresh TCP connection. A device accepts a
/// second client, and then closes it with no reply.
async fn probe_tcp(link: &mut Link) -> Result<(), String> {
    let reply = async {
        link.send(&make_read_packet(CMD_READ_SYS_REG, 2)).await?;
        link.receive().await
    };
    match timeout(FIRST_REPLY_TIMEOUT, reply).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(_)) => Err(CLIENT_LIMIT.into()),
        Err(_) => Err("No reply from the device over TCP".into()),
    }
}

async fn open(params: &ReconnectParams) -> Result<Link, String> {
    let open = async {
        let remote = resolve(&params.ip, params.port).await?;
        match params.interface_type {
            InterfaceType::Tcp => {
                let stream = TcpStream::connect(remote)
                    .await
                    .map_err(|e| format!("TCP connect failed: {e}"))?;
                // Small stop-and-wait frames must not wait on Nagle/delayed-ACK.
                stream
                    .set_nodelay(true)
                    .map_err(|e| format!("TCP configuration failed: {e}"))?;
                let mut link = Link::tcp(stream);
                probe_tcp(&mut link).await?;
                Ok(link)
            }
            InterfaceType::Udp => {
                let local = if remote.is_ipv6() {
                    "[::]:0"
                } else {
                    "0.0.0.0:0"
                };
                let socket = UdpSocket::bind(local)
                    .await
                    .map_err(|e| format!("UDP bind failed: {e}"))?;
                socket
                    .connect(remote)
                    .await
                    .map_err(|e| format!("UDP connect failed: {e}"))?;
                probe_udp(&socket).await?;
                Ok(Link::Udp(socket))
            }
        }
    };
    timeout(CONNECT_TIMEOUT, open)
        .await
        .map_err(|_| "Connection timed out".to_string())?
}

/// Publishes a freshly opened connection: request queue, heartbeat, resumed
/// subscriptions and the connected status. Returns `None` without publishing
/// anything when `stop` was set meanwhile — a newer connect or a disconnect
/// owns the state now.
async fn activate(app: &AppHandle, params: &ReconnectParams, stop: &AtomicBool) -> Option<Queue> {
    let state = app.state();
    let (tx, rx) = mpsc::channel::<DeviceRequest>(QUEUE_CAPACITY);
    let (close, closing) = oneshot::channel();
    let connection = DeviceConnection {
        ip: params.ip.clone(),
        port: params.port,
        interface_type: params.interface_type.clone(),
        connected: true,
        reconnecting: false,
        control_state: 0,
        device_name: params.device_name.clone(),
    };
    {
        // `connect_device` and `disconnect_device` set the token before they
        // take this lock, so checking it here cannot miss one.
        let mut sender = state.communicator_tx.lock().await;
        if stop.load(Ordering::Acquire) {
            return None;
        }
        *sender = Some(tx.clone());
        state.control_taken.store(0, Ordering::Release);
        *state.close.lock().await = Some(close);
        *state.connection.lock().await = Some(connection.clone());
    }
    *state.heartbeat.lock().await = Some(spawn_heartbeat(app.clone(), tx.clone()));
    crate::poll::resume_poll_subscriptions(app, &tx).await;
    app.emit(Event::ConnectionStatus(connection));
    emit_log(
        app,
        LogLevel::Info,
        LogCategory::Connection,
        format!(
            "Connected via {} to {}:{}",
            match params.interface_type {
                InterfaceType::Tcp => "TCP",
                InterfaceType::Udp => "UDP",
            },
            params.ip,
            params.port
        ),
    );
    Some((rx, closing))
}

async fn communicate(
    transport: Link,
    (rx, closing): Queue,
    app: &AppHandle,
    params: &ReconnectParams,
) -> bool {
    let destination = format!("{}:{}", params.ip, params.port);
    run_communicator(transport, rx, closing, app.clone(), destination).await
}

fn status(params: &ReconnectParams, reconnecting: bool) -> DeviceConnection {
    DeviceConnection {
        ip: params.ip.clone(),
        port: params.port,
        interface_type: params.interface_type.clone(),
        connected: false,
        reconnecting,
        control_state: 0,
        device_name: params.device_name.clone(),
    }
}

/// Up to ±20 % of `delay`, so several hosts do not retry in lockstep.
fn jittered(delay: Duration) -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let factor = 0.8 + (nanos % 1000) as f64 / 2500.;
    delay.mul_f64(factor)
}

/// Runs a connection until it is stopped, reconnecting with exponential
/// backoff after unexpected loss. A stopped supervisor touches no shared state
/// and emits nothing: whoever stopped it owns the connection state now.
async fn supervise(
    app: AppHandle,
    params: ReconnectParams,
    stop: Arc<AtomicBool>,
    mut transport: Link,
    mut queue: Queue,
) {
    loop {
        let lost = communicate(transport, queue, &app, &params).await;
        if stop.load(Ordering::Acquire) {
            return;
        }
        disconnect_internal(app.state()).await;
        if !lost {
            app.emit(Event::ConnectionStatus(status(&params, false)));
            return;
        }
        app.emit(Event::ConnectionStatus(status(&params, true)));

        let mut delay = RECONNECT_MIN_DELAY;
        let mut limited = false;
        (transport, queue) = loop {
            tokio::time::sleep(jittered(delay)).await;
            if stop.load(Ordering::Acquire) {
                return;
            }
            emit_log(
                &app,
                LogLevel::Info,
                LogCategory::Connection,
                format!("Reconnecting to {}:{}…", params.ip, params.port),
            );
            match open(&params).await {
                Ok(transport) => match activate(&app, &params, &stop).await {
                    Some(queue) => break (transport, queue),
                    None => return,
                },
                Err(e) => {
                    if e == CLIENT_LIMIT && !limited && !stop.load(Ordering::Acquire) {
                        limited = true;
                        app.emit(Event::ClientLimit);
                    }
                    emit_log(
                        &app,
                        LogLevel::Warning,
                        LogCategory::Connection,
                        format!("Reconnect failed: {e}"),
                    );
                    delay = (delay * 2).min(RECONNECT_MAX_DELAY);
                }
            }
        };
    }
}

/// Spawn a heartbeat task that reads CONTROL_INTERFACE (sys reg addr 2) every
/// `HEARTBEAT_INTERVAL`. This keeps the communicator's consecutive-timeout counter
/// ticking even when no panel is actively polling, so a device disconnect is detected
/// promptly. Like every other request it waits for the shared rate limiter. The
/// task exits silently when the channel is closed.
fn spawn_heartbeat(app: AppHandle, tx: mpsc::Sender<DeviceRequest>) -> JoinHandle<()> {
    const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(HEARTBEAT_INTERVAL);
        // Never replay missed ticks: the default Burst behaviour would fire them
        // back-to-back and flood the request queue after any device stall.
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let state = app.state();
            state
                .rate_limiter
                .acquire(state.log_filter.request_rate_limit())
                .await;
            if tx.send(owner_request(ControlStep::None)).await.is_err() {
                break; // channel closed — exit silently
            }
        }
    })
}

/// Enqueue a request; awaits if the channel is at capacity (backpressure).
///
/// The sender is cloned and the mutex released *before* awaiting the send. Holding
/// the guard across the await would block every other command — including
/// `disconnect_device` — whenever the channel filled up.
async fn queue_request(state: &AppState, req: DeviceRequest) -> Result<(), String> {
    let tx = {
        let guard = state.communicator_tx.lock().await;
        guard.as_ref().cloned().ok_or("Not connected to device")?
    };

    state
        .rate_limiter
        .acquire(state.log_filter.request_rate_limit())
        .await;

    tx.send(req)
        .await
        .map_err(|_| "Communicator channel closed".to_string())
}

// ── Operations ────────────────────────────────────────────────────────────────

/// Scans all networks with one request for each, or each address of `network`.
pub async fn start_scan(
    app: AppHandle,
    port: u16,
    network: Option<crate::scanner::Network>,
    state: &AppState,
) -> Result<(), String> {
    {
        let mut scanning = state.is_scanning.lock().await;
        if *scanning {
            return Ok(());
        }
        *scanning = true;
    }

    let scanning_flag = Arc::clone(&state.is_scanning);
    tokio::spawn(async move {
        crate::scanner::scan_devices(&app, port, network.as_ref()).await;
        *scanning_flag.lock().await = false;
        app.emit(Event::ScanComplete);
    });

    Ok(())
}

/// Connects to `ip:port`. The port comes from the Device's discovery response
/// or the user's explicit address; the default [`Ports`]
/// apply only when neither is known. Returns once the connection is verified
/// and published; a background supervisor then keeps it alive.
pub async fn connect_device(
    ip: String,
    port: u16,
    interface_type: InterfaceType,
    device_name: Option<String>,
    app: AppHandle,
    state: &AppState,
) -> Result<(), String> {
    // Retire the previous connection's stop token and mint a fresh one for this
    // attempt. Replacing the Arc (rather than setting the old flag back to false)
    // means a supervisor still sleeping from the previous connection can never
    // wake up "allowed" and race this connection for `communicator_tx`.
    let stop = {
        let mut guard = state.connection_token.lock().await;
        guard.store(true, Ordering::Release);
        let fresh = Arc::new(AtomicBool::new(false));
        *guard = Arc::clone(&fresh);
        fresh
    };

    disconnect_internal(state).await;

    let params = ReconnectParams {
        ip,
        port,
        interface_type,
        device_name,
    };
    let transport = open(&params).await?;
    let queue = activate(&app, &params, &stop)
        .await
        .ok_or("Connection was cancelled")?;
    tokio::spawn(supervise(app, params, stop, transport, queue));
    Ok(())
}

pub async fn disconnect_device(state: &AppState) -> Result<(), String> {
    // Stop the current connection's supervisor before dropping the channel
    state
        .connection_token
        .lock()
        .await
        .store(true, Ordering::Release);
    disconnect_internal(state).await;
    Ok(())
}

pub async fn take_control(state: &AppState) -> Result<(), String> {
    let interface = {
        let conn = state.connection.lock().await;
        conn.as_ref().ok_or("Not connected")?.interface_type.clone()
    };

    let value = match interface {
        InterfaceType::Tcp => 1u32, // TCP_DATASTREAM
        InterfaceType::Udp => 2u32, // UDP_DATASTREAM
    };

    queue_request(
        state,
        DeviceRequest {
            packet: make_control_packet(value),
            command: CMD_TAKE_CONTROL,
            address: 0,
            name: Some("TAKE_CONTROL".into()),
            origin: Origin::Manual,
            in_flight: None,
            control: ControlStep::None,
        },
    )
    .await
}

/// Releases the Control of `owner`, if it still has it.
pub async fn release_control(owner: i32, state: &AppState) -> Result<(), String> {
    queue_request(state, owner_request(ControlStep::Release(owner))).await
}

async fn read(state: &AppState, command: u16, address: u16, name: String) -> Result<(), String> {
    queue_request(
        state,
        DeviceRequest {
            packet: make_read_packet(command, address),
            command,
            address,
            name: Some(name),
            origin: Origin::Manual,
            in_flight: None,
            control: ControlStep::None,
        },
    )
    .await
}

async fn write(state: &AppState, command: u16, address: u16, value: i32) -> Result<(), String> {
    queue_request(
        state,
        DeviceRequest {
            packet: make_write_packet(command, address, value),
            command,
            address,
            name: None,
            origin: Origin::Manual,
            in_flight: None,
            control: ControlStep::None,
        },
    )
    .await
}

pub async fn read_register(address: u16, name: String, state: &AppState) -> Result<(), String> {
    read(state, CMD_READ_REGISTER, address, name).await
}

pub async fn write_register(address: u16, value: i32, state: &AppState) -> Result<(), String> {
    write(state, CMD_WRITE_REGISTER, address, value).await
}

pub async fn read_parameter(address: u16, name: String, state: &AppState) -> Result<(), String> {
    read(state, CMD_READ_PARAMETER, address, name).await
}

pub async fn write_parameter(address: u16, value: i32, state: &AppState) -> Result<(), String> {
    write(state, CMD_WRITE_PARAMETER, address, value).await
}

pub async fn read_system_register(
    address: u16,
    name: String,
    state: &AppState,
) -> Result<(), String> {
    read(state, CMD_READ_SYS_REG, address, name).await
}

/// Send a system command (type=0, address=command code): library commands
/// 65000–65002 or a Profile's application commands 0–64999.
pub async fn send_sys_command(sys_cmd: u16, value: i32, state: &AppState) -> Result<(), String> {
    queue_request(
        state,
        DeviceRequest {
            packet: make_sys_cmd_packet(sys_cmd, value),
            command: CMD_SYS_COMMAND,
            address: sys_cmd,
            name: Some(format!("SYS_CMD_{}", sys_cmd)),
            origin: Origin::Manual,
            in_flight: None,
            control: ControlStep::None,
        },
    )
    .await
}

pub async fn update_log_settings(settings: LogSettings, state: &AppState) -> Result<(), String> {
    state.log_filter.update(&settings);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn heartbeat_sends_its_first_request_without_waiting_for_an_interval() {
        let (tx, mut rx) = mpsc::channel::<DeviceRequest>(10);
        let _handle = spawn_heartbeat(AppHandle::new(), tx);

        let first = tokio::time::timeout(Duration::from_millis(200), rx.recv())
            .await
            .expect("heartbeat did not send its first request promptly — is the first tick still being skipped?")
            .expect("heartbeat's channel closed before sending anything");

        assert_eq!(first.command, CMD_READ_SYS_REG);
        assert_eq!(first.address, 2);
        assert_eq!(first.name.as_deref(), Some("CONTROL_INTERFACE"));
    }

    #[tokio::test(start_paused = true)]
    async fn the_rate_limit_holds_for_concurrent_callers() {
        let limiter = Arc::new(RateLimiter::new());
        let start = tokio::time::Instant::now();
        let tasks: Vec<_> = (0..50)
            .map(|_| {
                let limiter = limiter.clone();
                tokio::spawn(async move { limiter.acquire(100).await })
            })
            .collect();
        for task in tasks {
            task.await.unwrap();
        }
        // Fifty requests at 100 a second take at least 0.49 s.
        assert!(start.elapsed() >= Duration::from_millis(490));
        // No limit: no wait.
        let start = tokio::time::Instant::now();
        limiter.acquire(0).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[test]
    fn reconnect_jitter_stays_within_twenty_percent() {
        let d = jittered(Duration::from_secs(10));
        assert!(d >= Duration::from_secs(8) && d <= Duration::from_secs(12));
    }

    #[tokio::test]
    async fn udp_connect_fails_when_no_device_answers() {
        // Bind a silent peer so the probe has a reachable but mute target.
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let params = ReconnectParams {
            ip: "127.0.0.1".into(),
            port: peer.local_addr().unwrap().port(),
            interface_type: InterfaceType::Udp,
            device_name: None,
        };
        assert!(open(&params).await.is_err());
    }
}
