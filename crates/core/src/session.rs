use crate::{
    commands,
    model::*,
    poll,
    runtime::{AppHandle, Event},
    scanner::{networks, Network},
    types::*,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum Action {
    /// Finds the devices that listen on this UDP port.
    Scan(u16),
    /// The same, with a request to each address of this network.
    ScanNetwork(Network, u16),
    /// Address, port, UDP.
    Connect(String, u16, bool),
    /// Address, port, UDP, attempts, delay between attempts (ms).
    AutoConnect(String, u16, bool, u32, u64),
    /// Handled out of band: it cancels whatever the actor is doing.
    Disconnect,
    Control,
    /// Releases the Control of this owner (a value of CONTROL_INTERFACE).
    Release(i32),
    Read(Space, u16, String),
    Write(Space, u16, i32),
    Command(u16, i32),
    Subscriptions(BTreeSet<(Space, u16, String, u64)>),
    LogSettings(LogSettings),
}
impl Action {
    /// Device traffic queued before a Disconnect belongs to the old connection.
    fn targets_connection(&self) -> bool {
        matches!(
            self,
            Self::Control | Self::Release(_) | Self::Read(..) | Self::Write(..) | Self::Command(..)
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeStatus {
    Sending,
    Confirmed,
    Refused,
    Unknown,
}
#[derive(Debug, Clone)]
pub struct WriteOutcome {
    pub sent_at: f64,
    pub status: OutcomeStatus,
    /// When the device accepted the write; readings from then on show what
    /// it holds after the write.
    pub acked_at: Option<f64>,
    /// The status of the device, if it refused the write or command.
    pub refusal: Option<i16>,
}
impl WriteOutcome {
    pub fn label(&self) -> String {
        let text = match self.status {
            OutcomeStatus::Sending => "Sending…",
            OutcomeStatus::Confirmed => "Confirmed",
            OutcomeStatus::Refused => return self.refused(),
            OutcomeStatus::Unknown => "No acknowledgement; outcome unknown",
        };
        text.into()
    }
    /// "Refused", with the reason if the device gave one.
    fn refused(&self) -> String {
        let reason = self.refusal.map(crate::communicator::refusal);
        reason.map_or("Refused".into(), |r| format!("Refused: {r}"))
    }
}
/// A transient message shown over the workspace and kept in the Activity log.
#[derive(Debug, Clone)]
pub struct Toast {
    pub role: Role,
    pub text: String,
    pub created: f64,
    /// Identical messages in a row collapse into one with a count.
    pub count: usize,
    /// Restores what the message reports as removed.
    pub undo: Option<Undo>,
}
impl Toast {
    /// How long the toast stays, in ms; errors stay until dismissed.
    pub fn lifetime(&self) -> Option<f64> {
        match self.role {
            Role::Error => None,
            Role::Warn => Some(8000.),
            _ if self.undo.is_some() => Some(8000.),
            _ => Some(4000.),
        }
    }
}
/// A removal that a toast can reverse.
#[derive(Debug, Clone)]
pub enum Undo {
    /// A dashboard widget, restored into its container at its old position.
    Widget {
        profile: String,
        dashboard: String,
        /// The containing widget; `None` for the dashboard's top level.
        parent: Option<String>,
        index: usize,
        widget: Box<Widget>,
    },
    /// A trace removed from the Plot `pane`, restored at `position` in that
    /// Plot and, if no Plot kept it, at `index` in the Profile's trace list.
    Trace {
        index: usize,
        series: PlotSeries,
        pane: String,
        position: usize,
    },
    /// Plot samples cleared with "Clear data".
    Histories(BTreeMap<(Space, u16), VecDeque<[f64; 2]>>),
}
pub struct Session {
    pub _runtime: tokio::runtime::Runtime,
    pub app: AppHandle,
    pub tx: mpsc::UnboundedSender<Action>,
    cancel: mpsc::UnboundedSender<()>,
    pub connection: Option<DeviceConnection>,
    /// The device accepted the Take Control of this connection, and no reading
    /// showed a different owner after it.
    pub took_control: bool,
    /// Counts connections established, so views can act once per connection.
    pub connection_epoch: u64,
    pub devices: Vec<DiscoveredDevice>,
    pub scanning: bool,
    /// The last scan found no device: the networks for a scan of each
    /// address. The user selects one, because of the risk ([`SCAN_RISK`]).
    pub unanswered: Option<Vec<Network>>,
    pub busy: bool,
    pub readings: BTreeMap<(Space, u16), RegisterData>,
    pub histories: BTreeMap<(Space, u16), VecDeque<[f64; 2]>>,
    /// Seconds of history the longest open Plot window shows. Samples that
    /// recent are kept even past the "samples kept per trace" preference.
    pub keep_seconds: f64,
    pub logs: VecDeque<LogEntry>,
    /// A warning for the operator; becomes a toast at the end of the frame.
    pub notice: String,
    pub toasts: Vec<Toast>,
    /// An Undo clicked in a toast, applied by the application next frame.
    pub undo: Option<Undo>,
    /// A widget removed while drawing a dashboard: (container, index, widget).
    /// The dashboard turns it into an Undo toast once it knows its identity.
    pub removed_widget: Option<(Option<String>, usize, Widget)>,
    pub selection: Option<(Space, Entry)>,
    /// The subscriptions that the current pass of a window asks for.
    pub interests: BTreeSet<(Space, u16, String, u64)>,
    /// The subscriptions of the last pass of each window. A hidden window
    /// keeps its set, so its Plots have no gap when it is shown again.
    window_interests: BTreeMap<String, BTreeSet<(Space, u16, String, u64)>>,
    /// The Plot histories that the last pass of each window asked for.
    window_histories: BTreeMap<String, BTreeMap<(Space, u16), String>>,
    pub last_interests: BTreeSet<(Space, u16, String, u64)>,
    /// Addresses whose history a visible plot wants this frame.
    pub history_wanted: BTreeMap<(Space, u16), String>,
    /// Last frame's `history_wanted`, which incoming readings are recorded for.
    history_keys: BTreeMap<(Space, u16), String>,
    pub command_responses: BTreeMap<u16, CommandResponse>,
    pub confirm: Option<(String, Action)>,
    /// The pending confirmation is for a critical command: it needs a hold.
    pub confirm_hold: bool,
    /// Every reading is appended to this file while set.
    pub recording: Option<crate::recording::Recorder>,
    /// Take Control as soon as the pending connection succeeds.
    control_after_connect: bool,
    pub writes: BTreeMap<(Space, u16), WriteOutcome>,
    pub commands: BTreeMap<u16, WriteOutcome>,
    /// Refuses Control, writes and commands. A program sets it once, at its
    /// start, for an operator who must only monitor.
    pub read_only: bool,
    /// The ports when no address gives one, from the settings of the user.
    pub ports: Ports,
    /// The port of the last attempt to connect, if it was the default port.
    default_port: Option<u16>,
    /// The connection is lost, and the device closes each new one at once.
    pub client_limit: bool,
}
impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}
impl Session {
    pub fn new() -> Self {
        // One socket and a few timers: two workers, not one per core.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Tokio runtime");
        let app = AppHandle::new();
        let (tx, mut rx) = mpsc::unbounded_channel::<Action>();
        let (cancel, mut cancelled) = mpsc::unbounded_channel::<()>();
        let a = app.clone();
        runtime.spawn(async move {
            let mut subscriptions: BTreeMap<(Space, u16), (u64, String, u64)> = BTreeMap::new();
            // Actions that survived a Disconnect, still in submission order.
            let mut backlog: VecDeque<Action> = VecDeque::new();
            loop {
                let action = match backlog.pop_front() {
                    Some(action) => action,
                    None => tokio::select! {
                        biased;
                        Some(()) = cancelled.recv() => {
                            disconnect(&a, &mut rx, &mut backlog).await;
                            continue;
                        }
                        action = rx.recv() => match action {
                            Some(action) => action,
                            None => break,
                        },
                    },
                };
                let result = match action {
                    Action::Disconnect => {
                        disconnect(&a, &mut rx, &mut backlog).await;
                        Ok(())
                    }
                    Action::Subscriptions(wanted) => {
                        // Not cancellable: it must keep `subscriptions` in step
                        // with the backend's registry.
                        update_subscriptions(&a, &mut subscriptions, wanted).await;
                        Ok(())
                    }
                    action => tokio::select! {
                        // Connecting, retrying, rate limiting and a full request
                        // queue can each take seconds; Disconnect must not wait
                        // behind them.
                        biased;
                        Some(()) = cancelled.recv() => {
                            disconnect(&a, &mut rx, &mut backlog).await;
                            Ok(())
                        }
                        result = run(&a, action) => result,
                    },
                };
                if let Err(error) = result {
                    a.emit(Event::Error(error));
                }
            }
            let _ = commands::disconnect_device(a.state()).await;
        });
        Self {
            _runtime: runtime,
            app,
            tx,
            cancel,
            connection: None,
            took_control: false,
            connection_epoch: 0,
            devices: vec![],
            scanning: false,
            unanswered: None,
            busy: false,
            readings: BTreeMap::new(),
            histories: BTreeMap::new(),
            keep_seconds: 0.,
            logs: VecDeque::new(),
            notice: String::new(),
            toasts: vec![],
            undo: None,
            removed_widget: None,
            selection: None,
            interests: BTreeSet::new(),
            window_interests: BTreeMap::new(),
            window_histories: BTreeMap::new(),
            last_interests: BTreeSet::new(),
            history_wanted: BTreeMap::new(),
            history_keys: BTreeMap::new(),
            command_responses: BTreeMap::new(),
            confirm: None,
            confirm_hold: false,
            recording: None,
            control_after_connect: false,
            writes: BTreeMap::new(),
            commands: BTreeMap::new(),
            read_only: false,
            ports: Ports::default(),
            default_port: None,
            client_limit: false,
        }
    }
    /// Resolves the user's address to an endpoint. An explicit `host:port` wins;
    /// otherwise a discovered Device at that address supplies the port it
    /// reported for the chosen transport, then the protocol default applies.
    pub fn endpoint(&self, address: &str, udp: bool) -> Result<(String, u16), String> {
        let address = address.trim();
        if address.is_empty() {
            return Err("Enter a device address".into());
        }
        if let Ok(socket) = address.parse::<std::net::SocketAddr>() {
            if socket.port() == 0 {
                return Err(format!("Invalid port in {address}"));
            }
            return Ok((socket.ip().to_string(), socket.port()));
        }
        if let Some((host, port)) = address.rsplit_once(':') {
            if !host.contains(':') {
                let port = port
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(|| format!("Invalid port in {address}"))?;
                return Ok((host.to_string(), port));
            }
        }
        let reported = self
            .devices
            .iter()
            .find(|d| d.ip_address == address)
            .map(|d| if udp { d.udp_port } else { d.tcp_port })
            .filter(|p| *p != 0);
        let default = self.ports.data(udp);
        Ok((address.to_string(), reported.unwrap_or(default)))
    }
    /// The address of a discovered device to store. It has a port only if this
    /// is not the default port, so that the user can change the transport.
    pub fn stored_address(&self, device: &DiscoveredDevice, udp: bool) -> String {
        let (ip, port) = (
            &device.ip_address,
            if udp {
                device.udp_port
            } else {
                device.tcp_port
            },
        );
        if port == 0 || port == self.ports.data(udp) {
            ip.clone()
        } else {
            format!("{ip}:{port}")
        }
    }
    pub fn scan(&mut self) {
        self.send(Action::Scan(self.ports.udp));
    }
    /// Sends the request to each address of `network`. Only after the user
    /// saw [`SCAN_RISK`].
    pub fn scan_network(&mut self, network: Network) {
        self.send(Action::ScanNetwork(network, self.ports.udp));
    }
    /// Connects, then takes Control once the connection is up.
    pub fn connect_and_control(&mut self, address: &str, udp: bool) {
        self.control_after_connect = true;
        self.connect_to(address, udp);
    }
    /// Sends the Take Control a [`Self::connect_and_control`] asked for, once
    /// connected; forgets it if the attempt ended without a connection.
    fn control_when_connected(&mut self) {
        if !self.control_after_connect {
            return;
        }
        if self.connected() {
            self.control_after_connect = false;
            if !self.controlled() {
                self.send(Action::Control);
            }
        } else if self.connection.is_none() && !self.busy {
            self.control_after_connect = false;
        }
    }
    pub fn connect_to(&mut self, address: &str, udp: bool) {
        match self.endpoint(address, udp) {
            Ok((host, port)) => self.send(Action::Connect(host, port, udp)),
            Err(e) => self.notice = e,
        }
    }
    pub fn auto_connect(&mut self, address: &str, udp: bool, attempts: u32, delay: u64) {
        match self.endpoint(address, udp) {
            Ok((host, port)) => self.send(Action::AutoConnect(host, port, udp, attempts, delay)),
            Err(e) => self.notice = e,
        }
    }
    pub fn send(&mut self, action: Action) {
        let controls = matches!(
            action,
            Action::Control | Action::Release(_) | Action::Write(..) | Action::Command(..)
        );
        if self.read_only && controls {
            self.notice = "Read-only mode: Control, writes and commands are not possible".into();
            return;
        }
        if matches!(action, Action::Write(..) | Action::Command(..)) && !self.controlled() {
            self.notice =
                "Take Control on this connection before writing or sending commands".into();
            return;
        }
        match &action {
            Action::Write(space, address, _) => {
                self.writes.insert(
                    (*space, *address),
                    WriteOutcome {
                        sent_at: crate::communicator::now_ms(),
                        status: OutcomeStatus::Sending,
                        acked_at: None,
                        refusal: None,
                    },
                );
            }
            Action::Command(code, _) => {
                self.commands.insert(
                    *code,
                    WriteOutcome {
                        sent_at: crate::communicator::now_ms(),
                        status: OutcomeStatus::Sending,
                        acked_at: None,
                        refusal: None,
                    },
                );
            }
            // No write follows a release, also before the reply comes.
            Action::Release(_) => self.took_control = false,
            Action::Disconnect => {
                self.confirm = None;
                self.connection = None;
                self.took_control = false;
                self.busy = false;
                self.writes.clear();
                self.commands.clear();
                if let Err(e) = self.cancel.send(()) {
                    self.notice = e.to_string();
                }
                return;
            }
            Action::Scan(_) | Action::ScanNetwork(..) => {
                self.scanning = true;
                self.unanswered = None;
                self.devices.clear();
            }
            Action::Connect(_, port, udp) | Action::AutoConnect(_, port, udp, ..) => {
                self.default_port = (*port == self.ports.data(*udp)).then_some(*port);
                self.client_limit = false;
                self.busy = true;
                self.confirm = None;
                self.connection = None;
                self.took_control = false;
                self.writes.clear();
                self.commands.clear();
                self.readings.clear();
                self.histories.clear();
            }
            _ => {}
        }
        if let Err(e) = self.tx.send(action) {
            self.notice = e.to_string();
        }
    }
    /// Whether a write or command still awaits its acknowledgement.
    pub fn awaiting_outcome(&self) -> bool {
        self.writes
            .values()
            .chain(self.commands.values())
            .any(|o| o.status == OutcomeStatus::Sending)
    }
    /// Why the current connection deserves a warning: the protocol has no
    /// authentication, so any host that can reach the device can command it.
    /// `None` for TCP inside a private or loopback network.
    pub fn exposure(&self) -> Option<&'static str> {
        let c = self.connection.as_ref().filter(|_| self.connected())?;
        let private = match c.ip.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => {
                ip.is_private() || ip.is_loopback() || ip.is_link_local()
            }
            Ok(std::net::IpAddr::V6(ip)) => {
                ip.is_loopback()
                    || (ip.segments()[0] & 0xfe00) == 0xfc00
                    || (ip.segments()[0] & 0xffc0) == 0xfe80
            }
            // A host name: where it resolves is not shown, so warn.
            Err(_) => false,
        };
        if !private {
            Some("This device is outside a private network. DSHub's protocol has no authentication: any host that can reach it can read, write and take Control.")
        } else if c.interface_type == InterfaceType::Udp {
            Some("UDP replies are not authenticated and are easy to spoof on a shared network. Prefer TCP where possible.")
        } else {
            None
        }
    }
    /// The connected Device's board type, when discovery reported it.
    pub fn board_type(&self) -> Option<u8> {
        let c = self.connection.as_ref().filter(|_| self.connected())?;
        self.devices
            .iter()
            .find(|d| d.ip_address == c.ip)
            .map(|d| d.board_type)
    }
    pub fn connected(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|c| c.connected && !c.reconnecting)
    }
    pub fn controlled(&self) -> bool {
        self.took_control
            && self
                .connection
                .as_ref()
                .is_some_and(|c| c.connected && c.control_state == own_interface(c) as u32)
    }
    /// The interface that has Control, as a value of CONTROL_INTERFACE. 0: no
    /// interface, or not connected.
    pub fn control_owner(&self) -> i32 {
        let c = self.connection.as_ref().filter(|_| self.connected());
        c.map_or(0, |c| c.control_state as i32)
    }
    /// Whether all UDP clients of the device share the Control that this
    /// connection can take: the device knows only the transport.
    pub fn shares_control(&self) -> bool {
        let c = self.connection.as_ref();
        c.is_some_and(|c| c.interface_type == InterfaceType::Udp)
    }
    /// The question before a release, if a different client has Control.
    pub fn release_question(&self) -> Option<String> {
        let owner = self.control_owner();
        (owner != 0 && !self.controlled()).then(|| {
            format!(
                "Release the Control of {}? It then cannot write or send commands until it \
                 takes Control again.",
                control_interface_name(owner)
            )
        })
    }
    /// Releases Control, or asks first if a different client has it.
    pub fn release_control(&mut self) {
        let release = Action::Release(self.control_owner());
        match self.release_question() {
            Some(question) if !self.read_only => {
                self.confirm_hold = false;
                self.confirm = Some((question, release));
            }
            None if !self.controlled() => self.notice = "No interface has Control".into(),
            _ => self.send(release),
        }
    }
    /// Disconnects, and releases Control first. It blocks for at most 250 ms, so
    /// use it only at the end of the program.
    pub fn close(&mut self) {
        if self.connection.is_none() && !self.busy {
            return;
        }
        self.app.drain();
        self.send(Action::Disconnect);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < end {
            let mut events = self.app.drain().into_iter();
            if events.any(|e| matches!(e, Event::Disconnected)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    fn control_event(&mut self, event: ControlEvent) {
        let status = |s: i16| format!("status {s}, {}", crate::communicator::status_name(s));
        let (role, text) = match event {
            ControlEvent::Taken => {
                self.took_control = true;
                return;
            }
            ControlEvent::Refused(s) => (
                Role::Error,
                format!("The device refused Take Control ({})", status(s)),
            ),
            ControlEvent::NoRelease(-6) => (
                Role::Info,
                "No interface had Control, so there was nothing to release".into(),
            ),
            ControlEvent::NoRelease(s) => (
                Role::Error,
                format!("The device refused the release of Control ({})", status(s)),
            ),
            ControlEvent::OwnerChanged(now) => (
                Role::Warn,
                format!(
                    "DSHub did not release Control, because the owner changed: now {} has it",
                    control_interface_name(now)
                ),
            ),
            ControlEvent::Released { now, .. }
                if self.connection.as_ref().map(own_interface) == Some(now) =>
            {
                (
                    Role::Warn,
                    "This device has an old datastream library, which cannot release Control. \
                     The request gave Control to the transport of DSHub. DSHub needs library \
                     0.5.0.0 or later."
                        .into(),
                )
            }
            ControlEvent::Released { owner, .. }
                if self.connection.as_ref().map(own_interface) == Some(owner) =>
            {
                (Role::Ok, "Control released".into())
            }
            ControlEvent::Released { owner, .. } => (
                Role::Ok,
                format!("Control of {} released", control_interface_name(owner)),
            ),
        };
        self.toast(role, text);
    }
    pub fn interest(&mut self, b: &Binding, p: &Profile, ms: u64) {
        if b.matches(p) {
            self.interests
                .insert((b.space, b.address, b.name.clone(), ms.max(50)));
        }
    }
    /// Shows a message over the workspace and records it in the Activity log.
    pub fn toast(&mut self, role: Role, text: impl Into<String>) {
        let text = text.into();
        match role {
            Role::Error => log::error!("{text}"),
            Role::Warn => log::warn!("{text}"),
            _ => log::info!("{text}"),
        }
        let now = crate::communicator::now_ms();
        self.logs.push_back(LogEntry {
            level: match role {
                Role::Error => LogLevel::Error,
                Role::Warn => LogLevel::Warning,
                Role::Ok => LogLevel::Success,
                _ => LogLevel::Info,
            },
            category: LogCategory::Connection,
            message: text.clone(),
            timestamp: now,
            packet_data: None,
        });
        if let Some(last) = self
            .toasts
            .last_mut()
            .filter(|t| t.text == text && t.role == role)
        {
            last.count += 1;
            last.created = now;
            return;
        }
        self.toasts.push(Toast {
            role,
            text,
            created: now,
            count: 1,
            undo: None,
        });
        // Keep the stack short; the Activity log holds the full history.
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }
    /// Reports a removal with an Undo action. Not written to the Activity log:
    /// it is an editing step, not a device or application event.
    pub fn removed(&mut self, text: impl Into<String>, undo: Undo) {
        self.toasts.push(Toast {
            role: Role::Info,
            text: text.into(),
            created: crate::communicator::now_ms(),
            count: 1,
            undo: Some(undo),
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }
    /// Turns a pending notice into a warning toast.
    fn flush_notice(&mut self) {
        if !self.notice.is_empty() {
            let text = std::mem::take(&mut self.notice);
            self.toast(Role::Warn, text);
        }
    }
    /// Clears every plot's samples; a toast offers to bring them back.
    pub fn clear_histories(&mut self) {
        let cleared = std::mem::take(&mut self.histories);
        let samples: usize = cleared.values().map(VecDeque::len).sum();
        if samples > 0 {
            self.removed(
                format!("Cleared {samples} plot samples"),
                Undo::Histories(cleared),
            );
        }
    }
    /// Puts cleared samples back, ahead of any recorded since.
    pub fn restore_histories(&mut self, cleared: BTreeMap<(Space, u16), VecDeque<[f64; 2]>>) {
        for (key, mut points) in cleared {
            if let Some(newer) = self.histories.remove(&key) {
                points.extend(newer);
            }
            // Kept through this frame's sync even if no plot asked yet.
            self.history_wanted.entry(key).or_default();
            self.histories.insert(key, points);
        }
    }
    /// Asks for `b`'s readings to be kept as a plot history.
    pub fn want_history(&mut self, b: &Binding) {
        self.history_wanted
            .entry((b.space, b.address))
            .or_insert_with(|| b.name.clone());
    }
    /// Starts the pass of a window: its subscriptions are collected again.
    pub fn begin_pass(&mut self) {
        self.interests.clear();
    }
    /// Ends the pass of `window`: keeps the subscriptions and the histories
    /// that it asked for until its next pass.
    pub fn end_pass(&mut self, window: &str) {
        let set = std::mem::take(&mut self.interests);
        self.window_interests.insert(window.to_string(), set);
        let histories = std::mem::take(&mut self.history_wanted);
        self.window_histories.insert(window.to_string(), histories);
    }
    /// Forgets the subscriptions of the windows that `keep` rejects.
    pub fn retain_windows(&mut self, keep: impl Fn(&str) -> bool) {
        self.window_interests.retain(|window, _| keep(window));
        self.window_histories.retain(|window, _| keep(window));
    }
    /// Ends a frame: sends changed subscriptions and drops histories that no
    /// window plots. Each window keeps the sets of its last pass.
    pub fn sync(&mut self) {
        self.flush_notice();
        let wanted: BTreeSet<_> = self.window_interests.values().flatten().cloned().collect();
        if wanted != self.last_interests {
            self.send(Action::Subscriptions(wanted.clone()));
            self.last_interests = wanted;
        }
        let mut wanted = std::mem::take(&mut self.history_wanted);
        for histories in self.window_histories.values() {
            for (key, name) in histories {
                wanted.entry(*key).or_insert_with(|| name.clone());
            }
        }
        if wanted.len() != self.history_keys.len() || !wanted.keys().eq(self.history_keys.keys()) {
            self.log_plot_changes(&wanted);
        }
        self.history_keys = wanted;
        let keys = &self.history_keys;
        self.histories.retain(|k, _| keys.contains_key(k));
    }
    /// Records traces that started or stopped keeping a history.
    fn log_plot_changes(&mut self, wanted: &BTreeMap<(Space, u16), String>) {
        if !self
            .app
            .state()
            .log_filter
            .category_enabled(&LogCategory::Plotting)
        {
            return;
        }
        let now = crate::communicator::now_ms();
        let entry = |message: String| LogEntry {
            level: LogLevel::Info,
            category: LogCategory::Plotting,
            message,
            timestamp: now,
            packet_data: None,
        };
        let describe = |(s, address): &(Space, u16), name: &str| {
            let space = match s {
                Space::Register => "register",
                Space::Parameter => "parameter",
                Space::SysRegister => "system register",
            };
            format!("{name} ({space} {address})")
        };
        for (key, name) in wanted {
            if !self.history_keys.contains_key(key) {
                let text = format!("Recording plot history for {}", describe(key, name));
                self.logs.push_back(entry(text));
            }
        }
        for (key, name) in &self.history_keys {
            if !wanted.contains_key(key) {
                let text = format!("Stopped recording plot history for {}", describe(key, name));
                self.logs.push_back(entry(text));
            }
        }
    }
    pub fn read(&mut self, s: Space, e: &Entry) {
        self.send(Action::Read(s, e.address, e.name.clone()));
    }
    pub fn write(
        &mut self,
        s: Space,
        e: &Entry,
        text: &str,
        meta: Option<&Metadata>,
        confirm: bool,
    ) {
        if !self.connected() {
            self.notice = "Connect to a device first".into();
            return;
        }
        if !e.writable || s == Space::SysRegister {
            self.notice = "This entry is read-only".into();
            return;
        }
        match e.encode(text) {
            Ok(value) => {
                self.write_raw(s, e, value, text, meta, confirm);
            }
            Err(e) => self.notice = e,
        }
    }
    /// Writes `value`, or asks for confirmation first. Returns whether the
    /// write was submitted (or is awaiting confirmation), not refused.
    pub fn write_raw(
        &mut self,
        s: Space,
        e: &Entry,
        value: i32,
        text: &str,
        meta: Option<&Metadata>,
        confirm: bool,
    ) -> bool {
        if !e.writable || s == Space::SysRegister || !self.connected() {
            self.notice = "Entry cannot be written in the current state".into();
            return false;
        }
        if let Some(Err(error)) = meta.map(|m| m.check(e, value)) {
            self.notice = error;
            return false;
        }
        let action = Action::Write(s, e.address, value);
        if confirm {
            let unit = meta
                .map(|m| m.unit.as_str())
                .filter(|u| !u.is_empty())
                .map(|u| format!(" {u}"))
                .unwrap_or_default();
            let current = self
                .readings
                .get(&(s, e.address))
                .filter(|r| r.valid)
                .map(|r| DisplayFormat::Native.format_with(e, r.value, meta))
                .unwrap_or_else(|| "not read yet".into());
            let proposed = DisplayFormat::Native.format_with(e, value, meta);
            self.confirm = Some((
                format!(
                    "Write {} to {}?\nDevice value: {current}{unit}\nNew value: {proposed}{unit}",
                    text.trim(),
                    e.name
                ),
                action,
            ));
            self.confirm_hold = false;
            true
        } else {
            let controlled = self.controlled();
            self.send(action);
            controlled
        }
    }
    /// Like [`Self::write_raw`], from text in `format`.
    pub fn write_formatted(
        &mut self,
        s: Space,
        e: &Entry,
        text: &str,
        format: DisplayFormat,
        meta: Option<&Metadata>,
        confirm: bool,
    ) -> bool {
        match format.encode_with(e, text, meta) {
            Ok(raw) => self.write_raw(s, e, raw, text, meta, confirm),
            Err(error) => {
                self.notice = error;
                false
            }
        }
    }

    /// Sends a command; `info` is its catalogue entry, when it has one.
    /// Critical commands are always confirmed, with a press-and-hold.
    pub fn command(&mut self, code: u16, value: i32, info: Option<&SysCommand>, confirm: bool) {
        if !self.controlled() {
            self.notice = "Take Control before sending commands".into();
            return;
        }
        let a = Action::Command(code, value);
        let critical = info.is_some_and(|c| c.critical);
        if confirm || critical {
            let device = self
                .connection
                .as_ref()
                .map(|c| {
                    c.device_name
                        .clone()
                        .unwrap_or_else(|| format!("{}:{}", c.ip, c.port))
                })
                .unwrap_or_default();
            let message = match info {
                Some(c) if c.description.is_empty() => {
                    format!(
                        "Send {} (command {code}, value {value}) to {device}?",
                        c.name
                    )
                }
                Some(c) => format!(
                    "Send {} (command {code}, value {value}) to {device}?\n{}",
                    c.name, c.description
                ),
                None => format!("Send command {code} with value {value} to {device}?"),
            };
            self.confirm = Some((message, a));
            self.confirm_hold = critical;
        } else {
            self.send(a);
        }
    }
    /// Takes the backend events; returns how many there were.
    pub fn drain(&mut self, p: &Profile, prefs: &Preferences) -> usize {
        self.flush_notice();
        self.control_when_connected();
        let events = self.app.drain();
        let drained = events.len();
        for event in events {
            match event {
                Event::DeviceDiscovered(d) => {
                    if !self.devices.iter().any(|x| x.ip_address == d.ip_address) {
                        self.devices.push(d);
                    }
                }
                Event::ScanComplete => {
                    self.scanning = false;
                    self.unanswered = self.devices.is_empty().then(networks);
                }
                Event::Control(event) => self.control_event(event),
                Event::ClientLimit => {
                    self.client_limit = true;
                    self.toast(
                        Role::Warn,
                        "The device closes each new connection. Possibly another client has it, or \
                         the device did not yet end the old connection. DSHub continues to try.",
                    );
                }
                Event::ConnectionStatus(c) => {
                    self.took_control = false;
                    self.client_limit = false;
                    if !c.connected {
                        self.confirm = None;
                        for outcome in self.writes.values_mut().chain(self.commands.values_mut()) {
                            if outcome.status == OutcomeStatus::Sending {
                                outcome.status = OutcomeStatus::Unknown;
                            }
                        }
                        self.readings.clear();
                    } else if self.connection.as_ref().is_some_and(|old| old.reconnecting) {
                        self.toast(
                            Role::Info,
                            "Connection restored. Take Control again before writing or sending commands.",
                        );
                    }
                    if c.connected {
                        self.default_port = None;
                    }
                    if c.connected && !self.connected() {
                        self.connection_epoch += 1;
                    }
                    self.connection = Some(c);
                }
                Event::Disconnected => {
                    self.client_limit = false;
                    self.default_port = None;
                    self.connection = None;
                    self.readings.clear();
                }
                Event::Idle => self.busy = false,
                Event::Error(error) => {
                    self.busy = false;
                    let text = match self.default_port.take() {
                        // A device replied, so the port is correct.
                        Some(port) if error != commands::CLIENT_LIMIT => {
                            format!("{error}. {}", default_port_hint(port))
                        }
                        _ => error,
                    };
                    self.toast(Role::Error, text);
                }
                Event::Log(l) => {
                    // Problems also reach the log file for field reports.
                    match l.level {
                        LogLevel::Error => log::error!("{}", l.message),
                        LogLevel::Warning => log::warn!("{}", l.message),
                        _ => {}
                    }
                    self.logs.push_back(l)
                }
                Event::CommandResponse(response) => {
                    if response.valid {
                        self.toast(
                            Role::Ok,
                            format!("Command {} acknowledged", response.command),
                        );
                    } else {
                        self.toast(
                            Role::Error,
                            format!(
                                "Command {} refused: {}",
                                response.command,
                                crate::communicator::refusal(response.status)
                            ),
                        );
                    }
                    if let Some(outcome) = self.commands.get_mut(&response.command) {
                        outcome.status = if response.valid {
                            OutcomeStatus::Confirmed
                        } else {
                            OutcomeStatus::Refused
                        };
                        outcome.refusal = (!response.valid).then_some(response.status);
                    }
                    self.command_responses.insert(response.command, response);
                }
                Event::WriteAck(ack) => {
                    let s = match ack.command {
                        CMD_WRITE_REGISTER => Space::Register,
                        CMD_WRITE_PARAMETER => Space::Parameter,
                        _ => Space::SysRegister,
                    };
                    if let Some(outcome) = self.writes.get_mut(&(s, ack.address)) {
                        // A late acknowledgement still settles a write that
                        // was given up on as "Unknown".
                        if matches!(
                            outcome.status,
                            OutcomeStatus::Sending | OutcomeStatus::Unknown
                        ) && ack.timestamp >= outcome.sent_at
                        {
                            outcome.status = if ack.valid {
                                OutcomeStatus::Confirmed
                            } else {
                                OutcomeStatus::Refused
                            };
                            outcome.acked_at = ack.valid.then_some(ack.timestamp);
                            outcome.refusal = (!ack.valid).then_some(ack.status);
                        }
                    }
                    // Read the value back so every view shows what the Device
                    // now holds; the acknowledgement itself is not a reading.
                    if ack.valid && s != Space::SysRegister {
                        if let Some(e) = p.entry_at(s, ack.address) {
                            self.send(Action::Read(s, e.address, e.name));
                        }
                    }
                }
                Event::Register(r) => self.reading(Space::Register, r, p, prefs),
                Event::Parameter(r) => self.reading(Space::Parameter, r, p, prefs),
                Event::SysRegister(r) => self.reading(Space::SysRegister, r, p, prefs),
            }
        }
        let now = crate::communicator::now_ms();
        for outcome in self.writes.values_mut().chain(self.commands.values_mut()) {
            if outcome.status == OutcomeStatus::Sending && now - outcome.sent_at > 5000. {
                outcome.status = OutcomeStatus::Unknown;
            }
        }
        while self.logs.len() > prefs.log_settings.max_log_count as usize {
            self.logs.pop_front();
        }
        drained
    }
    /// Starts or stops recording readings to a file.
    pub fn toggle_recording(&mut self) {
        match self.recording.take() {
            Some(recorder) => {
                let samples = recorder.samples;
                match recorder.finish() {
                    Ok(path) => self.toast(
                        Role::Ok,
                        format!("Recorded {samples} samples to {}", path.display()),
                    ),
                    Err(e) => self.toast(Role::Error, format!("Recording failed: {e}")),
                }
            }
            None => match crate::recording::Recorder::start() {
                Ok(recorder) => self.recording = Some(recorder),
                Err(e) => self.toast(Role::Error, format!("Cannot record: {e}")),
            },
        }
    }
    /// Loads a recording's samples as plot histories; returns its tracks'
    /// addresses and names for the caller to plot.
    pub fn replay(&mut self, text: &str, prefs: &Preferences) -> Vec<(Space, u16, String)> {
        let tracks = match crate::recording::parse(text) {
            Ok(tracks) => tracks,
            Err(e) => {
                self.toast(Role::Error, e);
                return vec![];
            }
        };
        let mut plotted = vec![];
        for mut track in tracks {
            while track.points.len() > prefs.max_points {
                track.points.pop_front();
            }
            let key = (track.space, track.address);
            // Kept through this frame's sync, before any pane plots it.
            self.history_wanted.insert(key, track.name.clone());
            self.histories.insert(key, track.points);
            plotted.push((track.space, track.address, track.name));
        }
        plotted
    }
    fn reading(&mut self, s: Space, r: RegisterData, p: &Profile, prefs: &Preferences) {
        if r.valid {
            if let Some(recorder) = &mut self.recording {
                recorder.write(s, &r, p.entry_at(s, r.address).as_ref());
            }
            // A recording that can no longer be written stops, and says so.
            if let Some(error) = self.recording.as_mut().and_then(|r| r.error.take()) {
                let samples = self.recording.take().map_or(0, |r| r.samples);
                self.toast(
                    Role::Error,
                    format!("Recording stopped after {samples} samples: {error}"),
                );
            }
        }
        if s == Space::SysRegister && r.address == CONTROL_INTERFACE && r.valid {
            let held = self.controlled();
            if let Some(c) = &mut self.connection {
                c.control_state = r.value as u32;
            }
            if held && !self.controlled() {
                self.took_control = false;
                self.toast(
                    Role::Warn,
                    match r.value {
                        0 => "Control was released: no interface has it now. Writes and commands are disabled until you take it again.".into(),
                        n => format!(
                            "Control was taken by {}. Writes and commands are disabled until you take it back.",
                            control_interface_name(n)
                        ),
                    },
                );
            }
        }
        // Only addresses something plots keep a history; everything else needs
        // just the latest value.
        if r.valid && self.history_keys.contains_key(&(s, r.address)) {
            if let Some(e) = p.entry_at(s, r.address) {
                let value = e.decode(r.value);
                if value.is_finite() {
                    let h = self.histories.entry((s, r.address)).or_default();
                    let now = r.timestamp / 1000.;
                    h.push_back([now, value]);
                    trim_history(h, prefs.max_points, now - self.keep_seconds);
                }
            }
        }
        self.readings.insert((s, r.address), r);
    }
    pub fn raw_read(&mut self, s: Space, address: u16) {
        self.send(Action::Read(s, address, format!("{}_{address}", s.title())));
    }
}

const CONTROL_INTERFACE: u16 = 2;
/// The value of CONTROL_INTERFACE when the transport of `c` has Control.
fn own_interface(c: &DeviceConnection) -> i32 {
    match c.interface_type {
        InterfaceType::Tcp => 1,
        InterfaceType::Udp => 2,
    }
}

/// What to do when a device does not reply on the default port.
fn default_port_hint(port: u16) -> String {
    format!(
        "DSHub used the default port {port}. If the device has a different port, type it after \
         the address or change the default ports. An old device can need a firmware update."
    )
}

/// PROTOCOL.md, Control Interface Values.
pub fn control_interface_name(value: i32) -> &'static str {
    match value {
        0 => "no interface",
        1 => "a TCP datastream client",
        2 => "a UDP datastream client",
        101 => "the TCP command line",
        102 => "USB",
        103 => "the control panel",
        _ => "another interface",
    }
}

/// The same, short, for "Control: …" in a status line.
pub fn control_interface_short(value: i32) -> String {
    match value {
        0 => "nobody".into(),
        1 => "a TCP client".into(),
        2 => "a UDP client".into(),
        101 => "TCP command line".into(),
        102 => "USB".into(),
        103 => "control panel".into(),
        _ => format!("interface {value}"),
    }
}

/// After a scan with no reply.
pub const SCAN_HINT: &str = "No device replied. A firewall on this computer can drop the replies.";
/// Before a scan of each address.
pub const SCAN_RISK: &str = "On a company or guest network, the administrator can see this as an \
                             attack. Use it only on your own network, or with permission.";

async fn run(a: &AppHandle, action: Action) -> Result<(), String> {
    let state = a.state();
    match action {
        Action::Scan(port) => commands::start_scan(a.clone(), port, None, state).await,
        Action::ScanNetwork(network, port) => {
            commands::start_scan(a.clone(), port, Some(network), state).await
        }
        Action::Connect(ip, port, udp) => {
            let result = connect(a, ip, port, udp).await;
            a.emit(Event::Idle);
            result
        }
        Action::AutoConnect(ip, port, udp, retries, delay) => {
            let mut result = Err("No connection attempts requested".into());
            for attempt in 0..retries.max(1) {
                result = connect(a, ip.clone(), port, udp).await;
                if result.is_ok() {
                    break;
                }
                if attempt + 1 < retries {
                    tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                }
            }
            a.emit(Event::Idle);
            result
        }
        Action::Control => commands::take_control(state).await,
        Action::Release(owner) => commands::release_control(owner, state).await,
        Action::Read(s, address, name) => match s {
            Space::Register => commands::read_register(address, name, state).await,
            Space::Parameter => commands::read_parameter(address, name, state).await,
            Space::SysRegister => commands::read_system_register(address, name, state).await,
        },
        Action::Write(s, address, value) => match s {
            Space::Register => commands::write_register(address, value, state).await,
            Space::Parameter => commands::write_parameter(address, value, state).await,
            Space::SysRegister => Err("System registers are read-only".into()),
        },
        Action::Command(code, value) => commands::send_sys_command(code, value, state).await,
        Action::LogSettings(settings) => commands::update_log_settings(settings, state).await,
        Action::Disconnect | Action::Subscriptions(_) => Ok(()),
    }
}

/// Disconnects, then drops device traffic that was queued for the connection
/// that no longer exists. Everything else keeps its order in `backlog`.
async fn disconnect(
    a: &AppHandle,
    rx: &mut mpsc::UnboundedReceiver<Action>,
    backlog: &mut VecDeque<Action>,
) {
    let _ = commands::disconnect_device(a.state()).await;
    a.emit(Event::Idle);
    a.emit(Event::Disconnected);
    while let Ok(action) = rx.try_recv() {
        backlog.push_back(action);
    }
    backlog.retain(|action| !action.targets_connection());
}

async fn update_subscriptions(
    a: &AppHandle,
    subscriptions: &mut BTreeMap<(Space, u16), (u64, String, u64)>,
    wanted: BTreeSet<(Space, u16, String, u64)>,
) {
    let state = a.state();
    let mut desired: BTreeMap<(Space, u16), (String, u64)> = BTreeMap::new();
    for (s, address, name, ms) in wanted {
        desired
            .entry((s, address))
            .and_modify(|v| v.1 = v.1.min(ms))
            .or_insert((name, ms));
    }
    let old: Vec<_> = subscriptions
        .iter()
        .filter(|(k, (_, name, ms))| desired.get(k) != Some(&(name.clone(), *ms)))
        .map(|(k, v)| (*k, v.0))
        .collect();
    for (key, id) in old {
        let _ = poll::unsubscribe_address(id, a.clone(), state).await;
        subscriptions.remove(&key);
    }
    for ((s, address), (name, ms)) in desired {
        if subscriptions.contains_key(&(s, address)) {
            continue;
        }
        let source = match s {
            Space::Register => poll::DataSource::Register,
            Space::Parameter => poll::DataSource::Parameter,
            Space::SysRegister => poll::DataSource::SysRegister,
        };
        if let Ok(id) =
            poll::subscribe_address(source, address, name.clone(), ms, a.clone(), state).await
        {
            subscriptions.insert((s, address), (id, name, ms));
        }
    }
}

async fn connect(app: &AppHandle, ip: String, port: u16, udp: bool) -> Result<(), String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        commands::connect_device(
            ip,
            port,
            if udp {
                InterfaceType::Udp
            } else {
                InterfaceType::Tcp
            },
            None,
            app.clone(),
            app.state(),
        ),
    )
    .await
    .map_err(|_| "Connection timed out".to_string())?
}

/// The most samples a trace keeps, whatever its Plots show: about 32 MB.
pub const MAX_HISTORY: usize = 2_000_000;
/// Drops a history's oldest samples beyond `keep` of them, except those at
/// or after `keep_from` (seconds), which an open Plot window shows; never
/// more than [`MAX_HISTORY`].
pub fn trim_history(h: &mut VecDeque<[f64; 2]>, keep: usize, keep_from: f64) {
    while h.len() > MAX_HISTORY || (h.len() > keep && h.front().is_some_and(|p| p[0] < keep_from)) {
        h.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that holds Control, with an action queue that the test reads.
    fn controlled() -> (Session, mpsc::UnboundedReceiver<Action>) {
        let mut session = Session::new();
        let (tx, rx) = mpsc::unbounded_channel();
        session.tx = tx;
        session.connection = Some(DeviceConnection {
            ip: "127.0.0.1".into(),
            port: 22009,
            interface_type: InterfaceType::Tcp,
            connected: true,
            reconnecting: false,
            control_state: 1,
            device_name: None,
        });
        session.took_control = true;
        (session, rx)
    }

    #[test]
    fn a_read_only_session_sends_no_control_write_or_command() {
        let actions = [
            Action::Control,
            Action::Write(Space::Register, 10, 1),
            Action::Command(14, 0),
            Action::Release(1),
        ];
        let (mut session, mut rx) = controlled();
        for action in actions.clone() {
            session.send(action);
        }
        assert_eq!(std::iter::from_fn(|| rx.try_recv().ok()).count(), 4);
        session.writes.clear();
        session.commands.clear();
        session.read_only = true;
        for action in actions {
            session.send(action);
            assert!(!std::mem::take(&mut session.notice).is_empty());
        }
        assert!(session.writes.is_empty() && session.commands.is_empty());
        assert!(rx.try_recv().is_err());
        session.send(Action::Read(Space::Register, 10, "A".into()));
        assert!(matches!(rx.try_recv(), Ok(Action::Read(..))));
    }
}
