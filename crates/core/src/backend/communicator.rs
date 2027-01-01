use crate::runtime::{AppHandle, Event};
use std::sync::{atomic::Ordering, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, oneshot};

use crate::types::*;

// ── Request type queued by commands ──────────────────────────────────────────

pub struct DeviceRequest {
    pub packet: Vec<u8>,
    pub command: u16,
    pub address: u16,
    pub name: Option<String>,
    pub origin: Origin,
    /// Set by a poll task so it never has two reads of one address waiting.
    pub in_flight: Option<InFlight>,
    pub control: ControlStep,
}

/// The step of a change of Control that a request belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlStep {
    None,
    /// Releases the Control of this owner, if it still has it.
    Release(i32),
    /// Reads the owner after the release of this owner.
    Released(i32),
}

/// Reads CONTROL_INTERFACE.
pub fn owner_request(control: ControlStep) -> DeviceRequest {
    DeviceRequest {
        packet: make_read_packet(CMD_READ_SYS_REG, 2),
        command: CMD_READ_SYS_REG,
        address: 2,
        name: Some("CONTROL_INTERFACE".into()),
        origin: Origin::Heartbeat,
        in_flight: None,
        control,
    }
}

/// Marks a poll's read as outstanding until the request is dropped: after it
/// is answered or times out, or when it is discarded with its connection.
pub struct InFlight(pub std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Who asked for a request; decides which log category records its outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// An operator read, write or command.
    Manual,
    /// A poll subscription (live tables, widgets and plots).
    Poll,
    /// The liveness heartbeat; never logged when it succeeds.
    Heartbeat,
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Number of consecutive timeouts before declaring the device lost.
const TIMEOUT_THRESHOLD: u32 = 3;
/// The longest time that the release of Control delays the end of a connection.
pub const RELEASE_TIME: Duration = Duration::from_millis(100);

// ── Packet builders (protocol v0.2.2: 8-byte packets, 16-bit fields) ─────────

/// 8-byte read packet: [type u16 LE][addr u16 LE][0 0 0 0]
pub fn make_read_packet(command: u16, address: u16) -> Vec<u8> {
    make_write_packet(command, address, 0)
}

/// 8-byte write packet: [type u16 LE][addr u16 LE][value i32 LE]
pub fn make_write_packet(command: u16, address: u16, value: i32) -> Vec<u8> {
    let mut p = vec![0u8; 8];
    p[0..2].copy_from_slice(&command.to_le_bytes());
    p[2..4].copy_from_slice(&address.to_le_bytes());
    p[4..8].copy_from_slice(&value.to_le_bytes());
    p
}

/// 8-byte control packet: [5 u16 LE][0 u16 LE][interface_value i32 LE].
/// Value 0 releases Control; each other value takes it.
pub fn make_control_packet(interface_value: u32) -> Vec<u8> {
    make_write_packet(CMD_TAKE_CONTROL, 0, interface_value as i32)
}

/// 8-byte system command packet: [0 u16 LE][sys_cmd u16 LE][value i32 LE]
/// The command code uses the address field (PROTOCOL.md, SYS_COMMAND).
pub fn make_sys_cmd_packet(sys_cmd: u16, value: i32) -> Vec<u8> {
    make_write_packet(CMD_SYS_COMMAND, sys_cmd, value)
}

// ── Time helpers ──────────────────────────────────────────────────────────────

/// Milliseconds since the Unix epoch, advanced by a monotonic clock.
///
/// Anchored to the wall clock once at first use, so values still read as
/// calendar time in exports, but a system clock step (NTP, manual change)
/// cannot reorder samples or break staleness and timeout checks.
pub fn now_ms() -> f64 {
    static ANCHOR: OnceLock<(Instant, f64)> = OnceLock::new();
    let (start, wall) = ANCHOR.get_or_init(|| {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        (Instant::now(), wall)
    });
    wall + start.elapsed().as_secs_f64() * 1000.
}

// ── Log helpers ───────────────────────────────────────────────────────────────

pub fn emit_log(app: &AppHandle, level: LogLevel, category: LogCategory, message: String) {
    // Errors always reach the user; everything else honours the category filter.
    if !matches!(level, LogLevel::Error) && !app.state().log_filter.category_enabled(&category) {
        return;
    }
    app.emit(Event::Log(LogEntry {
        level,
        category,
        message,
        timestamp: now_ms(),
        packet_data: None,
    }));
}

fn hex_dump(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

fn command_name(cmd: u16) -> &'static str {
    match cmd {
        CMD_SYS_COMMAND => "SYS_COMMAND",
        CMD_READ_REGISTER => "READ_REGISTER",
        CMD_WRITE_REGISTER => "WRITE_REGISTER",
        CMD_READ_PARAMETER => "READ_PARAMETER",
        CMD_WRITE_PARAMETER => "WRITE_PARAMETER",
        CMD_TAKE_CONTROL => "TAKE_CONTROL",
        CMD_READ_SYS_REG => "READ_SYS_REG",
        CMD_WRITE_SYS_REG => "WRITE_SYS_REG",
        _ => "USER_CMD",
    }
}

fn analyze_tx_packet(data: &[u8]) -> String {
    if data.len() < 8 {
        return "Invalid TX packet".to_string();
    }
    let cmd = u16::from_le_bytes([data[0], data[1]]);
    let addr = u16::from_le_bytes([data[2], data[3]]);
    let val = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    format!(
        "Type={} ({}) | Addr={} (0x{:04X}) | Value={}",
        cmd,
        command_name(cmd),
        addr,
        addr,
        val
    )
}

pub fn status_name(status: i16) -> &'static str {
    match status {
        0 => "SYS_CMD_OK",
        1 => "READ_REG_OK",
        2 => "WRITE_REG_OK",
        3 => "READ_PARAM_OK",
        4 => "WRITE_PARAM_OK",
        5 => "CONTROL_OK",
        -1 => "SYS_COMMAND_ERROR",
        -2 => "INPUT_TYPE_ERROR",
        -3 => "PACKET_SIZE_ERROR",
        -4 => "ADDRESS_OUT_OF_RANGE",
        -5 => "PERMISSION_ERROR",
        -6 => "CONTROL_INTERFACE_ERROR",
        -7 => "SYNTAX_ERROR",
        -8 => "PARAMETERS_ERROR",
        -9 => "CRC_ERROR",
        -10 => "VALUE_ERROR",
        _ => "UNKNOWN",
    }
}

/// Why the device refused a write or a command, for the user.
pub fn refusal(status: i16) -> String {
    match status {
        -4 => "the device does not have this address".into(),
        -5 => "the device does not permit a write to this address".into(),
        -6 => "this session does not have Control".into(),
        -10 => "the device does not permit this value".into(),
        _ => format!("status {status}, {}", status_name(status)),
    }
}

/// Whether a response status reports success.
///
/// Every success in this protocol is a non-negative code — `WRITE_REG_OK` is 2
/// and `WRITE_PARAM_OK` is 4, not 0 — and every failure is negative: `ERROR` is
/// -1 and `PERMISSION_ERROR` is -5.
///
/// This exists because the write arms used to discard the status altogether
/// and report every write as accepted. A write the device refused was shown as
/// a completed one, which is the exact failure the write path is built to
/// prevent: nothing on screen distinguished a value that reached the register
/// from one that was rejected.
pub fn status_ok(status: i16) -> bool {
    status >= 0
}

fn analyze_rx_packet(data: &[u8]) -> String {
    if data.len() < 8 {
        return "Invalid RX packet".to_string();
    }
    let status = i16::from_le_bytes([data[0], data[1]]);
    let addr = u16::from_le_bytes([data[2], data[3]]);
    let val = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    format!(
        "Status={} ({}) | Addr={} (0x{:04X}) | Value={}",
        status,
        status_name(status),
        addr,
        addr,
        val
    )
}

pub fn emit_packet_log(
    app: &AppHandle,
    direction: &str,
    data: &[u8],
    interface: &str,
    destination: &str,
    response_time: Option<u64>,
) {
    // Hot path: two calls per device request. Bail out before building the hex
    // dump and analysis strings when packet logging is off.
    if !app.state().log_filter.packet_enabled() {
        return;
    }
    let analysis = if direction == "TX" {
        analyze_tx_packet(data)
    } else {
        analyze_rx_packet(data)
    };
    app.emit(Event::Log(LogEntry {
        level: LogLevel::Packet,
        category: LogCategory::Packet,
        message: format!("{} {} | {} bytes", direction, interface, data.len()),
        timestamp: now_ms(),
        packet_data: Some(PacketInfo {
            direction: direction.to_string(),
            size: data.len(),
            hex_data: hex_dump(data),
            analysis,
            response_time,
            interface: interface.to_string(),
            destination: destination.to_string(),
        }),
    }));
}

// ── Response correlation ──────────────────────────────────────────────────────

/// True when `data` is a plausible response to `req`.
///
/// A successful response echoes the request's operation code as its status
/// (PROTOCOL.md, Status Codes); failures are negative. Checking it rejects a
/// late reply to an earlier request of another kind — for example a register
/// read answering a Command, which would otherwise mark the Command
/// acknowledged.
///
/// Register and parameter traffic also echoes the address. A mismatch means a
/// response left in the stream by an earlier request that timed out; accepting
/// it would silently attribute one register's value to another and shift every
/// subsequent read by one. `CMD_TAKE_CONTROL` and `CMD_SYS_COMMAND` carry no
/// meaningful address echo, so only their status is checked.
fn response_matches(req: &DeviceRequest, data: &[u8]) -> bool {
    if data.len() < 8 {
        return false;
    }
    let status = i16::from_le_bytes([data[0], data[1]]);
    let known = req.command <= CMD_WRITE_SYS_REG;
    // Earlier emulators and firmware echoed the operation code for system
    // register reads too (6); the address check below still correlates them.
    let legacy = req.command == CMD_READ_SYS_REG && status == CMD_READ_SYS_REG as i16;
    if known && status >= 0 && status != success_status(req.command) && !legacy {
        return false;
    }
    match req.command {
        CMD_READ_REGISTER | CMD_WRITE_REGISTER | CMD_READ_PARAMETER | CMD_WRITE_PARAMETER
        | CMD_READ_SYS_REG | CMD_WRITE_SYS_REG => {
            u16::from_le_bytes([data[2], data[3]]) == req.address
        }
        _ => true,
    }
}

/// The status a device answers a successful request with. It echoes the
/// operation code, except that the datastream library answers system register
/// reads with `READ_REGISTER_OK` (1).
fn success_status(command: u16) -> i16 {
    match command {
        CMD_READ_SYS_REG => CMD_READ_REGISTER as i16,
        _ => command as i16,
    }
}

fn log_discarded_response(app: &AppHandle, req: &DeviceRequest, data: &[u8]) {
    let (status, got) = if data.len() >= 8 {
        (
            i16::from_le_bytes([data[0], data[1]]).to_string(),
            u16::from_le_bytes([data[2], data[3]]).to_string(),
        )
    } else {
        ("<short>".to_string(), "<short>".to_string())
    };
    emit_log(
        app,
        LogLevel::Warning,
        LogCategory::Connection,
        format!(
            "Discarded out-of-order response (status={}, addr={}; expected {} at {}) — resynchronising",
            status,
            got,
            command_name(req.command),
            req.address
        ),
    );
}

/// Outcome of waiting for the response to a single request.
enum ResponseOutcome {
    Received([u8; 8]),
    Timeout,
    Fatal(String),
}

// ── Response processor ────────────────────────────────────────────────────────

fn write_ack(req: &DeviceRequest, status: i16, timestamp: f64) -> Event {
    Event::WriteAck(WriteAck {
        command: req.command,
        address: req.address,
        status,
        valid: status_ok(status),
        timestamp,
    })
}

/// A read's answer. A refused read (negative status) is not a value: it is
/// reported invalid so nothing shows, plots or records the reply's filler.
fn reading(
    req: &DeviceRequest,
    status: i16,
    value: i32,
    timestamp: f64,
    prefix: &str,
) -> RegisterData {
    // A refusal may not echo the address; the request's own is authoritative.
    let address = req.address;
    RegisterData {
        address,
        name: req
            .name
            .clone()
            .unwrap_or_else(|| format!("{prefix}_{address}")),
        value,
        valid: status_ok(status),
        timestamp,
    }
}

fn process_response(data: &[u8; 8], req: &DeviceRequest, app: &AppHandle) {
    // 8-byte response: status(i16 LE) + address(u16 LE) + value(i32 LE)
    let status = i16::from_le_bytes([data[0], data[1]]);
    let address = u16::from_le_bytes([data[2], data[3]]);
    let value = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let ts = now_ms();
    let refused = |category: LogCategory, what: String| {
        emit_log(
            app,
            LogLevel::Error,
            category,
            format!(
                "{what} refused by the device: status={} ({})",
                status,
                status_name(status)
            ),
        )
    };

    log_success(app, req, status, address, value);
    // A refused poll would repeat many times a second, and errors bypass the
    // log filter, so only an operator's own read is logged; the reading's
    // status shows the rest.
    if !status_ok(status)
        && req.origin == Origin::Manual
        && matches!(
            req.command,
            CMD_READ_REGISTER | CMD_READ_PARAMETER | CMD_READ_SYS_REG
        )
    {
        let (category, space) = match req.command {
            CMD_READ_PARAMETER => (LogCategory::Parameter, "parameter"),
            CMD_READ_SYS_REG => (LogCategory::Register, "system register"),
            _ => (LogCategory::Register, "register"),
        };
        emit_log(
            app,
            LogLevel::Warning,
            category,
            format!(
                "Read of {space} {} refused by the device: status={} ({})",
                req.address,
                status,
                status_name(status)
            ),
        );
    }
    match req.command {
        CMD_READ_REGISTER => app.emit(Event::Register(reading(req, status, value, ts, "addr"))),
        CMD_READ_PARAMETER => app.emit(Event::Parameter(reading(req, status, value, ts, "param"))),
        CMD_READ_SYS_REG => {
            app.emit(Event::SysRegister(reading(
                req, status, value, ts, "sysreg",
            )));
            if req.address == 2 && status_ok(status) {
                let taken = &app.state().control_taken;
                if taken.load(Ordering::Acquire) != value {
                    taken.store(0, Ordering::Release);
                }
            }
            match req.control {
                ControlStep::Release(owner) if !status_ok(status) || value != owner => {
                    app.emit(Event::Control(ControlEvent::OwnerChanged(value)))
                }
                ControlStep::Released(owner) => {
                    app.emit(Event::Control(ControlEvent::Released { owner, now: value }))
                }
                _ => {}
            }
        }
        CMD_WRITE_REGISTER | CMD_WRITE_PARAMETER | CMD_WRITE_SYS_REG => {
            if !status_ok(status) {
                let (category, space) = match req.command {
                    CMD_WRITE_REGISTER => (LogCategory::Register, "register"),
                    CMD_WRITE_PARAMETER => (LogCategory::Parameter, "parameter"),
                    _ => (LogCategory::Register, "system register"),
                };
                refused(
                    category,
                    format!("Write to {space} {} (0x{:04X})", address, address),
                );
            }
            app.emit(write_ack(req, status, ts));
        }
        CMD_TAKE_CONTROL => {
            // The library leaves the reply's value unset. `control_step` reads
            // the owner next, and only that reading shows who has Control.
            let release = matches!(req.control, ControlStep::Release(_));
            let taken = &app.state().control_taken;
            if release {
                if status_ok(status) {
                    taken.store(0, Ordering::Release);
                } else {
                    app.emit(Event::Control(ControlEvent::NoRelease(status)));
                }
            } else if status_ok(status) {
                let own = i32::from_le_bytes([
                    req.packet[4],
                    req.packet[5],
                    req.packet[6],
                    req.packet[7],
                ]);
                taken.store(own, Ordering::Release);
                app.emit(Event::Control(ControlEvent::Taken));
                emit_log(
                    app,
                    LogLevel::Info,
                    LogCategory::Connection,
                    "Take Control acknowledged".into(),
                );
            } else {
                app.emit(Event::Control(ControlEvent::Refused(status)));
            }
        }
        _ => {
            // Library sys commands (READ_FLASH etc.) and every Profile Command
            // are sent as type 0 with their code in the address field; other
            // types are application-defined. Like the write arms, a refusal is
            // logged and the typed event (not the log) is what a caller waiting
            // on the outcome reads, so a refused Command cannot be read as sent.
            if !status_ok(status) {
                refused(LogCategory::Connection, format!("Command {}", req.address));
            }
            app.emit(Event::CommandResponse(CommandResponse {
                command: req.address,
                value,
                status,
                valid: status_ok(status),
                timestamp: ts,
            }));
        }
    }
}

/// Records a successful read or write in the Register, Parameter or Polling
/// category. Refusals are logged as errors where they are handled, and
/// commands and Take Control have their own Connection entries.
fn log_success(app: &AppHandle, req: &DeviceRequest, status: i16, address: u16, value: i32) {
    if !status_ok(status) {
        return;
    }
    let (space, write) = match req.command {
        CMD_READ_REGISTER => ("register", false),
        CMD_WRITE_REGISTER => ("register", true),
        CMD_READ_PARAMETER => ("parameter", false),
        CMD_WRITE_PARAMETER => ("parameter", true),
        CMD_READ_SYS_REG => ("system register", false),
        CMD_WRITE_SYS_REG => ("system register", true),
        _ => return,
    };
    let category = match (req.origin, req.command) {
        (Origin::Heartbeat, _) => return,
        (Origin::Poll, _) => LogCategory::AutoRefresh,
        (Origin::Manual, CMD_READ_PARAMETER | CMD_WRITE_PARAMETER) => LogCategory::Parameter,
        (Origin::Manual, _) => LogCategory::Register,
    };
    // Checked before formatting: polling can complete hundreds of reads a second.
    if !app.state().log_filter.category_enabled(&category) {
        return;
    }
    let target = match &req.name {
        Some(name) => format!("{name} ({space} {address})"),
        None => format!("{space} {address}"),
    };
    let message = match (write, req.origin) {
        (true, _) => format!("Wrote {value} to {target}"),
        (false, Origin::Poll) => format!("Polled {target} = {value}"),
        (false, _) => format!("Read {target} = {value}"),
    };
    emit_log(app, LogLevel::Info, category, message);
}

/// Bookkeeping shared by both transports after each request completes.
/// Returns false when the connection should be abandoned.
fn settle(
    app: &AppHandle,
    req: &DeviceRequest,
    outcome: ResponseOutcome,
    consecutive_timeouts: &mut u32,
    send_time: Instant,
    interface: &str,
    destination: &str,
) -> bool {
    match outcome {
        ResponseOutcome::Received(buf) => {
            *consecutive_timeouts = 0;
            let metrics = &app.state().metrics;
            metrics
                .round_trip_us
                .store(send_time.elapsed().as_micros() as u64, Ordering::Relaxed);
            metrics.answered.fetch_add(1, Ordering::Relaxed);
            let response_time = send_time.elapsed().as_millis() as u64;
            emit_packet_log(app, "RX", &buf, interface, destination, Some(response_time));
            process_response(&buf, req, app);
            true
        }
        ResponseOutcome::Fatal(e) => {
            emit_log(app, LogLevel::Error, LogCategory::Connection, e);
            false
        }
        ResponseOutcome::Timeout => {
            *consecutive_timeouts += 1;
            app.state().metrics.timeouts.fetch_add(1, Ordering::Relaxed);
            emit_log(
                app,
                LogLevel::Error,
                LogCategory::Register,
                format!(
                    "Request timeout (addr={}, cmd={}) [{}/{}]",
                    req.address, req.command, consecutive_timeouts, TIMEOUT_THRESHOLD
                ),
            );
            if *consecutive_timeouts >= TIMEOUT_THRESHOLD {
                emit_log(
                    app,
                    LogLevel::Error,
                    LogCategory::Connection,
                    "Device unresponsive — connection lost".to_string(),
                );
                return false;
            }
            true
        }
    }
}

// ── Background task ───────────────────────────────────────────────────────────

/// An open connection to the device.
pub enum Link {
    /// The stream, and the part of a reply that came so far. A request that
    /// times out does not remove it: the rest completes it later.
    Tcp(TcpStream, [u8; 8], usize),
    /// A socket `connect`ed to the device, so the kernel only delivers
    /// datagrams from its address and port.
    Udp(UdpSocket),
}
/// What came from the device.
pub enum Received {
    Reply([u8; 8]),
    /// One malformed datagram is not a lost device.
    Short(usize),
}
impl Link {
    pub fn tcp(stream: TcpStream) -> Self {
        Self::Tcp(stream, [0; 8], 0)
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Tcp(..) => "TCP",
            Self::Udp(_) => "UDP",
        }
    }
    pub async fn send(&mut self, packet: &[u8]) -> Result<(), String> {
        match self {
            Self::Tcp(stream, ..) => stream
                .write_all(packet)
                .await
                .map_err(|e| format!("TCP write error: {e}")),
            Self::Udp(socket) => socket
                .send(packet)
                .await
                .map(|_| ())
                .map_err(|e| format!("UDP send error: {e}")),
        }
    }
    /// Waits for the next reply. The caller can stop to wait at any time: no
    /// byte is lost (`read` is cancel-safe and `read_exact` is not).
    pub async fn receive(&mut self) -> Result<Received, String> {
        match self {
            Self::Tcp(stream, frame, filled) => loop {
                match stream.read(&mut frame[*filled..]).await {
                    Ok(0) => return Err("TCP connection closed by the device".into()),
                    Ok(n) => *filled += n,
                    Err(e) => return Err(format!("TCP read error: {e}")),
                }
                if *filled == frame.len() {
                    *filled = 0;
                    return Ok(Received::Reply(*frame));
                }
            },
            Self::Udp(socket) => {
                let mut buf = [0u8; 64];
                loop {
                    match socket.recv(&mut buf).await {
                        Ok(n) if n < 8 => return Ok(Received::Short(n)),
                        Ok(_) => {
                            let mut frame = [0u8; 8];
                            frame.copy_from_slice(&buf[..8]);
                            return Ok(Received::Reply(frame));
                        }
                        // Windows reports an ICMP port-unreachable for an
                        // earlier datagram as a reset on the next receive; the
                        // timeout already covers an absent device.
                        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
                        Err(e) => return Err(format!("UDP error: {e}")),
                    }
                }
            }
        }
    }
    /// The reply that correlates with `req`. Older replies do not count: this
    /// synchronizes the stream again after a timeout, and does not shift every
    /// later read by one.
    async fn reply(&mut self, req: &DeviceRequest, app: &AppHandle) -> ResponseOutcome {
        let deadline = tokio::time::Instant::now() + REQUEST_TIMEOUT;
        loop {
            match tokio::time::timeout_at(deadline, self.receive()).await {
                Ok(Ok(Received::Reply(frame))) if response_matches(req, &frame) => {
                    return ResponseOutcome::Received(frame)
                }
                Ok(Ok(Received::Reply(frame))) => log_discarded_response(app, req, &frame),
                Ok(Ok(Received::Short(n))) => emit_log(
                    app,
                    LogLevel::Warning,
                    LogCategory::Connection,
                    format!("Ignored short UDP response: {n} bytes"),
                ),
                Ok(Err(e)) => return ResponseOutcome::Fatal(e),
                Err(_) => return ResponseOutcome::Timeout,
            }
        }
    }
    /// Releases the Control that this connection took, before it closes. The
    /// requests in the queue are not sent any more.
    async fn release(&mut self, owner: i32) {
        let start = tokio::time::Instant::now();
        // Another interface can have Control since the last reading.
        if self
            .send(&make_read_packet(CMD_READ_SYS_REG, 2))
            .await
            .is_err()
        {
            return;
        }
        let read = async {
            loop {
                if let Received::Reply(r) = self.receive().await? {
                    let status = i16::from_le_bytes([r[0], r[1]]);
                    if [1, 6].contains(&status) && r[2..4] == [2, 0] {
                        return Ok::<_, String>(i32::from_le_bytes([r[4], r[5], r[6], r[7]]));
                    }
                }
            }
        };
        match tokio::time::timeout_at(start + RELEASE_TIME / 2, read).await {
            Ok(Ok(now)) if now == owner => {}
            Ok(_) => return,
            // A late reply. The device ends Control with a TCP connection, but
            // on UDP only a release ends it.
            Err(_) if matches!(self, Self::Tcp(..)) => return,
            Err(_) => {}
        }
        if self.send(&make_control_packet(0)).await.is_err() {
            return;
        }
        let released = async {
            while let Ok(received) = self.receive().await {
                if matches!(received, Received::Reply([5, 0, ..])) {
                    break;
                }
            }
        };
        let _ = tokio::time::timeout_at(start + RELEASE_TIME, released).await;
    }
}

/// Runs the requests of one connection.
/// Returns `true` if the exit was caused by a device error or timeout (caller should reconnect),
/// or `false` if the connection ended intentionally (user disconnect).
/// `close` asks for this end; its sender hears when the connection is closed.
pub async fn run_communicator(
    mut link: Link,
    mut rx: mpsc::Receiver<DeviceRequest>,
    mut close: oneshot::Receiver<oneshot::Sender<()>>,
    app: AppHandle,
    destination: String,
) -> bool {
    let closing = tokio::select! {
        biased;
        Ok(done) = &mut close => done,
        lost = exchange(&mut link, &mut rx, &app, &destination) => return lost,
    };
    let owner = app.state().control_taken.load(Ordering::Acquire);
    if owner != 0 {
        link.release(owner).await;
    }
    drop(link);
    let _ = closing.send(());
    false
}

async fn exchange(
    link: &mut Link,
    rx: &mut mpsc::Receiver<DeviceRequest>,
    app: &AppHandle,
    destination: &str,
) -> bool {
    let mut consecutive_timeouts: u32 = 0;
    // The next step of a change of Control comes before the queue.
    let mut next: Option<DeviceRequest> = None;
    loop {
        let req = match next.take() {
            Some(req) => req,
            None => match rx.recv().await {
                Some(req) => req,
                None => return false, // channel closed — intentional disconnect
            },
        };
        let send_time = Instant::now();
        if let Err(e) = link.send(&req.packet).await {
            emit_log(app, LogLevel::Error, LogCategory::Connection, e);
            return true;
        }
        emit_packet_log(app, "TX", &req.packet, link.name(), destination, None);
        let outcome = link.reply(&req, app).await;
        if let ResponseOutcome::Received(reply) = &outcome {
            next = control_step(&req, reply);
        }
        if !settle(
            app,
            &req,
            outcome,
            &mut consecutive_timeouts,
            send_time,
            link.name(),
            destination,
        ) {
            return true;
        }
    }
}

/// The request that must follow a reply at once: a release needs the present
/// owner first, and each change of Control needs a new reading of the owner.
fn control_step(req: &DeviceRequest, reply: &[u8; 8]) -> Option<DeviceRequest> {
    let accepted = status_ok(i16::from_le_bytes([reply[0], reply[1]]));
    let value = i32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]);
    match (req.command, req.control) {
        (CMD_READ_SYS_REG, ControlStep::Release(owner)) if accepted && value == owner => {
            Some(DeviceRequest {
                packet: make_control_packet(0),
                command: CMD_TAKE_CONTROL,
                address: 0,
                name: Some("RELEASE_CONTROL".into()),
                origin: Origin::Manual,
                in_flight: None,
                control: req.control,
            })
        }
        (CMD_TAKE_CONTROL, step) => Some(owner_request(match step {
            ControlStep::Release(owner) if accepted => ControlStep::Released(owner),
            _ => ControlStep::None,
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(command: u16, address: u16) -> DeviceRequest {
        DeviceRequest {
            packet: make_read_packet(command, address),
            command,
            address,
            name: None,
            origin: Origin::Manual,
            in_flight: None,
            control: ControlStep::None,
        }
    }

    /// 8-byte response frame: status(i16 LE) + address(u16 LE) + value(i32 LE)
    fn response(status: i16, address: u16, value: i32) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..2].copy_from_slice(&status.to_le_bytes());
        b[2..4].copy_from_slice(&address.to_le_bytes());
        b[4..8].copy_from_slice(&value.to_le_bytes());
        b
    }

    #[test]
    fn a_refused_read_is_not_a_valid_reading() {
        for command in [CMD_READ_REGISTER, CMD_READ_PARAMETER, CMD_READ_SYS_REG] {
            let app = AppHandle::new();
            process_response(&response(-4, 7, 0), &req(command, 7), &app);
            let readings: Vec<_> = app
                .drain()
                .into_iter()
                .filter_map(|e| match e {
                    Event::Register(r) | Event::Parameter(r) | Event::SysRegister(r) => Some(r),
                    _ => None,
                })
                .collect();
            assert_eq!(readings.len(), 1, "cmd {command}");
            assert!(!readings[0].valid, "cmd {command}");
            assert_eq!(readings[0].address, 7);

            process_response(
                &response(success_status(command), 7, 42),
                &req(command, 7),
                &app,
            );
            assert!(app.drain().into_iter().any(|e| matches!(
                e,
                Event::Register(r) | Event::Parameter(r) | Event::SysRegister(r)
                    if r.valid && r.value == 42
            )));
        }
    }

    #[test]
    fn accepts_a_response_for_the_requested_address() {
        let r = req(CMD_READ_REGISTER, 0x1234);
        assert!(response_matches(&r, &response(1, 0x1234, 42)));
    }

    #[test]
    fn system_register_reads_accept_the_older_echoed_status() {
        // The datastream library answers with READ_REGISTER_OK (1); older
        // emulators answered with the operation code (6). Rejecting those
        // made every system register read wait out the request timeout.
        let r = req(CMD_READ_SYS_REG, 3);
        assert!(response_matches(&r, &response(1, 3, 42)));
        assert!(response_matches(&r, &response(6, 3, 42)));
        assert!(!response_matches(&r, &response(6, 2, 42)));
        assert!(!response_matches(
            &req(CMD_READ_REGISTER, 3),
            &response(6, 3, 42)
        ));
    }

    #[test]
    fn rejects_a_response_for_a_different_address() {
        // The regression this guards: after a timeout the device's late reply used
        // to be consumed as the answer to the *next* request, so every subsequent
        // register silently displayed the previous register's value.
        let r = req(CMD_READ_REGISTER, 0x1234);
        assert!(!response_matches(&r, &response(1, 0x1235, 42)));
    }

    #[test]
    fn address_is_checked_for_every_register_and_parameter_command() {
        for command in [
            CMD_READ_REGISTER,
            CMD_WRITE_REGISTER,
            CMD_READ_PARAMETER,
            CMD_WRITE_PARAMETER,
            CMD_READ_SYS_REG,
            CMD_WRITE_SYS_REG,
        ] {
            let r = req(command, 10);
            let status = success_status(command);
            assert!(
                response_matches(&r, &response(status, 10, 0)),
                "cmd {command} same addr"
            );
            assert!(
                !response_matches(&r, &response(status, 11, 0)),
                "cmd {command} other addr"
            );
        }
    }

    #[test]
    fn commands_without_a_meaningful_echo_are_accepted() {
        // TAKE_CONTROL, SYS_COMMAND and user-defined commands do not echo the
        // request address, so correlating on it would reject valid responses.
        for command in [CMD_TAKE_CONTROL, CMD_SYS_COMMAND, 200] {
            let r = req(command, 0);
            let status = if command == 200 { 0 } else { command as i16 };
            assert!(
                response_matches(&r, &response(status, 999, 1)),
                "cmd {command}"
            );
        }
    }

    #[test]
    fn a_response_for_another_operation_is_rejected() {
        // A late register-read reply (status 1) must not acknowledge a Command.
        assert!(!response_matches(
            &req(CMD_SYS_COMMAND, 14),
            &response(1, 14, 0)
        ));
        assert!(!response_matches(
            &req(CMD_WRITE_REGISTER, 3),
            &response(1, 3, 0)
        ));
        // Errors carry no operation code and still answer the request.
        assert!(response_matches(
            &req(CMD_SYS_COMMAND, 14),
            &response(-1, 14, 0)
        ));
        assert!(response_matches(
            &req(CMD_WRITE_REGISTER, 3),
            &response(-5, 3, 0)
        ));
    }

    #[test]
    fn a_refused_write_is_not_reported_as_a_successful_one() {
        // The write arms used to discard the status and emit `valid: true`
        // whatever the board answered, so a register the device refused to write
        // — PERMISSION_ERROR, or an ERROR from a value it would not take — was
        // reported to the interface as written. Nothing on screen distinguished
        // it from a value that had actually landed.
        assert!(!status_ok(-5), "PERMISSION_ERROR");
        assert!(!status_ok(-1), "ERROR");
    }

    #[test]
    fn the_success_codes_this_protocol_uses_are_not_zero() {
        // Writes answer 2 and 4, not 0. Treating "success" as `status == 0`
        // would report every accepted write as refused.
        assert!(status_ok(2), "WRITE_REG_OK");
        assert!(status_ok(4), "WRITE_PARAM_OK");
        assert!(status_ok(0), "SYS_CMD_OK");
        assert_eq!(status_name(2), "WRITE_REG_OK");
        assert_eq!(status_name(-5), "PERMISSION_ERROR");
    }

    #[test]
    fn rejects_a_truncated_frame() {
        let r = req(CMD_READ_REGISTER, 5);
        assert!(!response_matches(&r, &[0u8; 4]));
    }

    #[test]
    fn read_packet_is_eight_bytes_little_endian_with_zero_value() {
        let p = make_read_packet(CMD_READ_REGISTER, 0x0201);
        assert_eq!(p.len(), 8);
        assert_eq!(&p[0..2], &1u16.to_le_bytes());
        assert_eq!(&p[2..4], &0x0201u16.to_le_bytes());
        assert_eq!(&p[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn write_packet_carries_a_signed_value() {
        let p = make_write_packet(CMD_WRITE_REGISTER, 0x00FF, -12345);
        assert_eq!(&p[0..2], &2u16.to_le_bytes());
        assert_eq!(&p[2..4], &0x00FFu16.to_le_bytes());
        assert_eq!(i32::from_le_bytes([p[4], p[5], p[6], p[7]]), -12345);
    }

    #[test]
    fn sys_command_packet_puts_the_command_in_the_address_field() {
        // type = 0, address = the 65000-range system command.
        let p = make_sys_cmd_packet(SYS_CMD_WRITE_FLASH, 1);
        assert_eq!(u16::from_le_bytes([p[0], p[1]]), CMD_SYS_COMMAND);
        assert_eq!(u16::from_le_bytes([p[2], p[3]]), SYS_CMD_WRITE_FLASH);
    }

    fn logs_after(origin: Origin, command: u16, settings: LogSettings) -> Vec<LogEntry> {
        let app = AppHandle::new();
        app.state().log_filter.update(&settings);
        let mut request = req(command, 5);
        request.name = Some("SPEED".into());
        request.origin = origin;
        process_response(&response(command as i16, 5, 42), &request, &app);
        app.drain()
            .into_iter()
            .filter_map(|e| match e {
                Event::Log(entry) => Some(entry),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn successful_reads_and_writes_are_logged_by_their_origin() {
        let all = LogSettings {
            enable_register_logs: true,
            enable_parameter_logs: true,
            enable_auto_refresh_logs: true,
            ..Default::default()
        };
        let read = logs_after(Origin::Manual, CMD_READ_REGISTER, all.clone());
        assert_eq!(read.len(), 1);
        assert!(matches!(read[0].category, LogCategory::Register));
        assert_eq!(read[0].message, "Read SPEED (register 5) = 42");

        let write = logs_after(Origin::Manual, CMD_WRITE_PARAMETER, all.clone());
        assert!(matches!(write[0].category, LogCategory::Parameter));
        assert_eq!(write[0].message, "Wrote 42 to SPEED (parameter 5)");

        let polled = logs_after(Origin::Poll, CMD_READ_REGISTER, all.clone());
        assert!(matches!(polled[0].category, LogCategory::AutoRefresh));
        assert_eq!(polled[0].message, "Polled SPEED (register 5) = 42");

        assert!(logs_after(Origin::Heartbeat, CMD_READ_SYS_REG, all).is_empty());
        assert!(logs_after(Origin::Manual, CMD_READ_REGISTER, LogSettings::default()).is_empty());
    }
}
