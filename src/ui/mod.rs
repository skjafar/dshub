mod canvas_edit;
mod canvas_layout;
mod clock;
mod colors;
mod controls;
mod fonts;
mod icons;
mod map_table;
mod palette;
mod panes;
mod review;
mod session;
#[cfg(feature = "native-smoke")]
mod smoke;
mod stream_pane;
mod table_fit;
mod theme;
mod toasts;
mod values;
mod widgets;
mod write_field;
use crate::model::*;
use dshub_core::{profile_store, recording};
use eframe::egui::{self, RichText};
use egui_dock::{DockArea, DockState, NodeIndex};
use serde::{Deserialize, Serialize};
use session::{Action, ImportTarget, Session, SCAN_HINT, SCAN_RISK};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaneKind {
    Overview,
    Registers,
    Parameters,
    System,
    Commands,
    Inspector,
    Log,
    Plot,
    Dashboard,
    MapEditor,
    Stream,
}
impl PaneKind {
    pub fn singleton(self) -> bool {
        matches!(
            self,
            Self::Overview | Self::Inspector | Self::Log | Self::MapEditor | Self::Stream
        )
    }
    pub const ALL: [Self; 11] = [
        Self::Overview,
        Self::Registers,
        Self::Parameters,
        Self::System,
        Self::Commands,
        Self::Inspector,
        Self::Log,
        Self::Plot,
        Self::Dashboard,
        Self::MapEditor,
        Self::Stream,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Registers => "Registers",
            Self::Parameters => "Parameters",
            Self::System => "System Registers",
            Self::Commands => "Commands",
            Self::Inspector => "Inspector",
            Self::Log => "Activity Log",
            Self::Plot => "Plot",
            Self::Dashboard => "Dashboard",
            Self::MapEditor => "Map Editor",
            Self::Stream => "Stream",
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Pane {
    pub id: String,
    pub kind: PaneKind,
    pub search: String,
    pub auto: bool,
    pub interval: u64,
    pub input: String,
    pub space: Space,
    pub address: u16,
    pub dashboard: usize,
    pub editing: bool,
    /// Map Editor working copy. Kept out of layouts and Workspaces, which
    /// would otherwise store whole Profile copies and restore stale drafts.
    #[serde(skip)]
    pub draft: Option<Profile>,
    #[serde(skip)]
    pub map_rows: std::collections::BTreeMap<Space, Vec<map_table::Row>>,
    /// Dashboard working copy while editing; saved to the Profile only on
    /// Save, and kept out of layouts like the Map Editor draft.
    #[serde(skip)]
    pub dashboard_draft: Option<Dashboard>,
    pub map_space: Space,
    pub focus: bool,
    #[serde(default)]
    pub format: DisplayFormat,
    #[serde(default)]
    pub plot_series: Vec<String>,
    /// Activity log: the least severe level shown (0 all, 1 warnings, 2 errors).
    #[serde(default)]
    pub min_level: u8,
    /// Activity log: the source shown (0 all, otherwise a category's position
    /// in `panes::LOG_SOURCES` plus one).
    #[serde(default)]
    pub log_source: u8,
    /// Plot panes: the time (Unix seconds) the view is frozen at, if paused.
    #[serde(skip)]
    pub frozen: Option<f64>,
    /// Plot panes: this plot's time window in seconds; 0 follows Preferences.
    pub plot_span: f64,
    /// Plot panes: draw each trace as a percentage of its own range, so
    /// traces of different magnitudes share one plot.
    pub normalise: bool,
    /// Plot panes: share the time axis, window, Pause, Follow live and
    /// crosshair with every other linked Plot.
    pub plot_linked: bool,
    /// Plot panes: show the statistics table under the chart.
    pub plot_stats: bool,
    /// Plot panes: traces whose statistics row is switched off. New traces
    /// therefore start with statistics on.
    pub stats_hidden: Vec<String>,
    /// Plot panes: the moving-average window, in samples, of each averaged
    /// trace (by series id). Traces not listed are drawn raw.
    pub trace_average: std::collections::BTreeMap<String, usize>,
    /// Plot panes: also draw an averaged trace's raw line, faintly.
    pub show_raw: bool,
    /// Plot panes: this Plot's sampling time in ms; 0 follows Preferences.
    pub plot_poll_ms: u64,
    /// Registers and Parameters panes: the open save or restore dialog.
    #[serde(skip)]
    pub values: Option<values::Dialog>,
    /// Plot panes: the times (Unix seconds) of cursors A and B, if shown.
    #[serde(skip)]
    pub cursors: Option<[f64; 2]>,
    /// Dashboard panes: stretch the dashboard to the pane's width when viewing.
    pub fit_width: bool,
    /// Stream pane: the settings of the stream and of the plots.
    #[serde(skip_serializing_if = "stream_pane::Settings::is_default")]
    pub stream: stream_pane::Settings,
}
impl Default for Pane {
    fn default() -> Self {
        Self::new(PaneKind::Overview)
    }
}
impl Pane {
    pub fn new(kind: PaneKind) -> Self {
        Self {
            id: unique_id(),
            kind,
            search: String::new(),
            auto: false,
            interval: 250,
            input: "0".into(),
            space: Space::Register,
            address: 0,
            dashboard: 0,
            editing: false,
            draft: None,
            map_rows: Default::default(),
            dashboard_draft: None,
            map_space: Space::Register,
            focus: false,
            format: DisplayFormat::Native,
            plot_series: vec![],
            min_level: 0,
            log_source: 0,
            frozen: None,
            plot_span: 0.,
            normalise: false,
            plot_linked: false,
            plot_stats: false,
            stats_hidden: vec![],
            trace_average: Default::default(),
            show_raw: false,
            plot_poll_ms: 0,
            values: None,
            cursors: None,
            fit_width: false,
            stream: Default::default(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct NativeWindow {
    #[serde(default)]
    pub position: Option<[f32; 2]>,
    #[serde(default = "default_window_size")]
    pub size: [f32; 2],
    pub id: String,
    pub title: String,
    pub dock: DockState<Pane>,
}
fn default_window_size() -> [f32; 2] {
    [1000., 700.]
}
#[derive(Debug, Clone)]
pub enum PaneRequest {
    Open(Box<Pane>),
    Plot(String),
}

#[derive(Debug, Clone)]
pub struct PaneMove {
    pub source: String,
    pub target: Option<String>,
    pub pane: Pane,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(default)]
    pub series_catalog: Vec<PlotSeries>,
    pub id: String,
    pub name: String,
    pub profile_id: String,
    pub dock: DockState<Pane>,
    pub windows: Vec<NativeWindow>,
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Layout of this structure; see [`Saved::migrate`]. Data saved before
    /// versioning reads as 1.
    #[serde(default = "legacy_schema")]
    pub schema: u32,
    /// Kept in their own files by [`profile_store`] when a data folder exists;
    /// inline otherwise, and in data saved before schema 2.
    pub profiles: Vec<Profile>,
    /// Profile ids in display order, for Profiles stored as files.
    pub profile_order: Vec<String>,
    pub active: String,
    pub preferences: Preferences,
    pub dock: DockState<Pane>,
    pub windows: Vec<NativeWindow>,
    pub workspaces: Vec<Workspace>,
    pub series: Vec<PlotSeries>,
    #[serde(default)]
    pub profile_sessions: std::collections::BTreeMap<String, LayoutState>,
    /// Whether the Default Profile has been offered the widget showcase.
    /// False in settings saved before it existed; new settings start with
    /// the showcase already in place.
    #[serde(default)]
    pub showcase_added: bool,
    /// Revision of the bundled dashboards these settings hold; see
    /// [`Saved::refresh_bundled`]. Zero in settings saved before it existed.
    #[serde(default)]
    pub bundled_layouts: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct LayoutState {
    pub dock: DockState<Pane>,
    pub windows: Vec<NativeWindow>,
    pub series: Vec<PlotSeries>,
}

/// The current [`Saved`] layout.
const SCHEMA: u32 = 2;
/// Revision of the bundled dashboards' layout. Raise it when they change so
/// stored copies are refreshed.
const BUNDLED_LAYOUTS: u32 = 5;
fn legacy_schema() -> u32 {
    1
}
impl Saved {
    /// Brings data saved by an older version up to [`SCHEMA`].
    fn migrate(&mut self) {
        // 1 → 2: Profiles moved to their own files. Inline Profiles load as
        // before and are written out as files on the first save.
        self.schema = SCHEMA;
        // Plots sampled at the widget rate before they had their own.
        if self.preferences.plot_poll_ms == 0 {
            self.preferences.plot_poll_ms = self.preferences.poll_ms;
        }
    }
    /// Adds the widget showcase to the Default Profile once. Runs after the
    /// Profile files are loaded, since those replace the inline Profiles.
    /// Appended, so open panes keep showing the dashboard they showed; a
    /// deleted showcase does not return.
    fn add_showcase(&mut self) {
        if self.showcase_added {
            return;
        }
        self.showcase_added = true;
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == "default") {
            if crate::showcase_dashboard::fits(p)
                && !p
                    .dashboards
                    .iter()
                    .any(|d| d.id == crate::showcase_dashboard::ID)
            {
                let showcase = crate::showcase_dashboard::dashboard(p);
                p.dashboards.push(showcase);
            }
        }
    }
    /// Replaces stored copies of the bundled dashboards with their current
    /// layout once per [`BUNDLED_LAYOUTS`] revision. A Profile whose maps were
    /// changed keeps its copies, which may no longer bind; dashboards of the
    /// user's own are never touched.
    fn refresh_bundled(&mut self) {
        if self.bundled_layouts >= BUNDLED_LAYOUTS {
            return;
        }
        // Until revision 3 built-in dashboards could be edited in place, so a
        // stored copy that differs from the current layout is kept beside it.
        let keep_edits = self.bundled_layouts < 3;
        self.bundled_layouts = BUNDLED_LAYOUTS;
        for fresh in default_profiles() {
            let Some(p) = self.profiles.iter_mut().find(|p| p.id == fresh.id) else {
                continue;
            };
            let same_maps = p.registers_map == fresh.registers_map
                && p.parameters_map == fresh.parameters_map
                && p.system_registers_map == fresh.system_registers_map;
            let showcase =
                crate::showcase_dashboard::fits(p).then(|| crate::showcase_dashboard::dashboard(p));
            let mut previous = vec![];
            for d in &mut p.dashboards {
                let replacement = if d.id == crate::showcase_dashboard::ID {
                    showcase.clone()
                } else if same_maps {
                    fresh.dashboards.iter().find(|n| n.id == d.id).cloned()
                } else {
                    None
                };
                if let Some(new) = replacement {
                    if keep_edits && layout_signature(d) != layout_signature(&new) {
                        let mut kept = d.duplicate();
                        kept.name = format!("{} (previous)", d.name);
                        previous.push(kept);
                    }
                    *d = new;
                }
            }
            p.dashboards.extend(previous);
        }
    }
    fn leave_dashboard_edit_mode(&mut self) {
        fn reset(dock: &mut DockState<Pane>, windows: &mut [NativeWindow]) {
            for (_, pane) in dock.iter_all_tabs_mut() {
                if pane.kind == PaneKind::Dashboard {
                    pane.editing = false;
                }
            }
            for window in windows {
                reset(&mut window.dock, &mut []);
            }
        }
        reset(&mut self.dock, &mut self.windows);
        for state in self.profile_sessions.values_mut() {
            reset(&mut state.dock, &mut state.windows);
        }
        for workspace in &mut self.workspaces {
            reset(&mut workspace.dock, &mut workspace.windows);
        }
    }
}

/// A dashboard's content without widget ids, which are fresh each time the
/// built-in dashboards are generated.
fn layout_signature(d: &Dashboard) -> serde_json::Value {
    fn strip(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.remove("id");
                map.values_mut().for_each(strip);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(&d.widgets).unwrap_or_default();
    strip(&mut value);
    value
}

/// The longest device data waits before it is drawn.
const DATA_REPAINT: std::time::Duration = std::time::Duration::from_millis(25);

const STORAGE_KEY: &str = "dshub-native-v1";

/// `base`, or `base 2`, `base 3`… when another Profile already uses it.
fn unique_name(base: &str, profiles: &[Profile]) -> String {
    let taken = |name: &str| profiles.iter().any(|p| p.name == name);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .expect("an unused name")
}

/// Whether this frame's input in the current viewport may have changed saved
/// state. Hover movement alone cannot; presses, keys, text and scrolling can.
pub(super) fn edited(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| {
            !matches!(
                e,
                egui::Event::PointerMoved(_)
                    | egui::Event::MouseMoved(_)
                    | egui::Event::PointerGone
                    | egui::Event::WindowFocused(_)
            )
        })
    })
}

/// Loads saved state. Unreadable state is never silently replaced: the raw text
/// is backed up first, and if that fails, saving stays disabled for this run.
fn load_saved(storage: Option<&dyn eframe::Storage>) -> (Saved, Option<String>, bool) {
    let Some(storage) = storage else {
        return (Saved::default(), None, true);
    };
    let Some(raw) = storage.get_string(STORAGE_KEY) else {
        return (Saved::default(), None, true);
    };
    if let Some(saved) = eframe::get_value::<Saved>(storage, STORAGE_KEY) {
        return (saved, None, true);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let backup = eframe::storage_dir("DSHub")
        .ok_or_else(|| "no application data directory".to_string())
        .and_then(|dir| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{STORAGE_KEY}-unreadable-{stamp}.ron"));
            std::fs::write(&path, &raw).map_err(|e| e.to_string())?;
            Ok(path)
        });
    match backup {
        Ok(path) => (
            Saved::default(),
            Some(format!(
                "This version of DSHub could not read the saved Profiles, dashboards and layouts. \
                 Defaults are loaded. The original data was preserved at:\n{}",
                path.display()
            )),
            true,
        ),
        Err(e) => (
            Saved::default(),
            Some(format!(
                "This version of DSHub could not read the saved Profiles, dashboards and layouts, \
                 and could not back them up ({e}). Defaults are loaded and nothing will be saved \
                 this session, so the original data is left untouched."
            )),
            false,
        ),
    }
}

fn default_dock() -> DockState<Pane> {
    let mut d = DockState::new(vec![
        Pane::new(PaneKind::Registers),
        Pane::new(PaneKind::Parameters),
        Pane::new(PaneKind::System),
        Pane::new(PaneKind::Commands),
        Pane::new(PaneKind::Dashboard),
        Pane::new(PaneKind::MapEditor),
    ]);
    let [main, _] = d.main_surface_mut().split_right(
        NodeIndex::root(),
        0.72,
        vec![
            Pane::new(PaneKind::Overview),
            Pane::new(PaneKind::Inspector),
        ],
    );
    d.main_surface_mut().split_below(
        main,
        0.66,
        vec![Pane::new(PaneKind::Plot), Pane::new(PaneKind::Log)],
    );
    d
}
impl Default for Saved {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            showcase_added: true,
            bundled_layouts: BUNDLED_LAYOUTS,
            profiles: default_profiles(),
            profile_order: vec![],
            active: "default".into(),
            preferences: Preferences::default(),
            dock: default_dock(),
            windows: vec![],
            workspaces: vec![],
            series: vec![],
            profile_sessions: Default::default(),
        }
    }
}
pub struct Desktop {
    saved: Saved,
    session: Session,
    profiles_open: bool,
    settings_open: bool,
    workspaces_open: bool,
    guide_open: bool,
    /// The command palette (Ctrl+K): open, its query and highlighted row.
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    review_open: bool,
    name: String,
    frame_count: usize,
    screenshot_requested: bool,
    active_profile: String,
    load_error: Option<String>,
    /// The open Preferences tab.
    settings_tab: u8,
    /// A discovered device double-clicked in the connection panel.
    pending_connect: Option<(String, bool)>,
    /// The question before a query of all addresses: the selected network.
    scan_network: Option<usize>,
    /// An imported Profile whose acting widgets do not all ask first, waiting
    /// for the user to choose how to add it; with the file's notes.
    pending_import: Option<(Profile, Vec<String>)>,
    /// The theme last applied to the context; visuals change only when it differs.
    applied_dark: Option<bool>,
    /// The interface scale last applied; Ctrl +/− changes are read back.
    applied_scale: Option<f32>,
    /// False when unreadable settings could not be backed up: saving would
    /// overwrite the user's only copy.
    persist: bool,
    /// Profile files; `None` without a data folder (Profiles stay inline).
    profile_files: Option<profile_store::ProfileStore>,
    /// Set by user input, window moves and imports; autosave serialises
    /// `saved` only when this is set, so an idle application writes nothing.
    touched: bool,
    /// Link figures for the status bar.
    link: LinkView,
    /// A Profile chosen while a device is connected, awaiting confirmation.
    pending_profile: Option<String>,
    /// The lock that the deferred daughter windows use to reach the `Desktop`.
    shared: Option<std::sync::Weak<std::sync::Mutex<Desktop>>>,
    /// The daughter viewports that new data must repaint.
    live_viewports: std::sync::Arc<std::sync::Mutex<Vec<egui::ViewportId>>>,
    /// The time of the last pass of the main window.
    last_main_pass: Option<std::time::Instant>,
    /// A pass moved, added or closed a pane or a window after the last
    /// `plot_wants`, so the Plot subscriptions must be found again.
    layout_changed: bool,
    /// The events that `logic` drained before this main pass (test probe).
    #[cfg(feature = "native-smoke")]
    drained: usize,
}
/// While the main window made a pass in this time, a daughter window uses
/// the Plot subscriptions of that pass and does not find them again.
const MAIN_PASS_FRESH: std::time::Duration = std::time::Duration::from_millis(250);
/// The requests that the passes of the windows collect, applied at the end of a pass.
#[derive(Default)]
struct PassWork {
    moved: Vec<PaneMove>,
    added: Vec<PaneRequest>,
    closed: Vec<String>,
    touched: bool,
}
/// What the status bar shows about the link, sampled once a second.
#[derive(Default)]
struct LinkView {
    sampled_at: f64,
    answered: u64,
    /// Requests answered per second over the last sample.
    rate: f64,
    /// Since when the request queue has been more than half full.
    backlog_since: Option<f64>,
}
impl LinkView {
    /// Refreshes the figures; returns whether the queue has been backing up
    /// for over a second.
    fn sample(&mut self, state: &crate::commands::AppState, now: f64) -> bool {
        use std::sync::atomic::Ordering;
        if now - self.sampled_at >= 1000. {
            let answered = state.metrics.answered.load(Ordering::Relaxed);
            self.rate =
                answered.saturating_sub(self.answered) as f64 * 1000. / (now - self.sampled_at);
            self.answered = answered;
            self.sampled_at = now;
        }
        match state.queue_depth() {
            Some((depth, capacity)) if depth * 2 > capacity => {
                self.backlog_since.get_or_insert(now);
            }
            Some(_) => self.backlog_since = None,
            // The sender is busy this instant: keep the state.
            None => {}
        }
        self.backlog_since.is_some_and(|since| now - since > 1000.)
    }
}
impl Desktop {
    /// Reverses a removal reported by a toast.
    fn undo(&mut self, undo: session::Undo) {
        match undo {
            session::Undo::Widget {
                profile,
                dashboard,
                parent,
                index,
                widget,
            } => {
                // A widget removed while editing goes back into that draft.
                let draft = self
                    .saved
                    .dock
                    .iter_all_tabs_mut()
                    .map(|(_, p)| p)
                    .chain(
                        self.saved
                            .windows
                            .iter_mut()
                            .flat_map(|w| w.dock.iter_all_tabs_mut().map(|(_, p)| p)),
                    )
                    .filter_map(|p| p.dashboard_draft.as_mut())
                    .find(|d| d.id == dashboard);
                if let Some(draft) = draft {
                    if !widgets::insert(&mut draft.widgets, parent.as_deref(), index, *widget) {
                        self.session.notice = "The widget's container no longer exists".into();
                    }
                } else if !widgets::restore(
                    &mut self.saved.profiles,
                    &profile,
                    &dashboard,
                    parent.as_deref(),
                    index,
                    *widget,
                ) {
                    self.session.notice = "The widget's dashboard no longer exists".into();
                }
            }
            session::Undo::Trace {
                index,
                series,
                pane,
                position,
            } => {
                let plot = self
                    .saved
                    .dock
                    .iter_all_tabs_mut()
                    .chain(
                        self.saved
                            .windows
                            .iter_mut()
                            .flat_map(|w| w.dock.iter_all_tabs_mut()),
                    )
                    .map(|(_, p)| p)
                    .find(|p| p.id == pane && p.kind == PaneKind::Plot);
                match plot {
                    Some(plot) => {
                        if !plot.plot_series.contains(&series.id) {
                            let position = position.min(plot.plot_series.len());
                            plot.plot_series.insert(position, series.id.clone());
                        }
                        if !self.saved.series.iter().any(|s| s.id == series.id) {
                            let index = index.min(self.saved.series.len());
                            self.saved.series.insert(index, series);
                        }
                    }
                    None => self.session.notice = "The trace's Plot is closed".into(),
                }
            }
            session::Undo::Histories(cleared) => self.session.restore_histories(cleared),
        }
        self.touched = true;
    }
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        fonts::install(&cc.egui_ctx);
        let (mut saved, mut load_error, persist) = load_saved(cc.storage);
        saved.migrate();
        let mut profile_files = cc
            .storage
            .filter(|_| persist)
            .and_then(|_| profile_store::ProfileStore::open());
        if let Some(store) = &mut profile_files {
            let loaded = store.load(&saved.profile_order);
            if !loaded.profiles.is_empty() {
                saved.profiles = loaded.profiles;
            }
            if !loaded.problems.is_empty() {
                let text = format!(
                    "Some Profile files could not be read and were set aside:\n{}",
                    loaded.problems.join("\n")
                );
                load_error = Some(match load_error {
                    Some(previous) => format!("{previous}\n\n{text}"),
                    None => text,
                });
            }
        }
        saved.add_showcase();
        saved.refresh_bundled();
        saved.leave_dashboard_edit_mode();
        // Add the revised emulator panels once, retaining existing user dashboards.
        if let Some(profile) = saved
            .profiles
            .iter_mut()
            .find(|p| p.id == "cnc_motor_controller")
        {
            if !profile
                .dashboards
                .iter()
                .any(|d| d.id == "cnc-emulator-control-v2")
            {
                let mut panels = default_profiles().remove(1).dashboards;
                panels.append(&mut profile.dashboards);
                profile.dashboards = panels;
            }
        }
        let mut app = Self {
            saved,
            session: Session::new(),
            profiles_open: false,
            settings_open: false,
            workspaces_open: false,
            guide_open: false,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            review_open: false,
            name: String::new(),
            frame_count: 0,
            screenshot_requested: false,
            active_profile: String::new(),
            load_error,
            settings_tab: 0,
            pending_connect: None,
            scan_network: None,
            pending_import: None,
            applied_dark: None,
            applied_scale: None,
            persist,
            profile_files,
            touched: true,
            link: LinkView::default(),
            pending_profile: None,
            shared: None,
            live_viewports: Default::default(),
            last_main_pass: None,
            layout_changed: false,
            #[cfg(feature = "native-smoke")]
            drained: 0,
        };
        if app.saved.profiles.is_empty() {
            app.saved.profiles = default_profiles();
        }
        if !app.saved.profiles.iter().any(|p| p.id == app.saved.active) {
            app.saved.active = app.saved.profiles[0].id.clone();
        }
        app.active_profile = app.saved.active.clone();
        // Repaint when the backend has news instead of polling on a timer,
        // but at most about 40 times a second: a repaint per reading follows
        // the device's request rate, far beyond what anyone can read. Input
        // still repaints at once.
        let ctx = cc.egui_ctx.clone();
        let viewports = app.live_viewports.clone();
        app.session.app.set_notifier(move || {
            ctx.request_repaint_after_for(DATA_REPAINT, egui::ViewportId::ROOT);
            for viewport in viewports.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                ctx.request_repaint_after_for(DATA_REPAINT, *viewport);
            }
        });
        app.saved.preferences.ports = app.saved.preferences.ports.checked();
        app.session.ports = app.saved.preferences.ports;
        app.session.send(Action::LogSettings(
            app.saved.preferences.log_settings.clone(),
        ));
        // The unit tests send no discovery broadcast.
        if app.saved.preferences.auto_scan && !cfg!(test) {
            app.session.scan();
        }
        if app.saved.preferences.auto_connect {
            let p = &app.saved.preferences;
            let (address, udp, attempts, delay) = (
                p.last_ip.clone(),
                p.udp,
                p.auto_connect_retries,
                p.auto_connect_retry_delay,
            );
            app.session.auto_connect(&address, udp, attempts, delay);
        }
        #[cfg(feature = "native-smoke")]
        if let Ok(scene) = std::env::var("DSHUB_SMOKE_SCENE") {
            app.configure_smoke(&scene);
        }
        app
    }
    fn profile_index(&self) -> usize {
        self.saved
            .profiles
            .iter()
            .position(|p| p.id == self.saved.active)
            .unwrap_or(0)
    }
    fn open_pane(&mut self, kind: PaneKind, ctx: &egui::Context) {
        if kind.singleton() {
            let pane = self
                .saved
                .dock
                .iter_all_tabs()
                .find(|(_, p)| p.kind == kind)
                .map(|(_, p)| p.clone());
            if let Some(pane) = pane {
                if let Some(index) = self.saved.dock.find_tab(&pane) {
                    self.saved.dock.set_active_tab(index).ok();
                }
                return;
            }
            for window in &mut self.saved.windows {
                let pane = window
                    .dock
                    .iter_all_tabs()
                    .find(|(_, p)| p.kind == kind)
                    .map(|(_, p)| p.clone());
                if let Some(pane) = pane {
                    if let Some(index) = window.dock.find_tab(&pane) {
                        window.dock.set_active_tab(index).ok();
                    }
                    ctx.send_viewport_cmd_to(
                        egui::ViewportId::from_hash_of(&window.id),
                        egui::ViewportCommand::Focus,
                    );
                    return;
                }
            }
        }
        self.saved.dock.push_to_focused_leaf(Pane::new(kind));
    }
    /// Ctrl+K opens the command palette; `/` focuses the first search field.
    /// Ctrl+scroll and a touchpad pinch zoom the whole interface.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let zoom = ctx.input(|i| i.zoom_delta());
        if (zoom - 1.).abs() > f32::EPSILON {
            // Saved as the interface scale: `ui` reads a zoom made here back.
            ctx.set_zoom_factor((ctx.zoom_factor() * zoom).clamp(0.5, 3.));
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
            self.palette_selected = 0;
        }
        // Ctrl+S saves the dashboard and map drafts in view in all windows.
        // A daughter window draws in its own frame, so it gets its own
        // request and is asked for a frame.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            request_save(ctx, egui::ViewportId::ROOT);
            for window in &self.saved.windows {
                let viewport = egui::ViewportId::from_hash_of(&window.id);
                request_save(ctx, viewport);
                ctx.request_repaint_of(viewport);
            }
        }
        let idle = ctx.memory(|m| m.focused().is_none());
        if idle
            && !self.palette_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Slash))
        {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique(FOCUS_SEARCH), true));
        }
        if !self.palette_open {
            return;
        }
        let profile = &self.saved.profiles[self.profile_index()];
        let (choice, close) = palette::show(
            ctx,
            &mut self.palette_query,
            &mut self.palette_selected,
            profile,
        );
        if close {
            self.palette_open = false;
        }
        match choice {
            Some(palette::Choice::Pane(kind)) => self.open_pane(kind, ctx),
            Some(palette::Choice::Entry(s, e)) => {
                self.session.selection = Some((s, e));
                self.open_pane(PaneKind::Inspector, ctx);
            }
            Some(palette::Choice::Command(c)) => {
                // No argument field here: the confirmation names the value.
                self.session.command(c.code, 0, Some(&c), true);
            }
            Some(palette::Choice::Window(window)) => match window {
                "preferences" => self.settings_open = true,
                "profiles" => self.profiles_open = true,
                "workspaces" => self.workspaces_open = true,
                _ => self.guide_open = true,
            },
            Some(palette::Choice::Theme) => {
                self.saved.preferences.dark = !self.saved.preferences.dark;
                self.touched = true;
            }
            None => {}
        }
    }
    fn chrome(&mut self, ui: &mut egui::Ui) {
        let palette = theme::palette(self.saved.preferences.dark);
        egui::Panel::top("chrome")
            .frame(
                egui::Frame::new()
                    .fill(palette.surface)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| {
                // The longest texts of the Control group need this width.
                let one_row = ui.ctx().content_rect().width() >= 1340.;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("DSHub")
                            .family(egui::FontFamily::Name(fonts::SEMIBOLD.into()))
                            .size(15.)
                            .color(palette.accent),
                    );
                    ui.add_space(4.);
                    let ctx = ui.ctx().clone();
                    self.layout_menu(ui, &ctx);
                    ui.separator();
                    self.device_controls(ui);
                    if self.session.connected() && one_row {
                        ui.separator();
                        self.control_group(ui);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(icons::QUESTION)
                            .on_hover_text("Guide and licences")
                            .clicked()
                        {
                            self.guide_open = true;
                        }
                        if ui
                            .button(icons::GEAR)
                            .on_hover_text("Preferences")
                            .clicked()
                        {
                            self.settings_open = true;
                        }
                        let shortcut = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::K,
                        ));
                        if ui
                            .button(format!("{}  {shortcut}", icons::SEARCH))
                            .on_hover_text("Find panes, registers, parameters and commands")
                            .clicked()
                        {
                            self.palette_open = true;
                            self.palette_query.clear();
                            self.palette_selected = 0;
                        }
                        ui.separator();
                        self.profile_controls(ui);
                    });
                });
                if self.session.connected() && !one_row {
                    ui.horizontal(|ui| self.control_group(ui));
                }
            });
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(palette.surface)
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let weak = |text: String| RichText::new(text).small().color(palette.text_weak);
                    ui.label(weak(format!(
                        "{} polled · {} readings",
                        self.session.last_interests.len(),
                        self.session.readings.len(),
                    )));
                    if !self.saved.windows.is_empty() {
                        ui.label(weak(format!("· {} windows", self.saved.windows.len())));
                    }
                    if self.session.connected() {
                        use std::sync::atomic::Ordering;
                        let state = self.session.app.state();
                        let backing_up = self.link.sample(state, crate::communicator::now_ms());
                        let round_trip =
                            state.metrics.round_trip_us.load(Ordering::Relaxed) as f64 / 1000.;
                        let timeouts = state.metrics.timeouts.load(Ordering::Relaxed);
                        ui.label(weak(format!(
                            "· {round_trip:.1} ms · {:.0} req/s",
                            self.link.rate
                        )))
                        .on_hover_text(format!(
                            "Round-trip time of the last request and requests answered per \
                             second. {timeouts} timeouts since start."
                        ));
                        if backing_up {
                            ui.label(
                                RichText::new("· Queue backing up")
                                    .small()
                                    .color(colors::role(ui, Role::Warn)),
                            )
                            .on_hover_text(
                                "Polling asks for more than the device answers, so reads, \
                                 writes and commands wait in the queue. Poll fewer values or \
                                 use a longer interval.",
                            );
                        }
                    } else {
                        self.link.backlog_since = None;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(weak(format!("v{}", env!("CARGO_PKG_VERSION"))));
                    });
                });
            });
    }
    fn layout_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.menu_button("Panes", |ui| {
            ui.set_min_width(180.);
            for kind in PaneKind::ALL {
                if ui.button(kind.title()).clicked() {
                    self.open_pane(kind, ctx);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Workspaces…").clicked() {
                self.workspaces_open = true;
                ui.close();
            }
            if controls::confirm_button(ui, "reset-layout", "Reset layout") {
                self.saved.dock = default_dock();
                ui.close();
            }
        });
    }
    /// The device chip (state at a glance; opens the connection panel), and the
    /// button that connects or disconnects.
    fn device_controls(&mut self, ui: &mut egui::Ui) {
        let popup = ui.make_persistent_id("connection-panel");
        let chip = ui
            .add(
                egui::Button::new(controls::device_chip(ui, &self.session))
                    .min_size(egui::vec2(0., 24.)),
            )
            .on_hover_text(self.session.exposure().unwrap_or("Connection"));
        egui::Popup::from_toggle_button_response(&chip)
            .id(popup)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(460.);
                if self.connection_panel(ui) {
                    egui::Popup::close_id(ui.ctx(), popup);
                }
            });
        if self.session.busy {
            if ui
                .button("Cancel")
                .on_hover_text("Stop connecting")
                .clicked()
            {
                self.session.send(Action::Disconnect);
            }
        } else if self.session.connection.is_none()
            && controls::primary_button(ui, "Connect").clicked()
        {
            let address = self.saved.preferences.last_ip.clone();
            self.session
                .connect_to(&address, self.saved.preferences.udp);
        }
        self.board_warning(ui);
        if self.session.connection.is_some()
            && !self.session.busy
            && ui
                .button("Disconnect")
                .on_hover_text("Close the connection to this device")
                .clicked()
        {
            self.session.send(Action::Disconnect);
        }
    }
    /// Who has Control, the buttons that change it, and the results of writes
    /// that need attention.
    fn control_group(&mut self, ui: &mut egui::Ui) {
        controls::control_segment(ui, &self.session);
        self.control_buttons(ui);
        if controls::outcome_counts(ui, &self.session) {
            let ctx = ui.ctx().clone();
            self.open_pane(PaneKind::Log, &ctx);
        }
    }
    /// "Take control", and "Release control" while an interface has it.
    fn control_buttons(&mut self, ui: &mut egui::Ui) {
        if !self.session.controlled()
            && !self.session.busy
            && controls::primary_button(ui, "Take control")
                .on_hover_text(if self.session.shares_control() {
                    "Claim permission to write values and send commands. The device gives \
                     Control to all its UDP clients together."
                } else {
                    "Claim permission to write values and send commands"
                })
                .clicked()
        {
            self.session.send(Action::Control);
        }
        let owner = self.session.control_owner();
        if owner == 0 {
            return;
        }
        let hover = if self.session.controlled() {
            "Give up the permission to write values and send commands".to_string()
        } else {
            let name = session::control_interface_name(owner);
            format!("Now {name} has Control. DSHub asks before it releases it.")
        };
        let button = ui.button("Release control").on_hover_text(hover);
        if button.clicked() {
            self.session.release_control();
        }
    }
    /// Asks before a Profile chosen while connected takes effect.
    fn confirm_profile_switch(&mut self, ctx: &egui::Context) {
        let Some(id) = self.pending_profile.clone() else {
            return;
        };
        let Some(name) = self
            .saved
            .profiles
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
        else {
            self.pending_profile = None;
            return;
        };
        let device = self
            .session
            .connection
            .as_ref()
            .map(|c| {
                c.device_name
                    .clone()
                    .unwrap_or_else(|| format!("{}:{}", c.ip, c.port))
            })
            .unwrap_or_default();
        let mut decided = None;
        let response =
            egui::Modal::new(egui::Id::unique("confirm-profile-switch")).show(ctx, |ui| {
                ui.set_max_width(420.);
                ui.heading("Switch Profile while connected?");
                ui.label(format!(
                    "Tables and dashboards will address {device} through {name}'s maps. \
                 Make sure this Profile describes this device."
                ));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    let cancel = ui.button("Cancel");
                    if ui.memory(|m| m.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        decided = Some(false);
                    }
                    if ui
                        .button(RichText::new("Switch").color(colors::role(ui, Role::Warn)))
                        .clicked()
                    {
                        decided = Some(true);
                    }
                });
            });
        if response.should_close() {
            decided.get_or_insert(false);
        }
        match decided {
            Some(true) => {
                // Takes effect in this frame, after the check above.
                self.saved.active = id;
                self.pending_profile = None;
                self.touched = true;
            }
            Some(false) => self.pending_profile = None,
            None => {}
        }
    }
    /// Warns when the active Profile is not marked for the connected board,
    /// and offers the Profile that is.
    fn board_warning(&mut self, ui: &mut egui::Ui) {
        let Some(board) = self.session.board_type() else {
            return;
        };
        let active = &self.saved.profiles[self.profile_index()];
        if active.suits_board(board) {
            return;
        }
        let board_name = active.board_type_name(board);
        // Only a Profile that names this board is a suggestion.
        let matching: Vec<(String, String)> = self
            .saved
            .profiles
            .iter()
            .filter(|p| p.board_types.contains(&board))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let warn = colors::role(ui, Role::Warn);
        let (label, hint) = match matching.as_slice() {
            [(_, name)] => (
                format!("{} Switch to {name}", icons::WARNING),
                format!(
                    "{} is not marked for this device's board ({board_name}). {name} is.",
                    active.name
                ),
            ),
            _ => (
                format!("{} Profile mismatch", icons::WARNING),
                format!(
                    "{} is not marked for this device's board ({board_name}). \
                     Addresses may not mean what this Profile says. Open Profiles to choose \
                     another or change its board types.",
                    active.name
                ),
            ),
        };
        let clicked = ui
            .add(
                egui::Button::new(RichText::new(label).color(warn))
                    .stroke(egui::Stroke::new(1_f32, warn.gamma_multiply(0.5))),
            )
            .on_hover_text(hint)
            .clicked();
        if clicked {
            match matching.as_slice() {
                [(id, _)] => {
                    self.saved.active = id.clone();
                    self.touched = true;
                }
                _ => self.profiles_open = true,
            }
        }
    }
    /// Returns true when the panel should close.
    fn connection_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let mut close = false;
        let palette = theme::of(ui);
        ui.label(theme::caption(ui, "Connect"));
        ui.horizontal(|ui| {
            let address = ui.add(
                egui::TextEdit::singleline(&mut self.saved.preferences.last_ip)
                    .hint_text("IP or IP:port")
                    .desired_width(190.),
            );
            let p = &mut self.saved.preferences;
            let before = p.udp;
            controls::segmented(ui, &mut p.udp, &[(false, "TCP"), (true, "UDP")]);
            if p.udp != before {
                // The other transport of a discovered device has its own port.
                let s = &self.session;
                let mut devices = s.devices.iter();
                if let Some(d) = devices.find(|d| s.stored_address(d, before) == p.last_ip) {
                    p.last_ip = s.stored_address(d, p.udp);
                }
            }
            let enter = address.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .add_enabled(!self.session.busy, controls::primary(ui, "Connect"))
                .clicked()
                || enter)
                && !self.session.busy
            {
                let address = self.saved.preferences.last_ip.clone();
                self.session
                    .connect_to(&address, self.saved.preferences.udp);
                close = true;
            }
            if ui
                .add_enabled(!self.session.busy, egui::Button::new("+ Control"))
                .on_hover_text("Connect, then take Control")
                .clicked()
            {
                let address = self.saved.preferences.last_ip.clone();
                self.session
                    .connect_and_control(&address, self.saved.preferences.udp);
                close = true;
            }
        });
        if let Some(summary) = self
            .session
            .connection
            .as_ref()
            .map(|c| format!("{}:{} · {:?}", c.ip, c.port, c.interface_type))
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(summary).monospace().color(palette.text_weak));
                if ui.button("Disconnect").clicked() {
                    self.session.send(Action::Disconnect);
                    close = true;
                }
            });
        }
        if !self.saved.preferences.recent.is_empty() {
            ui.add_space(6.);
            ui.label(theme::caption(ui, "Recent"));
            let mut chosen = None;
            for device in &self.saved.preferences.recent {
                ui.horizontal(|ui| {
                    let label = match &device.name {
                        Some(name) => format!("{name}  {}", device.address),
                        None => device.address.clone(),
                    };
                    if ui
                        .add_enabled(!self.session.busy, egui::Button::new(label).frame(false))
                        .on_hover_text("Connect")
                        .clicked()
                    {
                        chosen = Some((device.clone(), false));
                    }
                    ui.label(
                        RichText::new(if device.udp { "UDP" } else { "TCP" })
                            .small()
                            .color(palette.text_weak),
                    );
                    if ui
                        .add_enabled(!self.session.busy, egui::Button::new("+ Control").small())
                        .on_hover_text("Connect, then take Control")
                        .clicked()
                    {
                        chosen = Some((device.clone(), true));
                    }
                });
            }
            if let Some((device, control)) = chosen {
                self.saved.preferences.last_ip = device.address.clone();
                self.saved.preferences.udp = device.udp;
                if control {
                    self.session
                        .connect_and_control(&device.address, device.udp);
                } else {
                    self.session.connect_to(&device.address, device.udp);
                }
                close = true;
            }
        }
        ui.add_space(6.);
        ui.horizontal(|ui| {
            ui.label(theme::caption(ui, "Devices on this network"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.session.scanning,
                        egui::Button::new(if self.session.scanning {
                            "Scanning…"
                        } else {
                            "Scan"
                        }),
                    )
                    .clicked()
                {
                    self.session.scan();
                }
            });
        });
        if self.session.devices.is_empty() {
            ui.label(
                RichText::new(if self.session.scanning {
                    "Listening for replies…"
                } else if self.session.unanswered.is_some() {
                    SCAN_HINT
                } else {
                    "No devices found yet. Scan, or enter an address above."
                })
                .color(palette.text_weak),
            );
            self.scan_question(ui);
            return close;
        }
        let profile = &self.saved.profiles[self.profile_index()];
        egui::Grid::new("discovered-devices")
            .num_columns(4)
            .striped(true)
            .spacing([14., 4.])
            .show(ui, |ui| {
                for heading in ["Device", "Address", "Board", "Firmware"] {
                    ui.label(theme::caption(ui, heading));
                }
                ui.end_row();
                for device in &self.session.devices {
                    let selected = self
                        .saved
                        .preferences
                        .last_ip
                        .split(':')
                        .next()
                        .is_some_and(|ip| ip == device.ip_address);
                    let row = ui
                        .selectable_label(selected, &device.board_name)
                        .on_hover_text(format!(
                            "MAC {} · ID {} · TCP {} / UDP {}\nDouble-click to connect",
                            device.mac_address, device.device_id, device.tcp_port, device.udp_port
                        ));
                    ui.horizontal(|ui| {
                        ui.monospace(&device.ip_address);
                        if let Some(claimed) = &device.claimed_ip {
                            ui.label(
                                RichText::new(icons::WARNING).color(colors::role(ui, Role::Warn)),
                            )
                            .on_hover_text(format!(
                                "This reply came from {} but reports {claimed}. \
                                 DSHub connects to {}.",
                                device.ip_address, device.ip_address
                            ));
                        }
                    });
                    ui.label(profile.board_type_name(device.board_type));
                    ui.monospace(format!("0x{:04X}", device.firmware_version));
                    ui.end_row();
                    if row.clicked() || row.double_clicked() {
                        let p = &mut self.saved.preferences;
                        p.last_ip = self.session.stored_address(device, p.udp);
                    }
                    if row.double_clicked() {
                        let p = &self.saved.preferences;
                        // Borrow ends before connecting.
                        close = true;
                        self.pending_connect = Some((p.last_ip.clone(), p.udp));
                    }
                }
            });
        if let Some((address, udp)) = self.pending_connect.take() {
            self.session.connect_to(&address, udp);
        }
        close
    }
    /// After a scan with no reply: the offer to query all addresses of one
    /// network, and the question with the risk.
    fn scan_question(&mut self, ui: &mut egui::Ui) {
        let networks = match &self.session.unanswered {
            Some(networks) if !networks.is_empty() => networks.clone(),
            _ => {
                self.scan_network = None;
                return;
            }
        };
        ui.add_space(4.);
        let Some(selected) = &mut self.scan_network else {
            ui.label("Enter the address above, or query all addresses of a network.");
            if ui.button("Query all addresses…").clicked() {
                self.scan_network = Some(0);
            }
            return;
        };
        *selected = (*selected).min(networks.len() - 1);
        for (i, network) in networks.iter().enumerate() {
            ui.radio_value(selected, i, network.to_string());
        }
        let network = networks[*selected].clone();
        ui.horizontal_top(|ui| {
            let warn = colors::role(ui, Role::Warn);
            ui.label(RichText::new(icons::WARNING).color(warn));
            ui.add(egui::Label::new(RichText::new(SCAN_RISK).color(warn)).wrap());
        });
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                self.scan_network = None;
            }
            let text = format!("Query {} addresses", network.hosts().len());
            if ui.button(text).clicked() {
                self.scan_network = None;
                self.session.scan_network(network);
            }
        });
    }
    fn profile_controls(&mut self, ui: &mut egui::Ui) {
        let index = self.profile_index();
        egui::ComboBox::from_id_salt("profile")
            .selected_text(&self.saved.profiles[index].name)
            .width(170.)
            .show_ui(ui, |ui| {
                for p in &self.saved.profiles {
                    ui.selectable_value(&mut self.saved.active, p.id.clone(), &p.name);
                }
                ui.separator();
                if ui.button("Manage Profiles…").clicked() {
                    self.profiles_open = true;
                }
            });
        ui.label(theme::caption(ui, "Profile"));
        let review_count = review::count(
            &self.saved.profiles[self.profile_index()],
            &self.saved.series,
        );
        if review_count > 0
            && ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("{} {review_count} to review", icons::WARNING))
                            .color(colors::role(ui, Role::Warn)),
                    )
                    .stroke(egui::Stroke::new(
                        1_f32,
                        colors::role(ui, Role::Warn).gamma_multiply(0.5),
                    )),
                )
                .on_hover_text("Map changes moved or replaced bound entries")
                .clicked()
        {
            self.review_open = true;
        }
    }
    fn profile_manager(&mut self, ui: &mut egui::Ui) {
        let palette = theme::of(ui);
        let mut remove = None;
        let mut duplicate = None;
        let mut create = false;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(220.);
                ui.label(theme::caption(ui, "Profiles"));
                egui::ScrollArea::vertical()
                    .max_height(260.)
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                            for p in &self.saved.profiles {
                                let mut text = egui::text::LayoutJob::default();
                                RichText::new(&p.name).append_to(
                                    &mut text,
                                    ui.style(),
                                    egui::FontSelection::Default,
                                    egui::Align::Center,
                                );
                                if p.is_default {
                                    RichText::new("   bundled")
                                        .small()
                                        .color(palette.text_weak)
                                        .append_to(
                                            &mut text,
                                            ui.style(),
                                            egui::FontSelection::Default,
                                            egui::Align::Center,
                                        );
                                }
                                if ui
                                    .selectable_label(self.saved.active == p.id, text)
                                    .clicked()
                                {
                                    self.saved.active = p.id.clone();
                                }
                            }
                        });
                    });
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    if ui
                        .button("New")
                        .on_hover_text(
                            "Create an empty Profile with the protocol's system registers",
                        )
                        .clicked()
                    {
                        create = true;
                    }
                    if ui.button("Import…").clicked() {
                        self.session.pick_file(
                            ImportTarget::Profile,
                            "DSHub Profile",
                            &["dshub-profile", "json"],
                        );
                    }
                });
            });
            ui.add_space(16.);
            ui.vertical(|ui| {
                let i = self.profile_index();
                ui.label(theme::caption(ui, "Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.saved.profiles[i].name)
                        .hint_text("Profile name")
                        .desired_width(260.),
                )
                .on_hover_text("Rename the selected Profile");
                let name = self.saved.profiles[i].name.trim().to_string();
                if name.is_empty() {
                    ui.colored_label(colors::role(ui, Role::Warn), "A Profile needs a name.");
                } else if self
                    .saved
                    .profiles
                    .iter()
                    .enumerate()
                    .any(|(j, p)| j != i && p.name.trim() == name)
                {
                    ui.colored_label(
                        colors::role(ui, Role::Warn),
                        "Another Profile already has this name.",
                    );
                }
                ui.add_space(6.);
                let p = &self.saved.profiles[i];
                egui::Grid::new("profile-summary")
                    .num_columns(2)
                    .spacing([16., 4.])
                    .show(ui, |ui| {
                        for (label, count) in [
                            ("Registers", p.parsed(Space::Register).entries.len()),
                            ("Parameters", p.parsed(Space::Parameter).entries.len()),
                            (
                                "System registers",
                                p.parsed(Space::SysRegister).entries.len(),
                            ),
                            ("Commands", p.commands().len()),
                            ("Dashboards", p.dashboards.len()),
                        ] {
                            ui.label(RichText::new(label).color(palette.text_weak));
                            ui.monospace(count.to_string());
                            ui.end_row();
                        }
                    });
                ui.add_space(6.);
                ui.label(theme::caption(ui, "Board types"));
                let boards = self.saved.profiles[i].board_type_list();
                let chosen = &mut self.saved.profiles[i].board_types;
                let summary = if chosen.is_empty() {
                    "Any board".to_string()
                } else {
                    boards
                        .iter()
                        .filter(|(id, _)| chosen.contains(id))
                        .map(|(_, name)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                ui.menu_button(summary, |ui| {
                    if boards.is_empty() {
                        ui.weak("The board types map defines none (Map Editor).");
                    }
                    for (id, name) in &boards {
                        let mut on = chosen.contains(id);
                        if ui.checkbox(&mut on, format!("{name} ({id})")).changed() {
                            if on {
                                chosen.push(*id);
                                chosen.sort_unstable();
                            } else {
                                chosen.retain(|b| b != id);
                            }
                        }
                    }
                })
                .response
                .on_hover_text(
                    "DSHub warns when a connected device reports a board type not ticked here. \
                     With none ticked the Profile suits any board.",
                );
                let p = &self.saved.profiles[i];
                ui.add_space(4.);
                ui.label(
                    RichText::new("Maps, metadata, commands and dashboards belong to the Profile.")
                        .small()
                        .color(palette.text_weak),
                );
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if ui.button("Duplicate").clicked() {
                        duplicate = Some(i);
                    }
                    if ui.button("Export…").clicked() {
                        self.session.export(
                            serde_json::to_string_pretty(&p.export()).unwrap(),
                            &format!("{}.dshub-profile", p.name),
                            "dshub-profile",
                        );
                    }
                    // Any Profile may be deleted except the last one.
                    if self.saved.profiles.len() > 1 {
                        if controls::confirm_button(ui, &p.id, "Delete") {
                            remove = Some(i);
                        }
                    } else {
                        ui.add_enabled(false, egui::Button::new("Delete"))
                            .on_disabled_hover_text("The last Profile cannot be deleted");
                    }
                });
            });
        });
        if let Some(i) = duplicate {
            let mut p = self.saved.profiles[i].clone();
            p.id = unique_id();
            p.name = unique_name(&format!("{} Copy", p.name), &self.saved.profiles);
            p.is_default = false;
            self.saved.active = p.id.clone();
            self.saved.profiles.push(p);
        }
        if create {
            let mut p = Profile::template();
            p.name = unique_name("New Profile", &self.saved.profiles);
            self.saved.active = p.id.clone();
            self.saved.profiles.push(p);
        }
        if let Some(i) = remove {
            let removed = self.saved.profiles.remove(i);
            self.saved.profile_sessions.remove(&removed.id);
            if !self
                .saved
                .profiles
                .iter()
                .any(|p| p.id == self.saved.active)
            {
                self.saved.active = self.saved.profiles[0].id.clone();
            }
        }
    }
    fn preferences(&mut self, ui: &mut egui::Ui) {
        controls::segmented(
            ui,
            &mut self.settings_tab,
            &[
                (0, "General"),
                (1, "Connection"),
                (2, "Data"),
                (3, "Activity log"),
            ],
        );
        ui.add_space(8.);
        let p = &mut self.saved.preferences;
        let before = p.log_settings.clone();
        let grid = |ui: &mut egui::Ui, id: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Grid::new(id)
                .num_columns(2)
                .spacing([16., 8.])
                .min_col_width(150.)
                .show(ui, add);
        };
        match self.settings_tab {
            0 => grid(ui, "prefs-general", &mut |ui| {
                ui.label("Theme");
                controls::segmented(ui, &mut p.dark, &[(true, "Dark"), (false, "Light")]);
                ui.end_row();
                ui.label("Interface scale")
                    .on_hover_text("Size of text and controls. Ctrl + and Ctrl − also change it.");
                egui::ComboBox::from_id_salt("interface-scale")
                    .selected_text(format!("{:.0} %", p.scale * 100.))
                    .show_ui(ui, |ui| {
                        for scale in [0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2.] {
                            ui.selectable_value(
                                &mut p.scale,
                                scale,
                                format!("{:.0} %", scale * 100.),
                            );
                        }
                    });
                ui.end_row();
            }),
            1 => grid(ui, "prefs-connection", &mut |ui| {
                ui.label("On startup");
                ui.vertical(|ui| {
                    ui.checkbox(&mut p.auto_scan, "Scan the network");
                    ui.checkbox(&mut p.auto_connect, "Connect to the last device");
                });
                ui.end_row();
                ui.label("Connection attempts");
                ui.add(egui::DragValue::new(&mut p.auto_connect_retries).range(1..=10));
                ui.end_row();
                ui.label("Delay between attempts");
                ui.add(
                    egui::DragValue::new(&mut p.auto_connect_retry_delay)
                        .range(500..=10000)
                        .suffix(" ms"),
                );
                ui.end_row();
                ui.label("Request rate limit")
                    .on_hover_text("Maximum device requests per second. 0 removes the limit.");
                ui.add(
                    egui::DragValue::new(&mut p.log_settings.request_rate_limit)
                        .range(0..=10000)
                        .custom_formatter(|v, _| {
                            if v == 0. {
                                "unlimited".into()
                            } else {
                                format!("{v} / s")
                            }
                        }),
                );
                ui.end_row();
                ui.label("Default ports").on_hover_text(
                    "DSHub uses these ports for the scan, for an address with no port and for \
                     an empty stream address. Change them if your devices have other ports.",
                );
                ui.horizontal(|ui| {
                    for (name, port, use_of) in [
                        ("TCP", &mut p.ports.tcp, "Data over TCP"),
                        ("UDP", &mut p.ports.udp, "Data over UDP, and the scan"),
                        ("Stream", &mut p.ports.stream, "The sample stream, over UDP"),
                    ] {
                        ui.label(name);
                        ui.add(egui::DragValue::new(port).range(1..=u16::MAX))
                            .on_hover_text(use_of);
                    }
                    let default = crate::types::Ports::default();
                    if ui
                        .add_enabled(p.ports != default, egui::Button::new("Reset"))
                        .on_hover_text("Use the default ports of the datastream library")
                        .clicked()
                    {
                        p.ports = default;
                    }
                });
                ui.end_row();
            }),
            2 => grid(ui, "prefs-data", &mut |ui| {
                ui.label("Widget sampling time");
                ui.add(
                    egui::DragValue::new(&mut p.poll_ms)
                        .range(50..=5000)
                        .suffix(" ms"),
                )
                .on_hover_text(
                    "How often dashboard widgets read their entries. A Mini Plot sets its own.",
                );
                ui.end_row();
                ui.label("Plot sampling time");
                ui.add(
                    egui::DragValue::new(&mut p.plot_poll_ms)
                        .range(50..=5000)
                        .suffix(" ms"),
                )
                .on_hover_text("How often Plot traces are read. Each Plot can set its own.");
                ui.end_row();
                ui.label("Plot window");
                ui.add(
                    egui::DragValue::new(&mut p.time_span)
                        .range(1.0..=panes::MAX_SPAN)
                        .suffix(" s"),
                );
                ui.end_row();
                ui.label("Samples kept per trace");
                ui.add(egui::DragValue::new(&mut p.max_points).range(100..=100000))
                    .on_hover_text(
                        "At least this many; more are kept when a Plot window needs them, \
                         up to two million",
                    );
                ui.end_row();
                ui.label("Plot statistics decimals");
                ui.add(egui::DragValue::new(&mut p.stats_decimals).range(2..=10))
                    .on_hover_text(
                        "Decimals in a Plot's statistics table, so its columns keep their width. \
                         A narrow pane shows fewer, down to 2.",
                    );
                ui.end_row();
                ui.label("Dashboard numbers");
                ui.checkbox(&mut p.group_digits, "Group digits in threes")
                    .on_hover_text("1 234 567 instead of 1234567; inputs are never grouped");
                ui.end_row();
            }),
            _ => grid(ui, "prefs-log", &mut |ui| {
                let l = &mut p.log_settings;
                ui.label("Record");
                ui.vertical(|ui| {
                    ui.checkbox(&mut l.enable_connection_logs, "Connection events");
                    ui.checkbox(&mut l.enable_register_logs, "Register events");
                    ui.checkbox(&mut l.enable_parameter_logs, "Parameter events");
                    ui.checkbox(&mut l.enable_auto_refresh_logs, "Polling events");
                    ui.checkbox(&mut l.enable_plotting_logs, "Plot events");
                    ui.checkbox(&mut l.enable_packet_logs, "Packet hex dumps");
                });
                ui.end_row();
                ui.label("Retention");
                ui.add(
                    egui::DragValue::new(&mut l.max_log_count)
                        .range(100..=10000)
                        .suffix(" entries"),
                );
                ui.end_row();
                ui.label("Diagnostics");
                if ui
                    .button("Open log folder")
                    .on_hover_text(
                        "Warnings, errors and crash reports are kept here for support requests",
                    )
                    .clicked()
                {
                    if let Err(e) = crate::diagnostics::open_log_dir() {
                        log::warn!("{e}");
                    }
                }
                ui.end_row();
            }),
        }
        // Every setting applies as soon as it changes.
        self.session.ports = p.ports;
        if p.log_settings != before {
            self.session
                .send(Action::LogSettings(p.log_settings.clone()));
        }
        ui.add_space(6.);
        ui.label(
            RichText::new("Changes apply immediately.")
                .small()
                .color(theme::of(ui).text_weak),
        );
    }
    fn workspaces(&mut self, ui: &mut egui::Ui) {
        let palette = theme::of(ui);
        ui.label(theme::caption(ui, "Save the current layout"));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Workspace name")
                    .desired_width(220.),
            );
            if ui
                .add_enabled(!self.name.trim().is_empty(), controls::primary(ui, "Save"))
                .clicked()
            {
                self.saved.workspaces.push(Workspace {
                    id: unique_id(),
                    name: self.name.trim().to_string(),
                    profile_id: self.saved.active.clone(),
                    dock: self.saved.dock.clone(),
                    windows: self.saved.windows.clone(),
                    series_catalog: self.saved.series.clone(),
                });
                self.name.clear();
            }
        });
        ui.add_space(8.);
        ui.label(theme::caption(ui, "Saved for this Profile"));
        let mut remove = None;
        let mut any = false;
        egui::Grid::new("workspaces")
            .num_columns(3)
            .striped(true)
            .spacing([12., 4.])
            .show(ui, |ui| {
                for (i, w) in self
                    .saved
                    .workspaces
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.profile_id == self.saved.active)
                {
                    any = true;
                    ui.label(&w.name);
                    if ui.button("Restore").clicked() {
                        self.saved.dock = w.dock.clone();
                        self.saved.windows = w.windows.clone();
                        self.saved.series = w.series_catalog.clone();
                    }
                    if controls::confirm_button(ui, &w.id, "Delete") {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
        if !any {
            ui.label(RichText::new("None yet.").color(palette.text_weak));
        }
        if let Some(i) = remove {
            self.saved.workspaces.remove(i);
        }
    }
    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.review_open {
            let mut open = true;
            let index = self.profile_index();
            egui::Window::new("Binding review")
                .open(&mut open)
                .collapsible(false)
                .default_width(650.)
                .show(ctx, |ui| {
                    review::show(ui, &mut self.saved.profiles[index], &mut self.saved.series)
                });
            self.review_open = open;
        }
        if self.profiles_open {
            let mut open = true;
            egui::Window::new("Profiles")
                .open(&mut open)
                .default_width(640.)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| self.profile_manager(ui));
            self.profiles_open = open;
        }
        if self.settings_open {
            let mut open = true;
            egui::Window::new("Preferences")
                .open(&mut open)
                .default_width(420.)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| self.preferences(ui));
            self.settings_open = open;
        }
        if self.workspaces_open {
            let mut open = true;
            egui::Window::new("Workspaces")
                .open(&mut open)
                .default_width(420.)
                .collapsible(false)
                .show(ctx, |ui| self.workspaces(ui));
            self.workspaces_open = open;
        }
        if self.guide_open {
            egui::Window::new("DSHub")
                .open(&mut self.guide_open)
                .default_width(460.)
                .collapsible(false)
                .show(ctx, guide);
        }
        if let Some(error) = &self.load_error {
            let mut dismissed = false;
            egui::Modal::new(egui::Id::unique("load-error")).show(ctx, |ui| {
                ui.set_max_width(520.);
                ui.heading("Saved settings could not be read");
                ui.label(error);
                if ui.button("Continue").clicked() {
                    dismissed = true;
                }
            });
            if dismissed {
                self.load_error = None;
            }
        }
    }
}
fn guide(ui: &mut egui::Ui) {
    let palette = theme::of(ui);
    ui.label(theme::caption(ui, "Getting started"));
    for (step, title, text) in [
        ("1", "Connect", "Open the device menu in the toolbar. Scan the network or enter an address (IP or IP:port), choose TCP or UDP and connect."),
        ("2", "Take Control", "Writes and commands need Control on this connection. The toolbar shows who holds it."),
        ("3", "Inspect", "Registers, Parameters and System Registers list every entry of the Profile's maps. Type in the Write column and press Enter to write; select a row for the Inspector. Save values and Restore values keep chosen entries in a file and write them back by name."),
        ("4", "Monitor", "Plot traces from any entry: link Plots in time, average a trace, show Stats and place cursors over a span. Or build Dashboards; dashboard edits apply on Save, and Revert discards them. Map edits that move entries ask for binding review before widgets read or write again."),
        ("5", "Stream", "Open a Stream pane for a device that sends its samples over UDP. Describe reads the channels, and Start plots them. Lines stop at each loss. Record writes all samples to a raw file or a CSV file."),
        ("6", "Arrange", "Drag tabs to split panes. Right-click a tab to move it to its own window or focus it. Save layouts as Workspaces."),
    ] {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(step).monospace().color(palette.accent));
            ui.vertical(|ui| {
                ui.label(RichText::new(title).family(egui::FontFamily::Name(fonts::SEMIBOLD.into())));
                ui.label(RichText::new(text).color(palette.text_weak));
            });
        });
        ui.add_space(4.);
    }
    ui.label(theme::caption(ui, "Keyboard"));
    egui::Grid::new("guide-keys").num_columns(2).show(ui, |ui| {
        for (keys, action) in [
            (
                "Ctrl+K",
                "Command palette: panes, entries, commands, windows",
            ),
            ("/", "Focus the search field"),
            ("Ctrl+S", "Save the dashboard or map changes in view"),
            ("Ctrl +, Ctrl −", "Make the interface larger or smaller"),
            ("Ctrl+scroll", "Make the interface larger or smaller"),
            (
                "Scroll, Shift+scroll",
                "In a Plot: zoom the time axis, zoom the value axis",
            ),
            (
                "Enter, Esc",
                "In a Write field: Enter sends and keeps the field ready for the next value; Esc discards. Unsent values stay outlined",
            ),
            ("Esc", "Leave Focus mode"),
            (
                "Arrows, Alt+Arrows",
                "Dashboard editing: move the selection by a grid step or a point",
            ),
            ("Delete", "Dashboard editing: remove the selected widgets"),
            (
                "Ctrl+Z, Ctrl+Shift+Z",
                "Dashboard editing: undo and redo layout changes",
            ),
        ] {
            ui.label(RichText::new(keys).monospace().color(palette.accent));
            ui.label(RichText::new(action).color(palette.text_weak));
            ui.end_row();
        }
    });
    ui.separator();
    ui.label(
        RichText::new(format!(
            "DSHub {} · Rust and egui · MIT",
            env!("CARGO_PKG_VERSION")
        ))
        .small()
        .color(palette.text_weak),
    );
    egui::CollapsingHeader::new(theme::caption(ui, "Font licences")).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height(200.)
            .show(ui, |ui| {
                ui.label(RichText::new(fonts::LICENSE).small());
            });
    });
}
/// Temp-data key set by `/`; the first search field drawn takes focus.
pub(crate) const FOCUS_SEARCH: &str = "focus-search";
/// Temp-data key of the Ctrl+S request for the window `viewport`.
fn save_key(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique(("save-request", viewport))
}
/// Asks the window `viewport` to save its drafts in its next pass.
fn request_save(ctx: &egui::Context, viewport: egui::ViewportId) {
    ctx.data_mut(|d| d.insert_temp(save_key(viewport), true));
}
/// Removes the Ctrl+S request of the current window after it was used.
fn clear_save_request(ctx: &egui::Context) {
    let key = save_key(ctx.viewport_id());
    ctx.data_mut(|d| d.remove_temp::<bool>(key));
}
/// Whether Ctrl+S asks the current window to save its unsaved drafts in view.
pub(super) fn save_requested(ctx: &egui::Context) -> bool {
    let key = save_key(ctx.viewport_id());
    ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false)
}
/// How long a critical command's Confirm button must be held.
const HOLD_SECONDS: f64 = 1.5;
/// The pending device-action confirmation, shown modally in every viewport so it
/// appears wherever the operator is working and blocks other input until answered.
impl Desktop {
    /// Adds an imported Profile and makes it active; with `ask`, every
    /// widget that writes or sends a command asks first.
    fn add_imported(&mut self, mut p: Profile, notes: Vec<String>, ask: bool) {
        let mut text = format!(
            "Imported {}: {} dashboards, {} commands.",
            p.name,
            p.dashboards.len(),
            p.commands().len()
        );
        if ask {
            let asking = p.require_confirmation();
            text.push_str(&format!(
                " {asking} widgets that write or send commands now ask first; \
                 turn that off per widget once you have checked them."
            ));
        }
        for note in notes {
            text.push_str(&format!(" {note}."));
        }
        self.session.toast(Role::Info, text);
        self.saved.active = p.id.clone();
        self.saved.profiles.push(p);
        self.touched = true;
    }
    /// The choice for an imported Profile whose widgets act without asking.
    fn import_modal(&mut self, ctx: &egui::Context) {
        let Some((profile, _)) = &self.pending_import else {
            return;
        };
        let acting = profile.clone().require_confirmation();
        let name = profile.name.clone();
        let mut choice = None;
        let response = egui::Modal::new(egui::Id::unique("import-confirmation")).show(ctx, |ui| {
            ui.set_max_width(460.);
            ui.heading(format!("Import {name}"));
            ui.label(format!(
                "{acting} widgets in this Profile write values or send commands without \
                 asking first. A file's labels can hide what a widget really sends, so \
                 import it as is only if you trust where it came from."
            ));
            ui.add_space(8.);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    choice = Some(None);
                }
                if ui
                    .button("Ask before every write and command")
                    .on_hover_text("Each of those widgets asks first; turn it off per widget later")
                    .clicked()
                {
                    choice = Some(Some(true));
                }
                if ui
                    .button(RichText::new("Import as is").color(colors::role(ui, Role::Warn)))
                    .on_hover_text("Widgets keep the settings in the file")
                    .clicked()
                {
                    choice = Some(Some(false));
                }
            });
        });
        if response.should_close() {
            choice = Some(None);
        }
        if let Some(choice) = choice {
            let (p, notes) = self.pending_import.take().unwrap();
            match choice {
                Some(ask) => self.add_imported(p, notes, ask),
                None => self
                    .session
                    .toast(Role::Info, format!("Import of {name} cancelled.")),
            }
        }
    }
}
fn confirm_modal(ctx: &egui::Context, session: &mut Session) {
    let Some((message, action)) = session.confirm.clone() else {
        return;
    };
    let response = egui::Modal::new(egui::Id::unique("confirm-device-action")).show(ctx, |ui| {
        ui.set_max_width(420.);
        ui.heading(if session.confirm_hold {
            "Confirm critical command"
        } else {
            "Confirm device action"
        });
        ui.label(message);
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let cancel = ui.button("Cancel");
            if ui.memory(|m| m.focused().is_none()) {
                cancel.request_focus();
            }
            if cancel.clicked() {
                session.confirm = None;
            }
            let confirmed = if session.confirm_hold {
                controls::hold_button(ui, "Hold to confirm", HOLD_SECONDS)
            } else {
                ui.button(RichText::new("Confirm").color(colors::role(ui, Role::Warn)))
                    .clicked()
            };
            if confirmed {
                session.send(action);
                session.confirm = None;
            }
        });
    });
    // Esc or a click outside cancels.
    if response.should_close() {
        session.confirm = None;
    }
}
/// Applies the pane requests of a window pass to the layout: closed
/// windows, added and moved panes. A daughter window that has no panes
/// closes. Returns whether such a daughter window closed.
fn apply_pass(
    saved: &mut Saved,
    moved: Vec<PaneMove>,
    added: Vec<PaneRequest>,
    closed: Vec<String>,
) -> bool {
    for id in closed {
        if let Some(i) = saved.windows.iter().position(|w| w.id == id) {
            let window = saved.windows.remove(i);
            for (_, p) in window.dock.iter_all_tabs() {
                saved.dock.push_to_focused_leaf(p.clone());
            }
        }
    }
    for request in added {
        match request {
            PaneRequest::Open(pane) => saved.dock.push_to_focused_leaf(*pane),
            PaneRequest::Plot(id) => {
                let pane = saved
                    .dock
                    .iter_all_tabs()
                    .find(|(_, p)| p.kind == PaneKind::Plot)
                    .map(|(_, p)| p.clone());
                if let Some(pane) = pane {
                    if let Some((_, existing)) = saved
                        .dock
                        .iter_all_tabs_mut()
                        .find(|(_, p)| p.id == pane.id)
                    {
                        if !existing.plot_series.contains(&id) {
                            existing.plot_series.push(id);
                        }
                    }
                    if let Some(index) = saved.dock.find_tab(&pane) {
                        saved.dock.set_active_tab(index).ok();
                    }
                } else {
                    let mut pane = Pane::new(PaneKind::Plot);
                    pane.plot_series.push(id);
                    saved.dock.push_to_focused_leaf(pane);
                }
            }
        }
    }
    for request in moved {
        let dock = if request.source == "main" {
            Some(&mut saved.dock)
        } else {
            saved
                .windows
                .iter_mut()
                .find(|w| w.id == request.source)
                .map(|w| &mut w.dock)
        };
        let pane = dock.and_then(|dock| {
            dock.find_tab(&request.pane)
                .and_then(|index| dock.remove_tab(index))
        });
        let Some(pane) = pane else {
            continue;
        };
        match request.target.as_deref() {
            Some("main") => saved.dock.push_to_focused_leaf(pane),
            Some(target) => {
                if let Some(window) = saved.windows.iter_mut().find(|w| w.id == target) {
                    window.dock.push_to_focused_leaf(pane);
                } else {
                    saved.dock.push_to_focused_leaf(pane);
                }
            }
            None => saved.windows.push(NativeWindow {
                id: unique_id(),
                title: pane.kind.title().into(),
                dock: DockState::new(vec![pane]),
                position: None,
                size: default_window_size(),
            }),
        }
    }
    // A daughter whose last pane was closed or moved away closes itself.
    let before = saved.windows.len();
    saved
        .windows
        .retain(|w| w.dock.iter_all_tabs().next().is_some());
    saved.windows.len() != before
}
impl eframe::App for Desktop {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // The data intake runs here, so it continues while the main window
        // gets no frame (eframe then runs only `logic`).
        let drained = self.intake();
        #[cfg(feature = "native-smoke")]
        {
            self.drained = drained;
            smoke::probe::frame("logic", smoke::probe::now(), drained, 0.);
        }
        let _ = drained;
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        #[cfg(feature = "native-smoke")]
        let pass_started = smoke::probe::now();
        #[cfg(feature = "native-smoke")]
        smoke::probe::full_frame(ui, _frame);
        self.frame_count += 1;
        // A `/` of the last main pass applies until this pass. The daughter
        // windows draw in their own frames, after the main pass.
        // `/` with no search field in view does nothing.
        ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(FOCUS_SEARCH)));
        clear_save_request(ctx);
        if let Ok(path) = std::env::var("DSHUB_SCREENSHOT") {
            let after = std::env::var("DSHUB_SCREENSHOT_AFTER_FRAMES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(25);
            if self.frame_count > after && !self.screenshot_requested {
                #[cfg(feature = "native-smoke")]
                if std::env::var("DSHUB_SMOKE_SCENE").is_ok_and(|s| s != "stream") {
                    assert!(
                        self.session.connected(),
                        "native smoke test failed to connect to emulator"
                    );
                    assert!(
                        self.session.controlled(),
                        "native smoke test did not acquire control"
                    );
                }
                // The image arrives in a callback after the frame is drawn:
                // save it there, then close the window.
                let shot = ctx.clone();
                let path = path.clone();
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                        move |image| {
                            let bytes: Vec<u8> =
                                image.pixels().iter().flat_map(|p| p.to_array()).collect();
                            if let Err(e) = image::save_buffer(
                                &path,
                                &bytes,
                                image.width() as u32,
                                image.height() as u32,
                                image::ColorType::Rgba8,
                            ) {
                                log::error!("Cannot save the screenshot to {path}: {e}");
                            }
                            shot.send_viewport_cmd_to(
                                egui::ViewportId::ROOT,
                                egui::ViewportCommand::Close,
                            );
                            shot.request_repaint();
                        },
                    )),
                );
                self.screenshot_requested = true;
            }
        }
        self.touched |= edited(ctx);
        panes::save_plot_shots(ctx, &self.session);
        if let Some(c) = self
            .session
            .connection
            .as_ref()
            .filter(|_| self.session.connected())
        {
            let address = if c.ip.contains(':') {
                format!("[{}]:{}", c.ip, c.port)
            } else {
                format!("{}:{}", c.ip, c.port)
            };
            self.touched |= self.saved.preferences.remember(RecentDevice {
                address,
                udp: c.interface_type == crate::types::InterfaceType::Udp,
                name: c.device_name.clone(),
            });
        }
        // `App::logic` drained the backend events before this pass.
        self.session.begin_pass();
        // Interface scale: the preference drives egui's zoom, and a zoom made
        // with Ctrl +/− is kept as the preference.
        let scale = self.saved.preferences.scale.clamp(0.5, 3.);
        match self.applied_scale {
            Some(applied) if (applied - scale).abs() < 0.001 => {
                let current = ctx.zoom_factor();
                if (current - applied).abs() > 0.001 {
                    self.saved.preferences.scale = current;
                    self.applied_scale = Some(current);
                    self.touched = true;
                }
            }
            _ => {
                ctx.set_zoom_factor(scale);
                self.applied_scale = Some(scale);
            }
        }
        if self.applied_dark != Some(self.saved.preferences.dark) {
            theme::apply(ctx, self.saved.preferences.dark);
            self.applied_dark = Some(self.saved.preferences.dark);
        }
        if let Some(undo) = self.session.undo.take() {
            self.undo(undo);
        }
        while let Some(import) = self.session.take_import(&ImportTarget::Profile) {
            match import.and_then(|text| Profile::import_with_notes(&text)) {
                Ok((p, notes)) => {
                    // A file's dashboards can label a button anything, so
                    // widgets that act without asking need the user's say.
                    if p.clone().require_confirmation() > 0 {
                        self.pending_import = Some((p, notes));
                    } else {
                        self.add_imported(p, notes, false);
                    }
                }
                Err(e) => self.session.notice = e,
            }
        }
        self.chrome(ui);
        self.dialogs(ctx);
        self.import_modal(ctx);
        self.keyboard(ctx);
        // Changing Profile while connected re-addresses the same device
        // through other maps, so it is confirmed first. A Profile that was
        // deleted is simply left.
        if self.active_profile != self.saved.active
            && self.session.connected()
            && self
                .saved
                .profiles
                .iter()
                .any(|p| p.id == self.active_profile)
        {
            self.pending_profile = Some(std::mem::replace(
                &mut self.saved.active,
                self.active_profile.clone(),
            ));
        }
        self.confirm_profile_switch(ctx);
        if self.active_profile != self.saved.active {
            self.saved.profile_sessions.insert(
                self.active_profile.clone(),
                LayoutState {
                    dock: self.saved.dock.clone(),
                    windows: self.saved.windows.clone(),
                    series: self.saved.series.clone(),
                },
            );
            let layout = self
                .saved
                .profile_sessions
                .get(&self.saved.active)
                .cloned()
                .unwrap_or_else(|| LayoutState {
                    dock: default_dock(),
                    windows: vec![],
                    series: vec![],
                });
            self.saved.dock = layout.dock;
            self.saved.windows = layout.windows;
            self.saved.series = layout.series;
            self.active_profile = self.saved.active.clone();
            self.session.readings.clear();
            self.session.histories.clear();
            self.session.selection = None;
            self.session.confirm = None;
        }
        self.plot_wants();
        let destinations = self.destinations();
        let mut work = PassWork::default();
        {
            let i = self.profile_index();
            let Saved {
                profiles,
                preferences,
                series,
                dock,
                ..
            } = &mut self.saved;
            egui::CentralPanel::default().show(ui, |ui| {
                let mut viewer = panes::Viewer {
                    session: &mut self.session,
                    profile: &mut profiles[i],
                    prefs: preferences,
                    series,
                    moved: &mut work.moved,
                    added: &mut work.added,
                    window_id: "main",
                    destinations: &destinations,
                };
                draw_dock(ui, dock, "main-dock", &mut viewer);
            });
        }
        confirm_modal(ctx, &mut self.session);
        self.session.end_pass("main");
        // Window titles name the device and Profile, so several windows
        // stay identifiable in the task switcher.
        let context = self.title_context();
        let main_title = format!("DSHub — {context}");
        if ctx.input(|i| i.viewport().title.as_deref() != Some(main_title.as_str())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(main_title));
        }
        self.last_main_pass = Some(std::time::Instant::now());
        self.finish_pass(work);
        self.show_daughters(ctx, &context);
        self.session.sync();
        // After sync, so notices raised anywhere this frame show immediately.
        toasts::show(ctx, &mut self.session);
        // Backend events wake the interface themselves. Time alone changes only
        // staleness badges and acknowledgement timeouts, which need no more
        // than a slow tick. Screenshot runs keep a fast cadence to finish promptly.
        if std::env::var_os("DSHUB_SCREENSHOT").is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else if self.session.connected() || self.session.awaiting_outcome() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        #[cfg(feature = "native-smoke")]
        {
            let newest = smoke::probe::newest(&self.session, &self.saved.series, &self.saved.dock);
            let drained = std::mem::take(&mut self.drained);
            smoke::probe::frame("main", pass_started, drained, newest);
            smoke::probe::dump(&self.session);
        }
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if !(self.persist && self.touched) {
            return;
        }
        self.saved.profile_order = self.saved.profiles.iter().map(|p| p.id.clone()).collect();
        // Profiles go to their own files; if that fails they stay inline so
        // nothing is lost.
        let in_files = match &mut self.profile_files {
            Some(store) => match store.save(&self.saved.profiles) {
                Ok(()) => true,
                Err(e) => {
                    log::error!("Could not save Profile files: {e}");
                    false
                }
            },
            None => false,
        };
        let profiles = if in_files {
            std::mem::take(&mut self.saved.profiles)
        } else {
            vec![]
        };
        eframe::set_value(storage, STORAGE_KEY, &self.saved);
        if in_files {
            self.saved.profiles = profiles;
        }
        self.touched = false;
    }
    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(5)
    }
}
impl Desktop {
    /// Takes the backend events; returns how many there were.
    fn intake(&mut self) -> usize {
        let i = self.profile_index();
        self.session
            .drain(&self.saved.profiles[i], &self.saved.preferences)
    }
    /// The windows that a pane can move to.
    fn destinations(&self) -> Vec<(String, String)> {
        std::iter::once(("main".to_string(), "Main Window".to_string()))
            .chain(
                self.saved
                    .windows
                    .iter()
                    .map(|w| (w.id.clone(), w.title.clone())),
            )
            .collect()
    }
    /// The device and Profile names for the window titles.
    fn title_context(&self) -> String {
        let profile = &self.saved.profiles[self.profile_index()];
        match &self.session.connection {
            Some(c) => format!(
                "{} · {}",
                c.device_name.clone().unwrap_or_else(|| c.ip.clone()),
                profile.name
            ),
            None => profile.name.clone(),
        }
    }
    /// Subscribes the Plot traces of all windows and keeps their histories.
    fn plot_wants(&mut self) {
        self.layout_changed = false;
        let outer = std::mem::take(&mut self.session.interests);
        let outer_histories = std::mem::take(&mut self.session.history_wanted);
        let i = self.profile_index();
        let Saved {
            profiles,
            preferences: prefs,
            series,
            dock,
            windows,
            ..
        } = &mut self.saved;
        let plots = || {
            dock.iter_all_tabs()
                .chain(windows.iter().flat_map(|w| w.dock.iter_all_tabs()))
                .filter(|(_, p)| p.kind == PaneKind::Plot)
        };
        let wanted = plots()
            .flat_map(|(_, p)| {
                let ms = if p.plot_poll_ms > 0 {
                    p.plot_poll_ms
                } else {
                    prefs.plot_poll_ms
                };
                p.plot_series.iter().map(move |id| (id.clone(), ms))
            })
            .fold(
                std::collections::HashMap::<String, u64>::new(),
                |mut rates, (id, ms)| {
                    // A trace in several Plots is sampled as fast as the
                    // fastest of them asks.
                    let rate = rates.entry(id).or_insert(ms);
                    *rate = (*rate).min(ms);
                    rates
                },
            );
        // A trace belongs to the Plots that show it; one no Plot shows is
        // dropped. Workspaces keep their own copy of the trace list.
        series.retain(|s| wanted.contains_key(&s.id));
        // Keep as much history as the longest Plot window shows, with a
        // little room for the view to move.
        let longest = plots()
            .map(|(_, p)| {
                if p.plot_span > 0. {
                    p.plot_span
                } else {
                    prefs.time_span
                }
            })
            .fold(0., f64::max);
        self.session.keep_seconds = longest * 1.1;
        for s in series.iter() {
            self.session
                .interest(&s.binding, &profiles[i], wanted[&s.id]);
            self.session.want_history(&s.binding);
        }
        self.session.end_pass("plots");
        self.session.interests = outer;
        self.session.history_wanted = outer_histories;
    }
    /// The viewport id and builder of the daughter window `id`.
    fn daughter_viewport(
        &self,
        id: &str,
        context: &str,
    ) -> (egui::ViewportId, egui::ViewportBuilder) {
        let viewport = egui::ViewportId::from_hash_of(id);
        let Some(window) = self.saved.windows.iter().find(|w| w.id == id) else {
            return (viewport, egui::ViewportBuilder::default());
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(format!("DSHub · {} — {context}", window.title))
            .with_inner_size(window.size);
        if let Some(position) = window.position {
            builder = builder.with_position(position);
        }
        (viewport, builder)
    }
    /// Draws the daughter window `id` in `viewport_ui`.
    fn daughter_pass(
        &mut self,
        id: &str,
        viewport_ui: &mut egui::Ui,
        context: &str,
        destinations: &[(String, String)],
        work: &mut PassWork,
    ) {
        let Some(wi) = self.saved.windows.iter().position(|w| w.id == id) else {
            return;
        };
        self.session.begin_pass();
        let pi = self.profile_index();
        let Saved {
            profiles,
            preferences: prefs,
            series,
            windows,
            ..
        } = &mut self.saved;
        let window = &mut windows[wi];
        let ctx = &viewport_ui.ctx().clone();
        let title = format!("DSHub · {} — {context}", window.title);
        if ctx.input(|i| i.viewport().title.as_deref() != Some(title.as_str())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        let (root, root_monitor) = ctx.input_for(egui::ViewportId::ROOT, |i| {
            (i.viewport().outer_rect, i.viewport().monitor_size.is_some())
        });
        // A window restored onto a monitor that is gone reports no
        // current monitor; bring it next to the main window. Checked
        // once per window, and only where the platform reports
        // monitors at all (the main window has one).
        let checked = egui::Id::unique(("monitor-checked", &window.id));
        let placed = ctx.input(|i| i.viewport().outer_rect.is_some());
        if placed && !ctx.data(|d| d.get_temp::<bool>(checked).unwrap_or(false)) {
            ctx.data_mut(|d| d.insert_temp(checked, true));
            let lost = ctx.input(|i| i.viewport().monitor_size.is_none());
            if let Some(root) = root.filter(|_| lost && root_monitor) {
                let position = root.min + egui::vec2(40., 40.);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
                window.position = Some([position.x, position.y]);
            }
        }
        // Test switch: close the window as its close button does.
        #[cfg(feature = "native-smoke")]
        if smoke::probe::close_requested(id) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        panes::save_plot_shots(ctx, &self.session);
        let geometry = (window.size, window.position);
        ctx.input(|i| {
            if let Some(rect) = i.viewport().inner_rect {
                window.size = [rect.width(), rect.height()];
            }
            if let Some(rect) = i.viewport().outer_rect {
                window.position = Some([rect.min.x, rect.min.y]);
            }
        });
        work.touched |= edited(ctx) || geometry != (window.size, window.position);
        if ctx.input(|i| i.viewport().close_requested()) {
            work.closed.push(id.to_string());
        }
        // A torn-off window has no top bar of its own, so it shows
        // the shared device state in a strip of its own.
        egui::Panel::top(egui::Id::unique(("window-state", &window.id)))
            .frame(
                egui::Frame::new()
                    .fill(theme::of(viewport_ui).surface)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(viewport_ui, |ui| {
                if device_strip(ui, &self.session) {
                    work.added
                        .push(PaneRequest::Open(Box::new(Pane::new(PaneKind::Log))));
                }
            });
        egui::CentralPanel::default().show(viewport_ui, |ui| {
            let mut viewer = panes::Viewer {
                session: &mut self.session,
                profile: &mut profiles[pi],
                prefs,
                series,
                moved: &mut work.moved,
                added: &mut work.added,
                window_id: id,
                destinations,
            };
            draw_dock(ui, &mut window.dock, id, &mut viewer);
        });
        confirm_modal(ctx, &mut self.session);
        self.session.end_pass(id);
    }
    /// Applies the requests of a pass: closed windows, added and moved panes.
    fn finish_pass(&mut self, work: PassWork) {
        let PassWork {
            moved,
            added,
            closed,
            touched,
        } = work;
        // An edit can add a trace to a Plot, so it also asks for new subscriptions.
        self.layout_changed |=
            touched || !closed.is_empty() || !added.is_empty() || !moved.is_empty();
        self.touched |= touched || !closed.is_empty();
        self.touched |= apply_pass(&mut self.saved, moved, added, closed);
        if let Some(e) = self.session.stream.recording_failure() {
            self.session.toast(Role::Error, e);
        }
        // The stream stops with its pane, also after a change of the Workspace.
        if self.session.stream.started() && !has_pane(&self.saved, PaneKind::Stream) {
            if self.session.stream.recording() {
                self.session.toast(
                    Role::Warn,
                    "The recording of the stream ended, because the Stream pane is closed",
                );
            }
            self.session.stream.stop();
        }
        let windows = &self.saved.windows;
        self.session.retain_windows(|id| {
            matches!(id, "main" | "plots") || windows.iter().any(|w| w.id == id)
        });
    }
    /// Registers each daughter window as a deferred viewport. Each window
    /// then has its own frame, so the compositor paces it by itself, and a
    /// daughter draws while the main window gets no frame.
    fn show_daughters(&mut self, ctx: &egui::Context, context: &str) {
        let ids: Vec<String> = self.saved.windows.iter().map(|w| w.id.clone()).collect();
        for id in &ids {
            let (viewport, builder) = self.daughter_viewport(id, context);
            self.register_daughter(ctx, id, viewport, builder);
        }
        *self
            .live_viewports
            .lock()
            .unwrap_or_else(|e| e.into_inner()) =
            ids.iter().map(egui::ViewportId::from_hash_of).collect();
    }
    /// Registers the deferred viewport of the daughter window `id` in the
    /// current pass. The viewport becomes a child of the viewport of this pass.
    fn register_daughter(
        &self,
        ctx: &egui::Context,
        id: &str,
        viewport: egui::ViewportId,
        builder: egui::ViewportBuilder,
    ) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let id = id.to_string();
        ctx.show_viewport_deferred(viewport, builder, move |ui, _class| {
            let Some(desktop) = shared.upgrade() else {
                return;
            };
            // All viewports draw on the one UI thread, one after another,
            // so the lock is free here.
            let Ok(mut desktop) = desktop.try_lock() else {
                log::error!("The daughter window {id} found the application locked");
                return;
            };
            desktop.daughter_frame(&id, ui);
        });
    }
    /// One frame of the daughter window `id`. It does the work of the main
    /// pass that the window needs, because the main window may get no frame.
    fn daughter_frame(&mut self, id: &str, ui: &mut egui::Ui) {
        #[cfg(feature = "native-smoke")]
        let started = smoke::probe::now();
        let ctx = ui.ctx().clone();
        if !self.saved.windows.iter().any(|w| w.id == id) {
            // The window closed in its last frame, which made it its own
            // child. This pass does not register it, so egui removes the
            // viewport at the end of the pass and eframe closes the window.
            return;
        }
        let context = self.title_context();
        let (viewport, builder) = self.daughter_viewport(id, &context);
        let drained = self.intake();
        // The Plot subscriptions of a recent main pass are still correct,
        // unless a pass changed the layout after it.
        let fresh = !self.layout_changed
            && self
                .last_main_pass
                .is_some_and(|t| t.elapsed() < MAIN_PASS_FRESH);
        if !fresh {
            self.plot_wants();
        }
        let destinations = self.destinations();
        let mut work = PassWork::default();
        self.daughter_pass(id, ui, &context, &destinations, &mut work);
        // The key input came in the main window, so mark the saved draft here.
        work.touched |= save_requested(&ctx);
        clear_save_request(&ctx);
        self.finish_pass(work);
        self.session.sync();
        if !self.saved.windows.iter().any(|w| w.id == id) {
            // The window closed, or its last pane moved away. egui removes a
            // viewport only in a pass of its parent, and the main window may
            // get no frame. Thus the window registers itself as its own
            // child now, and its next frame removes it.
            self.register_daughter(&ctx, id, viewport, builder);
            ctx.request_repaint();
        }
        if self.session.connected() || self.session.awaiting_outcome() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        #[cfg(feature = "native-smoke")]
        if let Some(window) = self.saved.windows.iter().find(|w| w.id == id) {
            let newest = smoke::probe::newest(&self.session, &self.saved.series, &window.dock);
            smoke::probe::frame(id, started, drained, newest);
        }
        let _ = drained;
    }
}
/// The application that eframe runs. Deferred daughter windows draw in
/// frames of their own, so they reach the `Desktop` through a lock.
pub struct App {
    desktop: std::sync::Arc<std::sync::Mutex<Desktop>>,
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let desktop = std::sync::Arc::new(std::sync::Mutex::new(Desktop::new(cc)));
        Self::lock(&desktop).shared = Some(std::sync::Arc::downgrade(&desktop));
        Self { desktop }
    }
    /// SIGTERM ends the program as before, but it releases Control first. A
    /// hidden window gets no frame, so this does not need one.
    #[cfg(unix)]
    pub fn release_on_sigterm(&self) {
        use tokio::signal::unix::{signal, SignalKind};
        let desktop = Self::lock(&self.desktop);
        let app = desktop.session.app.clone();
        desktop.session._runtime.spawn(async move {
            let Ok(mut terminate) = signal(SignalKind::terminate()) else {
                return;
            };
            terminate.recv().await;
            let _ = crate::commands::disconnect_device(app.state()).await;
            // SAFETY: both calls take only constants. The default action ends
            // the process, so its parent sees the usual reason.
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_DFL);
                libc::raise(libc::SIGTERM);
            }
        });
    }
    fn lock(desktop: &std::sync::Mutex<Desktop>) -> std::sync::MutexGuard<'_, Desktop> {
        desktop.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl eframe::App for App {
    #[cfg(feature = "native-smoke")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        smoke::probe::pointer(input);
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        Self::lock(&self.desktop).logic(ctx, frame);
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        Self::lock(&self.desktop).ui(ui, frame);
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        Self::lock(&self.desktop).save(storage);
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let mut desktop = Self::lock(&self.desktop);
        desktop.session.stream.close();
        desktop.session.close();
    }
    fn auto_save_interval(&self) -> std::time::Duration {
        Self::lock(&self.desktop).auto_save_interval()
    }
}
impl PartialEq for Pane {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// True if a window has a pane of this kind.
fn has_pane(saved: &Saved, kind: PaneKind) -> bool {
    std::iter::once(&saved.dock)
        .chain(saved.windows.iter().map(|w| &w.dock))
        .any(|dock| dock.iter_all_tabs().any(|(_, p)| p.kind == kind))
}

fn draw_dock(
    ui: &mut egui::Ui,
    dock: &mut DockState<Pane>,
    id: &str,
    viewer: &mut panes::Viewer<'_>,
) {
    use egui_dock::TabViewer;
    if let Some((_, pane)) = dock.iter_all_tabs_mut().find(|(_, p)| p.focus) {
        ui.horizontal(|ui| {
            ui.heading(pane.kind.title());
            // Esc that closes a popup or leaves a text field stays with it.
            let idle = ui.memory(|m| m.focused().is_none()) && !ui.ctx().any_popup_open();
            if ui.button("Exit Focus · Esc").clicked()
                || (idle && ui.input(|i| i.key_pressed(egui::Key::Escape)))
            {
                pane.focus = false;
            }
        });
        ui.separator();
        viewer.ui(ui, pane);
        return;
    }
    DockArea::new(dock)
        .id(egui::Id::unique(id))
        .style(theme::dock_style(ui))
        // Tab context menus carry move/focus/duplicate; the per-leaf collapse
        // and close-all buttons only added clutter beside every tab bar.
        .show_leaf_collapse_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_inside(ui, viewer);
}

#[cfg(test)]
mod tests;

/// The device state strip of a torn-off window: the device, Control and
/// the write outcomes that need attention, from the one shared session.
/// Returns true when an outcome count was clicked.
fn device_strip(ui: &mut egui::Ui, session: &session::Session) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(controls::device_chip(ui, session))
            .on_hover_text("The connection is shared with the main window");
        if session.connected() {
            ui.separator();
            controls::control_segment(ui, session);
            clicked = controls::outcome_counts(ui, session);
        }
    });
    clicked
}
