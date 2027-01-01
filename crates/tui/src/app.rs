//! The state of the application, and what each key does.
//!
//! No single key writes a value or sends a command. Each needs a dialog or a
//! selected button of a dashboard, and then Enter.
use crate::{
    address::{AddressBox, Ask, Part},
    args::Options,
    dash::{self, Move, Sheet},
    dialog::{Dialog, Focus},
    plot::{self, Axis, Canvas, Picture, Plot},
    settings::{Recent, Settings},
    stream::{self, Live, Row, Start},
    text::{clean, Field},
    views,
};
use dshub_core::{
    backend::stream::record::Format,
    communicator::now_ms,
    model::*,
    session::{Action, OutcomeStatus, Session, WriteOutcome},
    stream_view,
    types::*,
};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap},
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// The smallest terminal that shows the views.
pub const SMALLEST: (u16, u16) = (80, 24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    Connect,
    Registers,
    Parameters,
    System,
    Commands,
    Plot,
    Dashboard,
    Stream,
    Log,
}
impl View {
    /// The views with a number. The numbers stay the same when more views come.
    pub const TABS: [(char, View, &'static str, &'static str); 8] = [
        ('1', View::Registers, "Registers", "Reg"),
        ('2', View::Parameters, "Parameters", "Par"),
        ('3', View::System, "System", "Sys"),
        ('4', View::Commands, "Commands", "Cmd"),
        ('5', View::Plot, "Plot", "Plot"),
        ('6', View::Dashboard, "Dashboard", "Dash"),
        ('7', View::Stream, "Stream", "Strm"),
        ('8', View::Log, "Log", "Log"),
    ];
    /// A view with no list that a filter can make shorter.
    pub fn no_filter(self) -> bool {
        matches!(
            self,
            View::Connect | View::Plot | View::Dashboard | View::Stream
        )
    }
    pub fn space(self) -> Option<Space> {
        match self {
            View::Registers => Some(Space::Register),
            View::Parameters => Some(Space::Parameter),
            View::System => Some(Space::SysRegister),
            _ => None,
        }
    }
}

/// A list with a selected row and a filter.
#[derive(Debug, Clone, Default)]
pub struct List {
    pub selected: usize,
    /// The first row on the screen.
    pub top: usize,
    pub find: Field,
    /// The keys go to the filter.
    pub finding: bool,
}
impl List {
    /// Keeps the selected row in the list and on the screen.
    pub fn fit(&mut self, rows: usize, page: usize) {
        self.selected = self.selected.min(rows.saturating_sub(1));
        let page = page.max(1);
        self.top = self
            .top
            .clamp((self.selected + 1).saturating_sub(page), self.selected)
            .min(rows.saturating_sub(page));
    }
    fn step(&mut self, code: KeyCode, page: usize) -> bool {
        self.selected = match code {
            KeyCode::Up => self.selected.saturating_sub(1),
            KeyCode::Down => self.selected.saturating_add(1),
            KeyCode::PageUp => self.selected.saturating_sub(page),
            KeyCode::PageDown => self.selected.saturating_add(page),
            KeyCode::Home => 0,
            KeyCode::End => usize::MAX,
            _ => return false,
        };
        true
    }
    pub fn matches(&self, name: &str, address: u16) -> bool {
        let wanted = self.find.text().trim().to_lowercase();
        wanted.is_empty() || name.to_lowercase().contains(&wanted) || address.to_string() == wanted
    }
}

/// How the program ends.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// The user stopped it.
    User,
    /// A signal, or the terminal is gone.
    Signal(&'static str),
    /// A part of the program failed.
    Fault,
}

type Key = (Space, u16);

pub struct App {
    /// Before the session, because it uses the runtime of the session.
    pub stream: Live,
    /// Wakes the main loop.
    notify: Arc<dyn Fn() + Send + Sync>,
    pub session: Session,
    pub profiles: Vec<Profile>,
    pub profile: usize,
    pub settings: Settings,
    /// The settings file; `None` if there is no data folder.
    settings_path: Option<PathBuf>,
    prefs: Preferences,
    pub view: View,
    pub tables: [List; 3],
    /// Automatic read, for each table.
    pub auto: [bool; 3],
    pub commands: List,
    pub log: List,
    /// The log shows the newest line.
    pub follow: bool,
    pub connect: List,
    /// The plots of the present Profile, always `plot::PLOTS`.
    plots: Vec<Plot>,
    pub plotting: plot::State,
    pub dash: dash::State,
    /// Plots with plain characters.
    pub ascii: bool,
    /// For the views with no list.
    no_list: List,
    pub udp: bool,
    pub format: DisplayFormat,
    /// Shown or hidden by the user; `None` follows the width of the terminal.
    pub inspector: Option<bool>,
    pub dialog: Option<Dialog>,
    /// The last reading of each value. The session deletes its readings when
    /// the connection is lost; these stay, and show as old.
    pub seen: BTreeMap<Key, RegisterData>,
    pub area: Rect,
    pub end: Option<End>,
    /// The time when the connection was lost.
    pub lost: Option<f64>,
    epoch: u64,
    /// The text of each value and command that was sent, and the outcome that
    /// the user already knows.
    sent: BTreeMap<Key, (String, f64, OutcomeStatus)>,
    sent_commands: BTreeMap<u16, (String, f64, OutcomeStatus)>,
    /// The address of the present connection attempt.
    target: Option<(String, bool)>,
    /// The address box of the Connect view.
    pub address: AddressBox,
    print: u64,
}

impl App {
    pub fn new(
        options: &Options,
        profiles: Vec<Profile>,
        settings: Settings,
        settings_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let mut profiles = profiles;
        if profiles.is_empty() {
            profiles = default_profiles();
        }
        let mut profile = profiles
            .iter()
            .position(|p| Some(&p.id) == settings.profile.as_ref())
            .unwrap_or(0);
        if let Some(name) = &options.profile {
            let same = |p: &Profile| p.name.eq_ignore_ascii_case(name);
            profile = match profiles.iter().position(same) {
                Some(i) => i,
                None if std::path::Path::new(name).is_file() => {
                    let text = std::fs::read_to_string(name).map_err(|e| format!("{name}: {e}"))?;
                    let mut p = Profile::import(&text).map_err(|e| format!("{name}: {e}"))?;
                    p.require_confirmation();
                    profiles.push(p);
                    profiles.len() - 1
                }
                None => {
                    let names: Vec<_> = profiles.iter().map(|p| clean(&p.name)).collect();
                    return Err(format!(
                        "There is no Profile and no file with the name {}. The Profiles are: {}",
                        clean(name),
                        names.join(", ")
                    ));
                }
            };
        }
        let mut session = Session::new();
        session.read_only = options.read_only;
        session.ports = settings.ports;
        // The box starts with the last address, and with the keys if there is
        // nothing to select below it.
        let mut address = AddressBox::default();
        let mut udp = options.udp;
        match settings.recent.first() {
            Some(last) => {
                udp |= last.udp;
                if let Ok((host, port)) = session.endpoint(&last.address, last.udp) {
                    let own = (udp == last.udp).then_some(port);
                    let usual = session.endpoint(&host, udp).map(|e| e.1).ok();
                    address.set(&host, own.filter(|p| Some(*p) != usual));
                }
            }
            None => address.go(Some(Part::Host)),
        }
        let plots = plot::checked(settings.plots.get(&profiles[profile].id));
        Ok(Self {
            // A test must not write in the data folder of the user.
            stream: Live::new(dshub_core::recording::dir().filter(|_| !cfg!(test))),
            notify: Arc::new(|| {}),
            session,
            profiles,
            profile,
            settings,
            settings_path,
            prefs: Preferences {
                max_points: 0,
                ..Default::default()
            },
            view: View::Connect,
            tables: Default::default(),
            auto: [true; 3],
            commands: List::default(),
            log: List::default(),
            follow: true,
            connect: List::default(),
            plots,
            plotting: plot::State::default(),
            dash: dash::State::default(),
            ascii: options.ascii,
            no_list: List::default(),
            udp,
            format: DisplayFormat::Native,
            inspector: None,
            dialog: None,
            seen: BTreeMap::new(),
            area: Rect::new(0, 0, SMALLEST.0, SMALLEST.1),
            end: None,
            lost: None,
            epoch: 0,
            sent: BTreeMap::new(),
            sent_commands: BTreeMap::new(),
            target: None,
            address,
            print: 0,
        })
    }
    /// Sets what new data does: it wakes the main loop.
    pub fn set_notifier(&mut self, notify: impl Fn() + Send + Sync + 'static) {
        self.notify = Arc::new(notify);
        let notify = self.notify.clone();
        self.session.app.set_notifier(move || notify());
    }
    pub fn profile(&self) -> &Profile {
        &self.profiles[self.profile]
    }
    pub fn list(&mut self) -> &mut List {
        match self.view {
            View::Registers => &mut self.tables[0],
            View::Parameters => &mut self.tables[1],
            View::System => &mut self.tables[2],
            View::Commands => &mut self.commands,
            View::Log => &mut self.log,
            View::Connect => &mut self.connect,
            View::Plot | View::Dashboard | View::Stream => &mut self.no_list,
        }
    }
    /// The entries of a table that agree with its filter.
    pub fn entries(&self, space: Space) -> Vec<Entry> {
        let list = &self.tables[space as usize];
        let parsed = self.profile().parsed(space);
        let found = parsed
            .entries
            .iter()
            .filter(|e| list.matches(&e.name, e.address));
        found.cloned().collect()
    }
    pub fn command_list(&self) -> Vec<SysCommand> {
        let mut commands = self.profile().commands();
        commands.sort_by_key(|c| c.code);
        commands.retain(|c| self.commands.matches(&c.name, c.code));
        commands
    }
    pub fn log_lines(&self) -> Vec<&LogEntry> {
        let wanted = self.log.find.text().trim().to_lowercase();
        let logs = self.session.logs.iter();
        logs.filter(|l| wanted.is_empty() || l.message.to_lowercase().contains(&wanted))
            .collect()
    }
    /// The selected entry of the present table.
    pub fn selected(&self) -> Option<(Space, Entry)> {
        let space = self.view.space()?;
        let i = self.tables[space as usize].selected;
        Some((space, self.entries(space).into_iter().nth(i)?))
    }
    pub fn fits(&self) -> bool {
        self.area.width >= SMALLEST.0 && self.area.height >= SMALLEST.1
    }
    pub fn wide(&self) -> bool {
        self.area.width >= 100
    }
    pub fn inspecting(&self) -> bool {
        self.view.space().is_some() && self.inspector.unwrap_or(self.wide())
    }
    /// The number of rows of the present list on the screen.
    fn page(&self) -> usize {
        let body = self.area.height.saturating_sub(views::other_lines(self)) as usize;
        match self.view {
            View::Log => body.saturating_sub(2),
            _ => body.saturating_sub(3),
        }
    }
    fn rows(&self) -> usize {
        match self.view {
            View::Commands => self.command_list().len(),
            View::Log => self.log_lines().len(),
            View::Connect => self.session.devices.len() + self.settings.recent.len(),
            view => view.space().map_or(0, |s| self.entries(s).len()),
        }
    }
    /// The name of the connected device, if the network scan or an earlier
    /// connection gave one.
    pub fn device_name(&self) -> Option<String> {
        let c = self.session.connection.as_ref()?;
        let endpoint = format!("{}:{}", c.ip, c.port);
        let scanned = self.session.devices.iter().find(|d| d.ip_address == c.ip);
        let name = c
            .device_name
            .clone()
            .or_else(|| scanned.map(|d| d.board_name.clone()))
            .or_else(|| {
                let mut recent = self.settings.recent.iter();
                recent.find(|r| r.address == endpoint)?.name.clone()
            })?;
        Some(clean(name.trim())).filter(|n| !n.is_empty())
    }
    /// What the user must type for a critical command: the name of the device,
    /// or its address if it has no name or one that a keyboard cannot type.
    pub fn typed_name(&self) -> String {
        let name = self.device_name();
        let name = name.filter(|n| n.chars().all(|c| c.is_ascii_graphic() || c == ' '));
        let ip = || self.session.connection.as_ref().map(|c| c.ip.clone());
        name.or_else(ip).unwrap_or_default()
    }
    /// The state of a reading in words, as DSHub shows it. `None` is good.
    pub fn trouble(&self, key: Key, polled: bool) -> Option<(Role, &'static str)> {
        let limit = (self.settings.poll_ms * 3).max(2000) as f64;
        match self.seen.get(&key) {
            None if self.session.connected() => Some((Role::Idle, "Not read yet")),
            None => Some((Role::Idle, "Not connected")),
            Some(_) if !self.session.connected() => Some((Role::Warn, "Old: not connected")),
            Some(r) if !r.valid => Some((Role::Error, "The device refused the read")),
            Some(r) if polled && now_ms() - r.timestamp > limit => {
                Some((Role::Warn, "Old: no new value"))
            }
            Some(_) => None,
        }
    }
    fn save(&mut self) {
        let Some(path) = &self.settings_path else {
            return;
        };
        if let Err(e) = self.settings.save(path) {
            self.session
                .toast(Role::Warn, format!("Settings not saved: {e}"));
        }
    }
    pub fn connect_to(&mut self, address: &str, udp: bool) {
        match self.session.endpoint(address, udp) {
            Ok((host, port)) => {
                let target = Some((format!("{host}:{port}"), udp));
                if self.target != target {
                    // A line must not join the samples of two devices.
                    self.session.histories.clear();
                }
                self.seen.clear();
                self.sent.clear();
                self.sent_commands.clear();
                self.lost = None;
                self.udp = udp;
                self.target = target;
                let usual = self.session.endpoint(&host, udp).map(|e| e.1).ok();
                self.address
                    .set(&host, Some(port).filter(|p| Some(*p) != usual));
                self.address.sent = true;
                self.session.send(Action::Connect(host, port, udp));
            }
            Err(e) => self.session.toast(Role::Error, e),
        }
    }
    fn use_profile(&mut self, i: usize) {
        if i >= self.profiles.len() || i == self.profile {
            return;
        }
        self.profile = i;
        // An address can have a different type in this map.
        self.session.histories.clear();
        self.plots = plot::checked(self.settings.plots.get(&self.profiles[i].id));
        self.plotting = plot::State::default();
        self.dash = dash::State::default();
        for list in self.tables.iter_mut().chain([&mut self.commands]) {
            *list = List::default();
        }
        self.settings.profile = Some(self.profiles[i].id.clone());
        self.save();
        self.check_board();
    }
    /// Whether the Profile is not for the connected device.
    pub fn wrong_board(&self) -> bool {
        let board = self.session.board_type();
        board.is_some_and(|b| !self.profile().suits_board(b))
    }
    fn check_board(&mut self) {
        let Some(board) = self.session.board_type().filter(|_| self.wrong_board()) else {
            return;
        };
        let p = self.profile();
        let text = format!(
            "The Profile {} is not for this device ({}). The addresses can have other meanings. P selects a Profile.",
            clean(&p.name),
            clean(&p.board_type_name(board))
        );
        self.session.toast(Role::Warn, text);
    }

    /// Takes the events of the backend. Returns whether the picture changed.
    pub fn drain(&mut self) -> bool {
        let connected = self.session.connected();
        let profile = &self.profiles[self.profile];
        self.session.drain(profile, &self.prefs);
        for (key, reading) in &self.session.readings {
            self.seen.insert(*key, reading.clone());
        }
        if self.session.connected() {
            self.lost = None;
            if self.epoch != self.session.connection_epoch {
                self.epoch = self.session.connection_epoch;
                self.connected();
            }
        } else if connected && self.session.connection.is_some() {
            self.lost = Some(now_ms());
        }
        if !self.session.controlled() || self.session.connection_epoch != self.epoch {
            // The dialog belongs to a state that is gone.
            if self.dialog.as_ref().is_some_and(Dialog::controls) {
                self.dialog = None;
                self.session
                    .toast(Role::Warn, "Nothing was sent: Control ended");
            }
        }
        self.report_outcomes();
        for (role, text) in self.stream.refresh() {
            self.session.toast(role, text);
        }
        if let Some(Dialog::Stream(start)) = &mut self.dialog {
            start.follow(&self.stream.view);
        }
        self.lists();
        self.calculate(false);
        self.calculate_stream();
        let now = now_ms();
        self.session
            .toasts
            .retain(|t| t.lifetime().is_none_or(|life| now - t.created < life));
        let print = self.fingerprint();
        std::mem::replace(&mut self.print, print) != print
    }
    fn connected(&mut self) {
        if let Some((address, udp)) = self.target.clone() {
            let name = self.device_name();
            self.settings.remember(Recent {
                address,
                udp,
                name,
                profile: Some(self.profile().id.clone()),
                used: now_ms(),
            });
            self.settings.profile = Some(self.profile().id.clone());
            self.save();
        }
        // The user can type a different address at this time.
        let typing = self.address.focus.is_some() && !self.address.sent;
        if self.view == View::Connect && self.dialog.is_none() && !typing {
            self.address.go(None);
            self.view = View::Registers;
        }
        if let Some(text) = self.session.exposure() {
            self.session.toast(Role::Warn, text);
        }
        self.check_board();
    }
    /// Says the result of each write and command one time.
    fn report_outcomes(&mut self) {
        let mut news = vec![];
        let changed = |known: &(String, f64, OutcomeStatus), now: Option<&WriteOutcome>| {
            now.filter(|o| o.sent_at >= known.1 && o.status != known.2)
                .map(|o| (o.status, o.label()))
        };
        for (key, known) in &mut self.sent {
            if let Some((status, label)) = changed(known, self.session.writes.get(key)) {
                known.2 = status;
                news.push(match status {
                    OutcomeStatus::Confirmed => (
                        Role::Ok,
                        format!("{}: the device confirmed the write", known.0),
                    ),
                    OutcomeStatus::Refused => (
                        Role::Error, // A narrow terminal must show the reason.
                        format!("{label}. {}", known.0),
                    ),
                    OutcomeStatus::Unknown => (
                        Role::Warn,
                        format!(
                            "{}: no reply. It is not known if the device has this value",
                            known.0
                        ),
                    ),
                    OutcomeStatus::Sending => continue,
                });
            }
        }
        for (code, known) in &mut self.sent_commands {
            if let Some((status, _)) = changed(known, self.session.commands.get(code)) {
                known.2 = status;
                // The session itself reports a reply.
                if status == OutcomeStatus::Unknown {
                    news.push((
                        Role::Warn,
                        format!(
                            "{}: no reply. It is not known if the device did it",
                            known.0
                        ),
                    ));
                }
            }
        }
        for (role, text) in news {
            self.session.toast(role, text);
        }
    }
    /// Everything that a picture shows and that events can change.
    fn fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let s = &self.session;
        if let Some(c) = &s.connection {
            (&c.ip, c.port, c.connected, c.reconnecting, c.control_state).hash(&mut h);
            self.session.client_limit.hash(&mut h);
            self.lost
                .map(|t| ((now_ms() - t) / 1000.) as u64)
                .hash(&mut h);
        }
        (s.busy, s.scanning, s.devices.len(), s.recording.is_some()).hash(&mut h);
        s.unanswered.is_some().hash(&mut h);
        for t in &s.toasts {
            (&t.text, t.count).hash(&mut h);
        }
        if let Some(r) = &s.recording {
            // The number of samples, each second.
            (r.samples > 0, (now_ms() / 1000.) as u64).hash(&mut h);
        }
        if self.view == View::Plot {
            let made = self.plotting.picture.as_ref();
            made.map(|p| p.made.to_bits()).hash(&mut h);
            for t in &self.plot().traces {
                self.hash_value((t.binding.space, t.binding.address), &mut h);
            }
        }
        if self.view == View::Dashboard {
            self.hash_dashboard(&mut h);
        }
        self.stream.hash(self.view == View::Stream, &mut h);
        if self.view == View::Log {
            (s.logs.len(), s.logs.back().map(|l| l.timestamp.to_bits())).hash(&mut h);
        }
        for o in s.writes.values().chain(s.commands.values()) {
            (o.sent_at.to_bits(), o.status as u8).hash(&mut h);
        }
        if let Some(space) = self.view.space() {
            for e in self.visible(space) {
                self.hash_value((space, e.address), &mut h);
            }
        }
        let watched = self.selected().map(|(s, e)| (s, e.address));
        for key in watched.into_iter().chain(self.dialog_key()) {
            self.hash_value(key, &mut h);
            // The time of the last read, in full seconds.
            let time = self.seen.get(&key).map(|r| (r.timestamp / 1000.) as u64);
            time.hash(&mut h);
        }
        h.finish()
    }
    fn hash_value(&self, key: Key, h: &mut DefaultHasher) {
        self.seen.get(&key).map(|r| (r.value, r.valid)).hash(h);
        self.trouble(key, true).map(|t| t.1).hash(h);
    }
    fn dialog_key(&self) -> Option<Key> {
        match &self.dialog {
            Some(
                Dialog::Write { binding, .. }
                | Dialog::Set { binding, .. }
                | Dialog::Options { binding, .. },
            ) => Some((binding.space, binding.address)),
            _ => None,
        }
    }
    /// The entries of a table that are on the screen.
    pub fn visible(&self, space: Space) -> Vec<Entry> {
        let list = &self.tables[space as usize];
        let entries = self.entries(space).into_iter();
        entries.skip(list.top).take(self.page()).collect()
    }
    /// Keeps the selection in the lists and asks for the values that the
    /// present view shows. Hidden views keep their values only for a recording.
    pub fn update(&mut self) {
        self.lists();
        self.calculate(true);
        self.calculate_stream();
    }
    fn lists(&mut self) {
        let (rows, page) = (self.rows(), self.page());
        if self.view == View::Log && self.follow {
            self.log.selected = usize::MAX;
        }
        self.list().fit(rows, page);
        self.session.begin_pass();
        let ms = self.settings.poll_ms;
        if let Some(space) = self.view.space() {
            if self.auto[space as usize] {
                for e in self.visible(space) {
                    let binding = Binding::new(space, &e);
                    self.session
                        .interest(&binding, &self.profiles[self.profile], ms);
                }
                if let Some((space, e)) = self.selected().filter(|_| self.inspecting()) {
                    self.session.want_history(&Binding::new(space, &e));
                }
            }
        }
        self.dashboard();
        let window = match self.view {
            View::Dashboard => "dashboard".to_string(),
            view => view
                .space()
                .map_or("none".into(), |s| format!("{}", s as usize)),
        };
        self.session.end_pass(&window);
        if self.session.recording.is_none() {
            self.session.retain_windows(|w| w == window);
        }
        // All plots, also hidden ones, so that they have no gap.
        self.session.begin_pass();
        let profile = &self.profiles[self.profile];
        for trace in self.plots.iter().flat_map(|p| &p.traces) {
            if plot::usable(trace, profile) {
                let ms = self.settings.plot_ms;
                self.session.interest(&trace.binding, profile, ms);
                self.session.want_history(&trace.binding);
            }
        }
        self.session.end_pass("plots");
        let now = now_ms() / 1000.;
        let trends = self.dash.sheet.items.iter().map(|i| &i.widget);
        let trends = trends.filter(|w| w.kind == WidgetKind::MiniPlot);
        let longest = trends.map(|w| w.time_span + 10.).fold(0., f64::max);
        self.session.keep_seconds =
            plot::keep_seconds(&self.plots, self.plotting.paused, now).max(longest.min(7200.));
        self.session.sync();
    }

    // ── The Dashboard view ───────────────────────────────────────────────────

    /// The rows of the sheet on the screen. One row has the name.
    fn dash_page(&self) -> usize {
        let other = views::other_lines(self) + 1;
        self.area.height.saturating_sub(other).max(1).into()
    }
    /// Makes the cards again if necessary, and asks for all their values. The
    /// values below the screen are read also, so a trend has no gap.
    fn dashboard(&mut self) {
        if self.view != View::Dashboard {
            // On the next visit, Enter must do nothing.
            self.dash.selected = None;
            return;
        }
        let key = (self.profile, self.dash.dashboard, self.area.width);
        if self.dash.sheet.key != Some(key) {
            self.dash.sheet = Sheet::new(key, &self.profiles[self.profile]);
            self.show_control();
        }
        let page = self.dash_page();
        let last = self.dash.sheet.height.saturating_sub(page);
        self.dash.top = self.dash.top.min(last);
        self.hide_control();
        let profile = &self.profiles[self.profile];
        for item in &self.dash.sheet.items {
            let w = &item.widget;
            for b in w.binding.iter().chain(&w.rows) {
                let plot = w.kind == WidgetKind::MiniPlot;
                let ms = if plot {
                    w.poll_ms
                } else {
                    self.settings.poll_ms
                };
                self.session.interest(b, profile, ms);
                if plot && b.matches(profile) {
                    self.session.want_history(b);
                }
            }
        }
    }
    fn control_place(&self) -> Option<dash::Place> {
        let i = self.dash.selected?;
        Some(self.dash.sheet.controls.get(i)?.place)
    }
    /// Scrolls to the selected control, and to the title of its card.
    fn show_control(&mut self) {
        let Some(place) = self.control_place() else {
            return;
        };
        let page = self.dash_page();
        let top = &mut self.dash.top;
        *top = (*top)
            .min(place.y.saturating_sub(1))
            .max((place.y + 2).saturating_sub(page));
    }
    /// A control that the user cannot see must not operate.
    fn hide_control(&mut self) {
        let shown = self.dash.top..self.dash.top + self.dash_page();
        if self.control_place().is_none_or(|p| !shown.contains(&p.y)) {
            self.dash.selected = None;
        }
    }
    fn hash_dashboard(&self, h: &mut DefaultHasher) {
        let shown = self.dash.top..self.dash.top + self.dash_page();
        for item in &self.dash.sheet.items {
            let (w, place) = (&item.widget, item.place);
            if place.y >= shown.end || place.y + usize::from(place.height) <= shown.start {
                continue;
            }
            for b in w.binding.iter().chain(&w.rows) {
                self.hash_value((b.space, b.address), h);
                if w.kind == WidgetKind::MiniPlot {
                    let end = views::dashboard::mini_end(self, w, b, place.width);
                    end.map(f64::to_bits).hash(h);
                }
            }
        }
    }
    /// The keys of the Dashboard view. Returns whether the key has a function.
    fn dash_key(&mut self, code: KeyCode) -> bool {
        let page = self.dash_page();
        let to = match code {
            KeyCode::Up => Move::Up,
            KeyCode::Down => Move::Down,
            KeyCode::Left => Move::Left,
            KeyCode::Right => Move::Right,
            KeyCode::Char('n' | 'N') => {
                let count = self.profile().dashboards.len().max(1);
                self.dash = dash::State {
                    dashboard: (self.dash.dashboard + 1) % count,
                    ..Default::default()
                };
                return true;
            }
            _ => {
                let top = &mut self.dash.top;
                *top = match code {
                    KeyCode::PageUp => top.saturating_sub(page),
                    KeyCode::PageDown => *top + page,
                    KeyCode::Home => 0,
                    KeyCode::End => usize::MAX / 2,
                    _ => return false,
                };
                return true;
            }
        };
        let sheet = &self.dash.sheet;
        let next = match self.dash.selected {
            Some(from) => sheet.step(from, to),
            None => {
                let shown = self.dash.top..self.dash.top + page;
                sheet
                    .controls
                    .iter()
                    .position(|c| shown.contains(&c.place.y))
            }
        };
        match (next, to) {
            (Some(i), _) => {
                self.dash.selected = Some(i);
                self.show_control();
            }
            // No control there: the rest of the sheet comes into view.
            (None, Move::Up) => self.dash.top = self.dash.top.saturating_sub(1),
            (None, Move::Down) => self.dash.top += 1,
            _ => {}
        }
        true
    }
    /// The option that agrees with the value of a dashboard list. The options
    /// name raw values, or the value of some bits.
    pub fn option_of(&self, w: &Widget, e: &Entry, raw: Option<i32>) -> Option<usize> {
        let value = match w.bit_mask {
            0 => e.decode(raw?),
            mask => f64::from(bit_field(raw?, mask)),
        };
        let mut options = w.options.iter();
        options.position(|o| o.value.trim().parse::<f64>().ok() == Some(value))
    }
    /// Enter on the selected control of a dashboard.
    fn use_control(&mut self) {
        let sheet = &self.dash.sheet;
        let control = self.dash.selected.and_then(|i| sheet.controls.get(i));
        let Some((w, part)) = control.map(|c| (sheet.items[c.item].widget.clone(), c.part)) else {
            let text = "Select a control with the arrow keys first";
            return self.session.toast(Role::Info, text);
        };
        if let Some(text) = self.blocked() {
            return self.session.toast(Role::Warn, text);
        }
        let sending =
            |o: Option<&WriteOutcome>| o.is_some_and(|o| o.status == OutcomeStatus::Sending);
        if w.kind == WidgetKind::DirectionalControl {
            // A held key: no new step before the reply to the last one.
            let mut all = w.directions.iter();
            if all.any(|d| sending(self.session.commands.get(&d.command))) {
                return;
            }
            if let Some(d) = w.directions.get(part) {
                self.press_command(d.command, &w.value, w.confirm);
            }
            return;
        }
        if let (WidgetKind::Button, Some(code)) = (w.kind, w.command) {
            if !sending(self.session.commands.get(&code)) {
                self.press_command(code, &w.value, w.confirm);
            }
            return;
        }
        let binding = match w.kind {
            WidgetKind::DataTable => w.rows.get(part),
            _ => w.binding.as_ref(),
        };
        let Some(binding) = binding.cloned() else {
            return;
        };
        let profile = self.profile();
        let entry = profile.entry_at(binding.space, binding.address);
        let Some(entry) = entry.filter(|_| binding.matches(profile)) else {
            let text = format!(
                "{} needs review: the map has a different entry. Correct the dashboard in DSHub",
                clean(&binding.name)
            );
            return self.session.toast(Role::Warn, text);
        };
        if !entry.writable || binding.space == Space::SysRegister {
            let text = format!("{} is read-only", clean(&entry.name));
            return self.session.toast(Role::Warn, text);
        }
        let format = w.row_styles.get(&binding.name).map(|s| s.format);
        let format = format.filter(|_| w.kind == WidgetKind::DataTable);
        let meta = profile.metadata(binding.space, &entry.name);
        let format = views::dashboard::format_of(format.unwrap_or(w.format), meta);
        let key = (binding.space, binding.address);
        match w.kind {
            WidgetKind::Button if w.confirm => {
                self.dialog = Some(Dialog::Set {
                    binding,
                    text: w.value,
                    format,
                    send: false,
                    error: None,
                });
            }
            WidgetKind::Button => {
                if !sending(self.session.writes.get(&key)) {
                    if let Err(e) = self.write(&binding, &w.value, format) {
                        self.session.toast(Role::Warn, e);
                    }
                }
            }
            WidgetKind::Dropdown => {
                let selected = self.present_option(&w, &binding);
                self.dialog = Some(Dialog::Options {
                    widget: Box::new(w),
                    binding,
                    selected,
                    error: None,
                });
            }
            _ => {
                self.dialog = Some(Dialog::Write {
                    binding,
                    field: Field::default(),
                    format,
                    error: None,
                });
            }
        }
    }
    /// A button that sends a command. A critical command always has a dialog.
    fn press_command(&mut self, code: u16, value: &str, confirm: bool) {
        let command = self.profile().command(code).unwrap_or(unnamed(code));
        if confirm || command.critical {
            let mut dialog = Dialog::command(command);
            if let Dialog::Command { value: field, .. } = &mut dialog {
                *field = Field::new(value.trim());
            }
            self.dialog = Some(dialog);
        } else if let Err(e) = self.command(&command, value.trim()) {
            self.session.toast(Role::Warn, e);
        }
    }
    /// Whether the last reading is newer than the result of the last write.
    /// An older one can show a value that the device does not have now.
    fn shows_last_write(&self, key: Key) -> bool {
        let Some(o) = self.session.writes.get(&key) else {
            return true;
        };
        let from = match o.status {
            OutcomeStatus::Sending => return false,
            OutcomeStatus::Confirmed => o.acked_at.unwrap_or(o.sent_at),
            OutcomeStatus::Refused => o.sent_at,
            // The write had this time to arrive. The session then gives up.
            OutcomeStatus::Unknown => o.sent_at + 5000.,
        };
        let reading = self.session.readings.get(&key);
        reading.is_some_and(|r| r.valid && r.timestamp >= from)
    }
    /// The option that the device has now, if a reading shows it.
    pub fn present_option(&self, w: &Widget, binding: &Binding) -> Option<usize> {
        let key = (binding.space, binding.address);
        let reading = self.session.readings.get(&key).filter(|r| r.valid);
        let reading = reading.filter(|_| self.shows_last_write(key))?;
        let entry = self.profile().entry_at(binding.space, binding.address)?;
        self.option_of(w, &entry, Some(reading.value))
    }
    /// Writes an option of a dashboard list.
    fn choose(&mut self, w: &Widget, binding: &Binding, option: usize) -> Result<(), String> {
        let option = w.options.get(option).ok_or("Select an option")?;
        let entry = self.bound(binding)?;
        let key = (binding.space, binding.address);
        if !self.shows_last_write(key) {
            return Err("Wait until the device shows the last write".into());
        }
        let raw = if w.bit_mask == 0 {
            entry.encode(&option.value)?
        } else {
            // The other bits come from the last reading.
            let reading = self.session.readings.get(&key).filter(|r| r.valid);
            let reading = reading.ok_or("Wait for the first reading of this value")?;
            let bits = option.value.trim().parse::<u32>().ok();
            let raw = bits.and_then(|v| with_bit_field(reading.value, w.bit_mask, v));
            raw.ok_or("This option does not fit in its bits")?
        };
        self.write_raw(binding, &entry, raw, &option.label)
    }

    // ── The Plot view ────────────────────────────────────────────────────────

    /// The plot on the screen.
    pub fn plot(&self) -> &Plot {
        &self.plots[self.plotting.plot]
    }
    /// The numbers of the plots that have this value.
    pub fn plots_with(&self, binding: &Binding) -> Vec<String> {
        let has = |p: &Plot| p.traces.iter().any(|t| t.binding == *binding);
        let plots = self.plots.iter().enumerate().filter(|(_, p)| has(p));
        plots.map(|(i, _)| (i + 1).to_string()).collect()
    }
    /// The right side of the picture, in seconds.
    fn plot_end(&self, count: usize) -> f64 {
        if let Some(end) = self.plotting.paused {
            return end;
        }
        let now = now_ms() / 1000.;
        // With no connection, the plot stops at its last sample.
        let end = if self.session.connection.is_some() {
            now
        } else {
            let keys = self.plot().traces.iter();
            let keys = keys.map(|t| (t.binding.space, t.binding.address));
            let last = keys.filter_map(|k| Some(self.session.histories.get(&k)?.back()?[0]));
            last.reduce(f64::max).unwrap_or(now)
        };
        plot::live_end(end, self.plot().span, count)
    }
    /// Calculates the picture of the plot: always after a key; else when the
    /// time moves by one column, and each second.
    fn calculate(&mut self, always: bool) {
        if self.view != View::Plot || !self.fits() {
            self.plotting.picture = None;
            return;
        }
        let height = self.area.height - views::other_lines(self);
        let body = Rect::new(0, 0, self.area.width, height);
        let shown = self.plot();
        let (columns, rows) = views::plot::cells(body, shown.traces.len());
        let count = columns * Canvas::dots(self.ascii).0;
        let end = self.plot_end(count);
        let now = now_ms() / 1000.;
        if let Some(old) = self.plotting.picture.as_ref().filter(|_| !always) {
            let same = old.end == end && old.count == count;
            if same && (self.plotting.paused.is_some() || now - old.made < 1.) {
                return;
            }
        }
        let start = end - shown.span;
        let profile = self.profile();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let lines = shown.traces.iter().map(|t| {
            let key = (t.binding.space, t.binding.address);
            let points = self.session.histories.get(&key);
            let points = points.filter(|_| plot::usable(t, profile));
            let Some(points) = points else {
                return (vec![], None);
            };
            let meta = profile.metadata(t.binding.space, &t.binding.name);
            let value = |v| plot::engineering(v, meta);
            let (mut line, stats) = plot::columns(points, start, end, count, value);
            if t.hidden {
                line.clear();
            }
            for c in &line {
                let (a, b) = (c.low * t.scale, c.high * t.scale);
                (low, high) = (low.min(a.min(b)), high.max(a.max(b)));
            }
            (line, stats)
        });
        let lines: Vec<_> = lines.collect();
        let numbers = (rows / 3).clamp(2, 10);
        let axis = match shown.range {
            Some(range) => Axis::typed(range, numbers),
            None if low <= high => Axis::automatic(low, high, numbers),
            None => Axis::typed([0., 1.], numbers),
        };
        self.plotting.picture = Some(Picture {
            start,
            end,
            made: now,
            count,
            axis,
            lines,
        });
    }
    /// Keeps the plots in the settings.
    fn save_plots(&mut self) {
        let id = self.profile().id.clone();
        if self.plots.iter().all(|p| *p == Plot::default()) {
            self.settings.plots.remove(&id);
        } else {
            self.settings.plots.insert(id, self.plots.clone());
        }
        self.save();
    }
    /// Adds the selected value to the plot, or removes it.
    fn toggle_trace(&mut self) {
        let Some((space, e)) = self.selected() else {
            return;
        };
        let i = self.plotting.plot;
        let (role, text) = match self.plots[i].toggle(Binding::new(space, &e)) {
            Some(true) => (Role::Ok, format!("added to Plot {}. 5 shows it", i + 1)),
            Some(false) => (Role::Info, format!("removed from Plot {}", i + 1)),
            None => (
                Role::Warn,
                format!(
                    "Plot {} has {} traces, and more are not possible",
                    i + 1,
                    plot::TRACES
                ),
            ),
        };
        self.session
            .toast(role, format!("{}: {text}", clean(&e.name)));
        self.save_plots();
    }
    /// The keys of the Plot view. Returns whether the key has a function.
    fn plot_key(&mut self, code: KeyCode) -> bool {
        let i = self.plotting.plot;
        let span = self.plot().span;
        let picture = self.plotting.picture.as_ref();
        let now = now_ms() / 1000.;
        let end = picture.map_or(now, |p| p.end);
        // One character of the picture.
        let step = picture.map_or(1., |p| {
            span * Canvas::dots(self.ascii).0 as f64 / p.count.max(1) as f64
        });
        let KeyCode::Char(c) = code else {
            let side = match code {
                KeyCode::Left => -1.,
                KeyCode::Right => 1.,
                KeyCode::End => {
                    self.plotting.paused = None;
                    self.plotting.cursors = None;
                    return true;
                }
                _ => return false,
            };
            if let Some((times, active)) = &mut self.plotting.cursors {
                let time = &mut times[*active];
                *time = (*time + side * step).clamp(end - span, end - step / 2.);
            } else {
                let end = end + side * span / 10.;
                // Back at the present time, the plot is live again.
                self.plotting.paused = Some(end).filter(|end| *end < now);
            }
            return true;
        };
        match c.to_ascii_lowercase() {
            ' ' => {
                self.plotting.paused = match self.plotting.paused {
                    Some(_) => None,
                    None => Some(end),
                };
                self.plotting.cursors = None;
            }
            '+' | '-' => {
                self.plots[i].zoom(c == '-');
                self.plotting.cursors = None;
                self.save_plots();
            }
            'm' => {
                self.plotting.cursors = match self.plotting.cursors {
                    None => {
                        // The picture must not move below the cursors.
                        self.plotting.paused = Some(end);
                        Some(([end - span * 0.75, end - span * 0.25], 0))
                    }
                    Some((times, 0)) => Some((times, 1)),
                    Some(_) => None,
                };
            }
            'n' => {
                // The plots with traces, and the first empty one.
                let empty = self.plots.iter().position(|p| p.traces.is_empty());
                let wanted = |i: &usize| !self.plots[*i].traces.is_empty() || Some(*i) == empty;
                let next = (1..=plot::PLOTS).map(|n| (i + n) % plot::PLOTS);
                self.plotting = plot::State {
                    plot: next.into_iter().find(wanted).unwrap_or(i),
                    ..Default::default()
                };
            }
            'y' => {
                let range = self.plot().range;
                let text =
                    |i: usize| Field::new(&range.map_or_else(String::new, |r| format_number(r[i])));
                self.dialog = Some(Dialog::Range {
                    low: text(0),
                    high: text(1),
                    second: false,
                    error: None,
                });
            }
            'e' => self.dialog = Some(Dialog::Traces { selected: 0 }),
            _ => return false,
        }
        true
    }
    fn traces_key(&mut self, selected: &mut usize, code: KeyCode) {
        let traces = &mut self.plots[self.plotting.plot].traces;
        let last = traces.len().saturating_sub(1);
        match code {
            KeyCode::Up => *selected = selected.saturating_sub(1),
            KeyCode::Down => *selected = (*selected + 1).min(last),
            KeyCode::Char('+' | '-') => {
                self.settings.change_plot(code == KeyCode::Char('+'));
                self.save();
            }
            _ => {
                let Some(trace) = traces.get_mut(*selected) else {
                    return;
                };
                match code {
                    KeyCode::Char(' ') => trace.hidden = !trace.hidden,
                    KeyCode::Left => trace.scale = (trace.scale / 10.).max(1e-6),
                    KeyCode::Right => trace.scale = (trace.scale * 10.).min(1e6),
                    KeyCode::Char('x' | 'X') | KeyCode::Delete => {
                        traces.remove(*selected);
                        *selected = (*selected).min(last.saturating_sub(1));
                    }
                    _ => return,
                }
                self.save_plots();
            }
        }
    }
    fn set_range(&mut self, low: &str, high: &str) -> Result<(), String> {
        let number = |text: &str| -> Result<Option<f64>, String> {
            let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            if text.is_empty() {
                return Ok(None);
            }
            let v = text.parse::<f64>().ok().filter(|v| v.is_finite());
            v.map(Some).ok_or(format!("{text} is not a number"))
        };
        let range = match (number(low)?, number(high)?) {
            (None, None) => None,
            (Some(a), Some(b)) if a < b => Some([a, b]),
            (Some(_), Some(_)) => {
                return Err("The highest value must be more than the lowest".into())
            }
            _ => return Err("Type the two values, or none for the automatic range".into()),
        };
        self.plots[self.plotting.plot].range = range;
        self.save_plots();
        Ok(())
    }

    // ── The Stream view ──────────────────────────────────────────────────────

    /// The rows for the plots of the stream.
    fn stream_page(&self) -> usize {
        let height = self.area.height.saturating_sub(views::other_lines(self));
        views::stream::page(self, height)
    }
    fn calculate_stream(&mut self) {
        if self.view != View::Stream || !self.fits() {
            self.stream.picture = None;
            return;
        }
        let size = stream::Size {
            cells: views::stream::cells(self.area.width),
            wide: Canvas::dots(self.ascii).0,
        };
        let profile = &self.profiles[self.profile];
        self.stream.calculate(&self.settings.stream, profile, size);
        let page = self.stream_page();
        let last = self.stream.picture.as_ref().map_or(0, |p| {
            let rows = views::stream::rows(p, self.area.width, page);
            rows.total.saturating_sub(page)
        });
        self.stream.top = self.stream.top.min(last);
    }
    /// What a key can change in the picture of the stream.
    fn stream_key_state(&self) -> impl PartialEq {
        let s = &self.settings.stream;
        (self.stream.paused, s.span.to_bits(), s.hidden.clone())
    }
    /// The keys of the Stream view. Returns whether the key has a function.
    fn stream_key(&mut self, code: KeyCode) -> bool {
        let span = self.settings.stream.span;
        let page = self.stream_page();
        let live = &mut self.stream;
        match code {
            KeyCode::Left => live.go(-1., span),
            KeyCode::Right => live.go(1., span),
            KeyCode::End => live.paused = None,
            KeyCode::Up => live.top = live.top.saturating_sub(1),
            // The next calculation has the last row.
            KeyCode::Down => live.top += 1,
            KeyCode::PageUp => live.top = live.top.saturating_sub(page),
            KeyCode::PageDown => live.top += page,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                ' ' if live.paused.is_some() => live.paused = None,
                ' ' => live.go(0., span),
                '+' | '-' => {
                    stream::zoom(&mut self.settings.stream, c == '-');
                    self.save();
                }
                's' if live.active() => live.stop(),
                's' => self.ask_stream(),
                'x' if live.picture.is_some() => {
                    self.dialog = Some(Dialog::Channels { selected: 0 })
                }
                'x' => self
                    .session
                    .toast(Role::Info, "There is no data. S starts a stream"),
                'f' if live.records() => live.stop_record(),
                'f' if live.active() => self.dialog = Some(Dialog::RecordStream { csv: false }),
                'f' => self
                    .session
                    .toast(Role::Info, "There is no stream. S starts it"),
                _ => return false,
            },
            _ => return false,
        }
        true
    }
    /// Opens the start dialog, and asks the device for its channels.
    fn ask_stream(&mut self) {
        let mut start = Box::new(Start::new(&self.settings.stream));
        if self.stream_address(&start).is_ok() {
            self.describe(&mut start);
        }
        self.dialog = Some(Dialog::Stream(start));
    }
    pub fn stream_address(&self, start: &Start) -> Result<std::net::SocketAddr, String> {
        let device = self.session.connection.as_ref().map(|c| c.ip.as_str());
        stream_view::address(start.address.text(), device, self.session.ports.stream)
    }
    fn describe(&mut self, start: &mut Start) {
        match self.stream_address(start) {
            Ok(address) => {
                let notify = self.notify.clone();
                let runtime = self.session._runtime.handle();
                self.stream.describe(address, runtime, move || notify());
                start.asked = Some(address);
                start.error = None;
            }
            Err(e) => start.error = Some(e),
        }
    }
    /// Enter in the start dialog: first the channels of the device, then the
    /// stream. Returns whether the stream starts.
    fn start_stream(&mut self, start: &mut Start) -> bool {
        let address = match self.stream_address(start) {
            Ok(address) => address,
            Err(e) => {
                start.error = Some(e);
                return false;
            }
        };
        let view = &self.stream.view;
        let Some(descriptor) = start
            .descriptor(view)
            .filter(|_| start.asked == Some(address))
        else {
            // A held Enter key must not ask again and again.
            if start.asked != Some(address) || view.problem.is_some() {
                self.describe(start);
            }
            return false;
        };
        let request = start.settings(&self.settings.stream).and_then(|s| {
            let request = stream_view::request(&s, address, Some(descriptor))?;
            Ok((s, request))
        });
        match request {
            Ok((settings, request)) => {
                self.settings.stream = settings;
                self.save();
                self.stream.start(request);
                true
            }
            Err(e) => {
                start.error = Some(e);
                false
            }
        }
    }
    /// A key in the start dialog. Returns whether the dialog stays.
    fn start_key(&mut self, start: &mut Start, key: KeyEvent) -> bool {
        let count = start
            .descriptor(&self.stream.view)
            .map_or(0, |d| d.channels.len());
        let before = start.row;
        match key.code {
            KeyCode::Enter => return !self.start_stream(start),
            KeyCode::Tab | KeyCode::Down => start.row = start.row.step(false),
            KeyCode::BackTab | KeyCode::Up => start.row = start.row.step(true),
            code => match (start.row, code) {
                (Row::Source, KeyCode::Left | KeyCode::Right) => {
                    start.next_source(&self.stream.view, code == KeyCode::Left)
                }
                (Row::Samples, KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')) => {
                    start.mean = !start.mean
                }
                (Row::Channels, _) if count > 0 => match code {
                    KeyCode::Left => start.channel = (start.channel + count - 1) % count,
                    KeyCode::Right => start.channel = (start.channel + 1) % count,
                    KeyCode::Char(' ') => start.skip ^= 1 << start.channel.min(31),
                    KeyCode::Char('a' | 'A') => {
                        start.skip = if start.skip == 0 { u32::MAX } else { 0 }
                    }
                    _ => {}
                },
                _ => {
                    if start.field().is_some_and(|f| f.key(key)) {
                        start.error = None;
                    }
                }
            },
        }
        // A new address is complete when the user goes to the next line.
        let new = before == Row::Address && start.row != before;
        if new && self.stream_address(start).ok() != start.asked {
            self.describe(start);
        }
        true
    }
    fn channels_key(&mut self, selected: &mut usize, code: KeyCode) {
        let channels = self.stream.channels();
        *selected = match code {
            KeyCode::Up => selected.saturating_sub(1),
            KeyCode::Down => *selected + 1,
            _ => *selected,
        }
        .min(channels.len().saturating_sub(1));
        let hidden = &mut self.settings.stream.hidden;
        match (code, channels.get(*selected)) {
            (KeyCode::Char(' '), Some(name)) => {
                if !hidden.remove(name) {
                    hidden.insert(name.clone());
                }
            }
            (KeyCode::Char('a' | 'A'), _) => {
                if channels.iter().any(|c| hidden.contains(c)) {
                    hidden.retain(|c| !channels.contains(c));
                } else {
                    hidden.extend(channels);
                }
            }
            _ => return,
        }
        self.save();
    }

    /// The time until the picture can change without an event.
    pub fn wake(&self) -> Option<Duration> {
        let now = now_ms();
        let toasts = self.session.toasts.iter();
        let toast = toasts
            .filter_map(|t| t.lifetime().map(|life| (t.created + life - now).max(10.)))
            .fold(f64::MAX, f64::min);
        let mut ms = toast;
        if self.session.awaiting_outcome() {
            ms = ms.min(500.);
        }
        if self.lost.is_some() {
            ms = ms.min(1000.);
        }
        (ms < f64::MAX).then(|| Duration::from_secs_f64(ms / 1000.))
    }

    pub fn paste(&mut self, text: &str) {
        if !self.fits() {
            return;
        }
        if let Some(dialog) = &mut self.dialog {
            if let Some(field) = dialog.field() {
                field.paste(text);
            }
        } else if self.addressing() {
            self.address.paste(text);
        } else if self.list().finding {
            self.list().find.paste(text);
            self.update();
        } else {
            self.session.toast(
                Role::Info,
                "The pasted text was not used: no text field is open",
            );
        }
    }
    pub fn key(&mut self, key: KeyEvent) {
        // The letter of a key command can be small or capital. A text field gets
        // the key as it is.
        let letter = match key.code {
            KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
            _ => None,
        };
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && letter == Some('c') {
            return self.quit();
        }
        let before = (self.view, self.plots.clone(), self.plotting.paused);
        let stream = self.stream_key_state();
        let top = self.stream.top;
        if !self.fits() {
            // Nothing that the user cannot see must operate.
            if letter == Some('q') && self.dialog.is_none() {
                self.quit();
            }
            return;
        }
        if self.dialog.is_some() {
            self.dialog_key_press(key);
        } else if self.addressing() {
            self.address_key(key);
        } else if self.list().finding {
            self.find_key(key);
        } else if !control {
            self.view_key(key);
        }
        self.lists();
        // A live plot moves with the time, not with a key: the reaction to the
        // key then has only its own cells.
        let same = before == (self.view, self.plots.clone(), self.plotting.paused);
        if !same || self.plotting.picture.is_none() {
            self.calculate(true);
        }
        let same = stream == self.stream_key_state() && top == self.stream.top;
        if !same || self.stream.picture.is_none() {
            self.calculate_stream();
        }
    }
    fn quit(&mut self) {
        // The second Ctrl+C does not ask.
        let records = self.session.recording.is_some() || self.stream.records();
        if !records || self.dialog == Some(Dialog::Quit) {
            self.end = Some(End::User);
        } else {
            self.dialog = Some(Dialog::Quit);
        }
    }
    fn find_key(&mut self, key: KeyEvent) {
        let page = self.page();
        let list = self.list();
        match key.code {
            KeyCode::Enter => list.finding = false,
            KeyCode::Esc => {
                list.finding = false;
                list.find.clear();
            }
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                list.step(key.code, page);
            }
            _ => {
                if list.find.key(key) {
                    list.selected = 0;
                }
            }
        }
    }
    /// Whether the address box gets the keys.
    pub fn addressing(&self) -> bool {
        self.view == View::Connect && self.address.focus.is_some()
    }
    fn address_key(&mut self, key: KeyEvent) {
        match self.address.key(key) {
            Ask::Nothing => {}
            Ask::Transport => self.udp = !self.udp,
            Ask::Connect => match self.address.address() {
                Ok(address) => {
                    // A held Enter key does not start the connection again.
                    let target = self.session.endpoint(&address, self.udp).ok();
                    let target = target.map(|(host, port)| (format!("{host}:{port}"), self.udp));
                    if self.session.busy && target == self.target {
                        self.address.sent = true;
                    } else {
                        self.connect_to(&address, self.udp);
                    }
                }
                Err(e) => self.address.error = Some(e),
            },
        }
    }
    fn view_key(&mut self, key: KeyEvent) {
        if self.view == View::Connect && key.code == KeyCode::Up && self.connect.selected == 0 {
            return self.address.go(Some(Part::Host));
        }
        if self.view == View::Plot && self.plot_key(key.code) {
            return;
        }
        if self.view == View::Dashboard && self.dash_key(key.code) {
            return;
        }
        if self.view == View::Stream && self.stream_key(key.code) {
            return;
        }
        let page = self.page();
        if self.list().step(key.code, page) {
            if self.view == View::Log {
                let last = self.log_lines().len().saturating_sub(1);
                self.follow = key.code == KeyCode::End || self.log.selected >= last;
            }
            return;
        }
        let KeyCode::Char(c) = key.code else {
            return match key.code {
                KeyCode::F(1) => self.dialog = Some(Dialog::Help { top: 0 }),
                KeyCode::Enter => self.enter(),
                KeyCode::Tab | KeyCode::BackTab => self.next_view(key.code == KeyCode::Tab),
                KeyCode::Esc => self.escape(),
                _ => {}
            };
        };
        if let Some((_, view, ..)) = View::TABS.iter().find(|t| t.0 == c) {
            self.view = *view;
            return;
        }
        match c.to_ascii_lowercase() {
            '?' => self.dialog = Some(Dialog::Help { top: 0 }),
            'q' => self.quit(),
            'c' => self.ask_control(),
            'd' => {
                self.view = View::Connect;
                // With nothing to select, the address box has the keys.
                let empty = self.rows() == 0;
                self.address.go(empty.then_some(Part::Host));
            }
            'p' => {
                self.dialog = Some(Dialog::Profiles {
                    selected: self.profile,
                })
            }
            'r' => self.record(),
            '/' if !self.view.no_filter() => self.list().finding = true,
            c => match self.view {
                View::Connect => self.connect_key(c),
                View::Log | View::Commands | View::Plot | View::Dashboard | View::Stream => {}
                _ => self.table_key(c),
            },
        }
    }
    fn next_view(&mut self, forward: bool) {
        let n = View::TABS.len();
        let i = View::TABS.iter().position(|t| t.1 == self.view);
        let i = match i {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        };
        self.view = View::TABS[i].1;
    }
    /// Esc removes one thing: the filter, the selected control, or the message.
    fn escape(&mut self) {
        if !self.list().find.text().is_empty() {
            self.list().find.clear();
        } else if self.dash.selected.is_some() {
            self.dash.selected = None;
        } else {
            self.session.toasts.pop();
        }
    }
    fn record(&mut self) {
        // A test must not write in the data folder of the user.
        if cfg!(test) {
            return;
        }
        self.session.toggle_recording();
        if self.session.recording.is_some() {
            self.session.toast(
                Role::Info,
                "Recording started. It keeps each value that is read automatically",
            );
        }
    }
    fn connect_key(&mut self, c: char) {
        match c {
            't' => self.udp = !self.udp,
            's' => self.session.scan(),
            'a' => {
                let networks = self.session.unanswered.clone().unwrap_or_default();
                if !networks.is_empty() {
                    self.dialog = Some(Dialog::Scan {
                        networks,
                        selected: 0,
                    });
                }
            }
            'o' => {
                let p = self.settings.ports;
                self.dialog = Some(Dialog::Ports {
                    fields: [p.tcp, p.udp, p.stream].map(|port| Field::new(&port.to_string())),
                    selected: 0,
                    error: None,
                })
            }
            'i' => self.address.go(Some(Part::Host)),
            'x' if self.session.connection.is_some() || self.session.busy => {
                self.lost = None;
                self.session.send(Action::Disconnect);
            }
            _ => {}
        }
    }
    fn table_key(&mut self, c: char) {
        let Some(space) = self.view.space() else {
            return;
        };
        match c {
            'i' => self.inspector = Some(!self.inspecting()),
            'g' => self.toggle_trace(),
            'a' => self.auto[space as usize] ^= true,
            '+' | '-' => {
                self.settings.change_poll(c == '+');
                self.save();
            }
            'f' => {
                self.format = match self.format {
                    DisplayFormat::Native => DisplayFormat::Decimal,
                    DisplayFormat::Decimal => DisplayFormat::Hexadecimal,
                    DisplayFormat::Hexadecimal => DisplayFormat::Binary,
                    DisplayFormat::Binary => DisplayFormat::Native,
                }
            }
            ' ' => match self.selected() {
                Some((space, e)) if self.session.connected() => self.session.read(space, &e),
                Some(_) => self.session.toast(Role::Warn, "Connect to a device first"),
                None => {}
            },
            _ => {}
        }
    }
    /// Why a write or a command is not possible now.
    fn blocked(&self) -> Option<&'static str> {
        if self.session.read_only {
            Some("Read-only mode: Control, writes and commands are not possible")
        } else if !self.session.connected() {
            Some("Connect to a device first")
        } else if !self.session.controlled() {
            Some("Take Control first: C")
        } else {
            None
        }
    }
    fn ask_control(&mut self) {
        match self.blocked() {
            Some(text) if !text.starts_with("Take") => self.session.toast(Role::Warn, text),
            _ => {
                let own = self.session.controlled();
                self.dialog = Some(Dialog::Control {
                    owner: self.session.control_owner(),
                    own,
                    release: own,
                });
            }
        }
    }
    fn enter(&mut self) {
        match self.view {
            View::Connect => {
                let i = self.connect.selected;
                let devices = self.session.devices.len();
                if let Some(d) = self.session.devices.get(i) {
                    let address = d.ip_address.clone();
                    self.connect_to(&address, self.udp);
                } else if let Some(r) = self.settings.recent.get(i.wrapping_sub(devices)).cloned() {
                    let same = |p: &Profile| Some(&p.id) == r.profile.as_ref();
                    if let Some(i) = self.profiles.iter().position(same) {
                        self.use_profile(i);
                    }
                    self.connect_to(&r.address, r.udp);
                }
            }
            View::Commands => {
                let i = self.commands.selected;
                let Some(command) = self.command_list().into_iter().nth(i) else {
                    return;
                };
                match self.blocked() {
                    Some(text) => self.session.toast(Role::Warn, text),
                    None => self.dialog = Some(Dialog::command(command)),
                }
            }
            View::Log | View::Plot | View::Stream => {}
            View::Dashboard => self.use_control(),
            _ => {
                let Some((space, e)) = self.selected() else {
                    return;
                };
                if !e.writable || space == Space::SysRegister {
                    let text = format!("{} is read-only", clean(&e.name));
                    self.session.toast(Role::Warn, text);
                } else if let Some(text) = self.blocked() {
                    self.session.toast(Role::Warn, text);
                } else {
                    self.dialog = Some(Dialog::Write {
                        binding: Binding::new(space, &e),
                        field: Field::default(),
                        format: self.format,
                        error: None,
                    });
                }
            }
        }
    }

    fn dialog_key_press(&mut self, key: KeyEvent) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if key.code == KeyCode::Esc {
            return;
        }
        let enter = key.code == KeyCode::Enter;
        let keep = match &mut dialog {
            Dialog::Help { top } => match key.code {
                KeyCode::Up => {
                    *top = top.saturating_sub(1);
                    true
                }
                KeyCode::Down => {
                    *top += 1;
                    true
                }
                _ => false,
            },
            Dialog::Quit => {
                if enter {
                    self.end = Some(End::User);
                }
                !enter
            }
            Dialog::Control {
                owner,
                own,
                release,
            } => {
                match key.code {
                    KeyCode::Up | KeyCode::Down if !*own && *owner != 0 => *release = !*release,
                    KeyCode::Enter if *release => self.session.send(Action::Release(*owner)),
                    KeyCode::Enter => self.session.send(Action::Control),
                    _ => {}
                }
                !enter
            }
            Dialog::Profiles { selected } => {
                match key.code {
                    KeyCode::Up => *selected = selected.saturating_sub(1),
                    KeyCode::Down => *selected = (*selected + 1).min(self.profiles.len() - 1),
                    _ => {}
                }
                if enter {
                    let i = *selected;
                    self.use_profile(i);
                }
                !enter
            }
            Dialog::Scan { networks, selected } => {
                match key.code {
                    KeyCode::Up => *selected = selected.saturating_sub(1),
                    KeyCode::Down => *selected = (*selected + 1).min(networks.len() - 1),
                    KeyCode::Enter => self.session.scan_network(networks[*selected].clone()),
                    _ => {}
                }
                !enter
            }
            Dialog::Ports {
                fields,
                selected,
                error,
            } => {
                match key.code {
                    KeyCode::Enter => match ports(fields) {
                        Ok(ports) => {
                            self.settings.ports = ports;
                            self.session.ports = ports;
                            self.save();
                            return;
                        }
                        Err(e) => *error = Some(e),
                    },
                    KeyCode::Tab | KeyCode::Down => *selected = (*selected + 1) % 3,
                    KeyCode::BackTab | KeyCode::Up => *selected = (*selected + 2) % 3,
                    _ => {
                        if fields[*selected].key(key) {
                            *error = None;
                        }
                    }
                }
                true
            }
            Dialog::Range {
                low,
                high,
                second,
                error,
            } => {
                match key.code {
                    KeyCode::Enter => match self.set_range(low.text(), high.text()) {
                        Ok(()) => return,
                        Err(e) => *error = Some(e),
                    },
                    KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                        *second = !*second
                    }
                    _ => {
                        if (if *second { high } else { low }).key(key) {
                            *error = None;
                        }
                    }
                }
                true
            }
            Dialog::Traces { selected } => {
                self.traces_key(selected, key.code);
                !enter
            }
            Dialog::Stream(start) => self.start_key(start, key),
            Dialog::Channels { selected } => {
                self.channels_key(selected, key.code);
                !enter
            }
            Dialog::RecordStream { csv } => {
                if matches!(key.code, KeyCode::Up | KeyCode::Down) {
                    *csv = !*csv;
                }
                if enter {
                    let format = if *csv { Format::Csv } else { Format::Raw };
                    if let Err(e) = self.stream.record(format) {
                        let text = format!("The recording did not start: {e}");
                        self.session.toast(Role::Error, text);
                    }
                }
                !enter
            }
            Dialog::Write {
                binding,
                field,
                format,
                error,
            } => {
                if enter {
                    match self.write(binding, field.text(), *format) {
                        Ok(()) => false,
                        Err(e) => {
                            *error = Some(e);
                            true
                        }
                    }
                } else {
                    if field.key(key) {
                        *error = None;
                    }
                    true
                }
            }
            Dialog::Set {
                binding,
                text,
                format,
                send,
                error,
            } => match key.code {
                KeyCode::Enter if *send => match self.write(binding, text, *format) {
                    Ok(()) => false,
                    Err(e) => {
                        *error = Some(e);
                        true
                    }
                },
                KeyCode::Enter => false,
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                    *send = !*send;
                    true
                }
                _ => true,
            },
            Dialog::Options {
                widget,
                binding,
                selected,
                error,
            } => {
                let last = widget.options.len().saturating_sub(1);
                match key.code {
                    KeyCode::Up => *selected = Some(selected.map_or(0, |i| i.saturating_sub(1))),
                    KeyCode::Down => *selected = Some(selected.map_or(0, |i| (i + 1).min(last))),
                    _ => {}
                }
                match (enter, *selected) {
                    (true, Some(i)) => {
                        let known = self.bound(binding).is_ok();
                        if known && self.present_option(widget, binding) == Some(i) {
                            let text = "The device has this value now. Nothing was sent";
                            self.session.toast(Role::Info, text);
                            return;
                        }
                        match self.choose(widget, binding, i) {
                            Ok(()) => false,
                            Err(e) => {
                                *error = Some(e);
                                true
                            }
                        }
                    }
                    (true, None) => {
                        *error = Some("Select an option with the arrow keys".into());
                        true
                    }
                    _ => true,
                }
            }
            Dialog::Command {
                command,
                value,
                name,
                focus,
                error,
            } => {
                let send = enter
                    && match focus {
                        Focus::Send => true,
                        Focus::Name => !name.text().is_empty() && name.text() == self.typed_name(),
                        _ => false,
                    };
                if send {
                    match self.command(command, value.text()) {
                        Ok(()) => false,
                        Err(e) => {
                            *error = Some(e);
                            true
                        }
                    }
                } else if enter && *focus == Focus::Cancel {
                    false
                } else {
                    match key.code {
                        KeyCode::Tab => *focus = focus.next(command.critical),
                        KeyCode::BackTab => *focus = focus.previous(command.critical),
                        KeyCode::Enter if *focus == Focus::Value => {
                            *focus = focus.next(command.critical)
                        }
                        KeyCode::Enter => {
                            *error = Some("The name is not correct. Nothing was sent.".into())
                        }
                        KeyCode::Left | KeyCode::Right
                            if matches!(focus, Focus::Cancel | Focus::Send) =>
                        {
                            *focus = if *focus == Focus::Send {
                                Focus::Cancel
                            } else {
                                Focus::Send
                            }
                        }
                        _ => {
                            let field = match focus {
                                Focus::Value => Some(value),
                                Focus::Name => Some(name),
                                _ => None,
                            };
                            if field.is_some_and(|f| f.key(key)) {
                                *error = None;
                            }
                        }
                    }
                    true
                }
            }
        };
        if keep {
            self.dialog = Some(dialog);
        }
    }
    /// The entry of a binding, if the map did not change.
    fn bound(&self, binding: &Binding) -> Result<Entry, String> {
        let profile = self.profile();
        // The map can be a different one since the dialog opened.
        if !binding.matches(profile) {
            return Err("Needs review: the map has a different entry at this address".into());
        }
        let entry = profile.entry_at(binding.space, binding.address);
        entry.ok_or("Needs review: the map has no entry at this address".into())
    }
    /// The raw value for the text in a write dialog.
    pub fn encode(
        &self,
        binding: &Binding,
        text: &str,
        format: DisplayFormat,
    ) -> Result<(Entry, i32), String> {
        let entry = self.bound(binding)?;
        // The table shows groups of three digits.
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if text.is_empty() {
            return Err("Type a value".into());
        }
        let meta = self.profile().metadata(binding.space, &entry.name);
        let raw = format.encode_with(&entry, &text, meta)?;
        if let Some(meta) = meta {
            meta.check(&entry, raw)?;
        }
        Ok((entry, raw))
    }
    fn write(
        &mut self,
        binding: &Binding,
        text: &str,
        format: DisplayFormat,
    ) -> Result<(), String> {
        let (entry, raw) = self.encode(binding, text, format)?;
        self.write_raw(binding, &entry, raw, text)
    }
    fn write_raw(
        &mut self,
        binding: &Binding,
        entry: &Entry,
        raw: i32,
        text: &str,
    ) -> Result<(), String> {
        if let Some(text) = self.blocked() {
            return Err(text.into());
        }
        let profile = &self.profiles[self.profile];
        let meta = profile.metadata(binding.space, &entry.name);
        let shown = value_text(entry, raw, DisplayFormat::Native, meta);
        let unit = meta.map_or("", |m| m.unit.as_str());
        let shown = clean(&format!("{} = {shown} {unit}", entry.name));
        if !self
            .session
            .write_raw(binding.space, entry, raw, text, meta, false)
        {
            return Err(std::mem::take(&mut self.session.notice));
        }
        let key = (binding.space, binding.address);
        if let Some(o) = self.session.writes.get(&key) {
            let known = (shown.trim().to_string(), o.sent_at, OutcomeStatus::Sending);
            self.sent.insert(key, known);
        }
        Ok(())
    }
    fn command(&mut self, command: &SysCommand, value: &str) -> Result<(), String> {
        if let Some(text) = self.blocked() {
            return Err(text.into());
        }
        let value = Entry {
            address: command.code,
            name: String::new(),
            data_type: DataType::Int32,
            writable: true,
            array_size: None,
        }
        .encode(value)?;
        // A dashboard can have a code that the Profile does not name.
        let known = self.profile().command(command.code);
        if known.unwrap_or(unnamed(command.code)) != *command {
            return Err("Needs review: the Profile has a different command".into());
        }
        // The dialog of this program is the confirmation.
        self.session
            .command(command.code, value, Some(command), true);
        let Some((_, action)) = self.session.confirm.take() else {
            return Err(std::mem::take(&mut self.session.notice));
        };
        self.session.confirm_hold = false;
        self.session.send(action);
        if let Some(o) = self.session.commands.get(&command.code) {
            let known = (clean(&command.name), o.sent_at, OutcomeStatus::Sending);
            self.sent_commands.insert(command.code, known);
        }
        Ok(())
    }

    /// Completes the recordings, releases Control and disconnects. It waits at
    /// most 0.25 s for the device, and 10 s for the file of a stream.
    pub fn close(&mut self) {
        // The device of the stream first: it sends until it knows. The file of
        // the stream is last, because Windows gives only some seconds after
        // its window closes.
        self.stream.stop();
        if self.session.recording.is_some() {
            // The last readings are not in the file yet.
            self.drain();
        }
        if self.session.recording.is_some() {
            self.session.toggle_recording();
        }
        self.session.close();
        self.stream.close();
    }
}

/// A command with a code that the Profile does not have.
fn unnamed(code: u16) -> SysCommand {
    SysCommand {
        code,
        name: format!("Command {code}"),
        description: "The Profile has no name for this command.".into(),
        critical: false,
    }
}
/// A value as the tables show it, with groups of three digits.
pub fn value_text(e: &Entry, raw: i32, format: DisplayFormat, meta: Option<&Metadata>) -> String {
    let text = format.format_with(e, raw, meta);
    match format {
        // `grouped` cannot know that this is not a decimal number.
        DisplayFormat::Binary => clean(&text),
        _ => clean(&grouped(&text)),
    }
}
/// The name of a value from the Profile, for example READY.
pub fn value_name(e: &Entry, raw: i32, meta: Option<&Metadata>) -> Option<String> {
    let value = e.decode(raw);
    let mut names = meta?.value_list.iter();
    let found = names.find(|v| v.value.trim().parse::<f64>() == Ok(value))?;
    Some(clean(&found.label)).filter(|l| !l.is_empty())
}
/// The short part of a value name: "READY" of "READY — no error".
pub fn short_name(name: &str) -> &str {
    let end = name.find(" — ").or_else(|| name.find(" - "));
    name[..end.unwrap_or(name.len())].trim()
}

/// The default ports from the fields of the dialog.
fn ports(fields: &[Field; 3]) -> Result<Ports, String> {
    let d = Ports::default();
    let read = |i: usize, default: u16| {
        let text = fields[i].text().trim();
        if text.is_empty() {
            return Ok(default);
        }
        let port = text.parse().ok().filter(|p| *p != 0);
        port.ok_or("Type a port from 1 to 65535")
    };
    Ok(Ports {
        tcp: read(0, d.tcp)?,
        udp: read(1, d.udp)?,
        stream: read(2, d.stream)?,
    })
}
