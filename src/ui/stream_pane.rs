//! The Stream pane: the settings, the state and the plots of a data stream.
//!
//! The receiver is in `backend::stream`. This pane reads a [`Snapshot`] of its
//! samples in each frame and draws one mesh for each trace. All plots have the
//! same time axis: position / rate, in seconds.
use super::{
    colors, controls, icons,
    session::{ImportTarget, Session},
    table_fit, theme, Pane,
};
use crate::backend::stream::{
    protocol::{
        Descriptor, Mode, Refusal, SampleType, SourceState, Subscribe, DEFAULT_PORT, MAX_DECIMATION,
    },
    receiver::{self, Problem, Quiet, State, Stream, Timing, View, WANTED_BUFFER},
    record::{Conversion, Disk, Format, Outcome, Progress},
    store::{Break, Cause, Column, Columns, Snapshot},
};
use crate::model::{FlagLabel, Profile, Role, StreamFlags, ValueLabel};
use eframe::egui::{self, Color32, RichText};
use egui_plot::PlotTransform;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The key of the group with the flags. It is always the last one.
const FLAGS: &str = "Flags";
/// The time windows of the menu, in seconds.
const WINDOWS: [(f64, &str); 9] = [
    (0.01, "10 ms"),
    (0.1, "100 ms"),
    (1., "1 s"),
    (3., "3 s"),
    (10., "10 s"),
    (30., "30 s"),
    (60., "1 min"),
    (300., "5 min"),
    (600., "10 min"),
];
/// The shortest and the longest time window, in seconds.
const SPAN: std::ops::RangeInclusive<f64> = 0.000_2..=600.;
/// The space at the left of each plot, for the values and the lane names.
const GUTTER: f32 = 64.;
const LANE: f32 = 18.;
/// The newest values beside the names change after this time, in seconds.
/// Text that changes in each frame is slow, and nobody can read it.
const VALUES: f64 = 0.2;
const FILE_VERSION: u32 = 1;
/// The time between two frames of a recording or a conversion with no new data.
const REDRAW: std::time::Duration = std::time::Duration::from_millis(200);

/// What the layout keeps. It has no live data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// IP address, with or without a port. Empty: the connected device.
    pub address: String,
    pub source: u8,
    /// One bit for each channel that is not selected.
    pub skip: u32,
    pub mean: bool,
    pub decimation: u16,
    pub lease_ms: u16,
    /// Raw samples in memory, in seconds.
    pub raw_seconds: f64,
    /// The time window, in seconds.
    pub span: f64,
    /// The group of each channel that the user moved.
    pub moved: BTreeMap<String, String>,
    /// The channels with no trace in the plots.
    pub hidden: BTreeSet<String>,
    pub plots: BTreeMap<String, PlotSettings>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            address: String::new(),
            source: 1,
            skip: 0,
            mean: false,
            decimation: 1,
            lease_ms: 2000,
            raw_seconds: 30.,
            span: 1.,
            moved: BTreeMap::new(),
            hidden: BTreeSet::new(),
            plots: BTreeMap::new(),
        }
    }
}
impl Settings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlotSettings {
    pub hidden: bool,
    /// The height in points. `None`: the plots share the space of the pane.
    pub height: Option<f32>,
    /// The fixed range of the values. `None`: automatic.
    pub range: Option<[f64; 2]>,
}

type Waker = Arc<Mutex<Option<(egui::Context, egui::ViewportId)>>>;

/// Asks the window that shows the pane for one frame.
///
/// For a request with no delay, egui draws two frames.
fn wake_window(waker: &Waker) {
    let window = waker.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((ctx, viewport)) = window {
        ctx.request_repaint_after_for(std::time::Duration::from_millis(1), viewport);
    }
}

/// The stream and the view of the pane. The layout does not keep it.
pub struct Live {
    stream: Stream,
    /// The window that shows the pane. New data takes it out and asks this
    /// window for one frame, and the frame puts it back. Thus a pane that
    /// does not show gets no more frames.
    waker: Waker,
    /// The user started a stream, and did not stop it.
    started: bool,
    /// The data that the paused view shows.
    paused: Option<Snapshot>,
    /// The end of the view, in seconds, if it does not follow the new data.
    end: Option<f64>,
    columns: Columns,
    /// The width of the plots in the last frame, in points.
    width: f32,
    /// The place of the pointer in the plots: 0 is the left edge, 1 is the
    /// right edge. The time below it changes while the view moves.
    pointer: Option<f64>,
    /// The newest column of each trace, and when the pane read them.
    newest: (f64, Vec<Option<Column>>),
    cursors: Option<[f64; 2]>,
    dragged: Option<usize>,
    /// The automatic range of each plot.
    ranges: BTreeMap<String, [f64; 2]>,
    /// The bits of each channel that were high, for the time line in `line`.
    seen: BTreeMap<usize, u32>,
    line: u64,
    /// The source and the channel in the editor of the names.
    editor: Option<(String, String)>,
    /// Where the recordings go.
    pub folder: Option<PathBuf>,
    conversion: Option<Conversion>,
    /// The last recording ended with an error, and the user knows it.
    failure_told: bool,
    /// The user does not want to see the result of the last recording.
    result_hidden: bool,
    /// The raw file that the user selected for a conversion.
    picked: Arc<Mutex<Option<PathBuf>>>,
    runtime: tokio::runtime::Handle,
}
impl Live {
    pub fn new(runtime: &tokio::runtime::Handle) -> Self {
        let waker = Waker::default();
        let wake = waker.clone();
        let notify = move || {
            wake_window(&wake);
        };
        Self {
            stream: Stream::new(runtime, Timing::default(), notify),
            waker,
            started: false,
            paused: None,
            end: None,
            columns: Columns::default(),
            width: 900.,
            pointer: None,
            newest: (f64::NEG_INFINITY, vec![]),
            cursors: None,
            dragged: None,
            ranges: BTreeMap::new(),
            seen: BTreeMap::new(),
            line: 0,
            editor: None,
            folder: super::recording::dir(),
            conversion: None,
            failure_told: false,
            result_hidden: false,
            picked: Arc::default(),
            runtime: runtime.clone(),
        }
    }
    pub fn started(&self) -> bool {
        self.started
    }
    fn start(&mut self, settings: receiver::Settings) {
        self.started = true;
        self.paused = None;
        self.end = None;
        self.stream.start(settings);
    }
    /// True until the file of the recording is complete.
    pub fn recording(&self) -> bool {
        self.stream.recording().is_some_and(|r| r.running())
    }
    fn record(&mut self, format: Format) {
        let Some(folder) = &self.folder else { return };
        let time = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S");
        let path = folder.join(format!("stream-{time}.{}", format.extension()));
        self.stream.record(path, format, Disk::default());
        self.result_hidden = false;
        self.failure_told = false;
    }
    /// The error of the recording, one time. The pane shows it too, but it can
    /// be behind another tab.
    pub fn recording_failure(&mut self) -> Option<String> {
        if self.failure_told {
            return None;
        }
        let Outcome::Failed(e) = self.stream.recording()?.progress().outcome else {
            return None;
        };
        self.failure_told = true;
        Some(format!("The recording of the stream stopped: {e}"))
    }
    fn convert(&mut self, file: PathBuf) {
        self.conversion = Some(Conversion::new(file, Disk::default()));
    }
    fn converts(&self) -> bool {
        self.conversion
            .as_ref()
            .is_some_and(|c| c.progress().outcome == Outcome::Running)
    }
    /// The file of the last recording, if it can become a CSV.
    fn raw_file(&self) -> Option<PathBuf> {
        let progress = self.stream.recording()?.progress();
        let file = progress.files.first()?;
        let raw = file
            .extension()
            .is_some_and(|e| e == Format::Raw.extension());
        (raw && progress.outcome != Outcome::Running).then(|| file.clone())
    }
    fn pick_raw_file(&self) {
        let extension = Format::Raw.extension();
        let mut dialog = rfd::AsyncFileDialog::new().add_filter("Raw recording", &[extension]);
        if let Some(folder) = self.folder.as_ref().filter(|f| f.is_dir()) {
            dialog = dialog.set_directory(folder);
        }
        let (picked, waker) = (self.picked.clone(), self.waker.clone());
        self.runtime.spawn(async move {
            if let Some(file) = dialog.pick_file().await {
                *picked.lock().unwrap_or_else(|e| e.into_inner()) = Some(file.path().into());
                wake_window(&waker);
            }
        });
    }
    pub fn stop(&mut self) {
        self.started = false;
        self.stream.stop();
    }
    /// Stops the stream and waits until the device knows it.
    pub fn close(&mut self) {
        self.started = false;
        self.stream.close();
    }
    /// Starts all channels of the test device.
    #[cfg(feature = "native-smoke")]
    pub fn smoke(&mut self, port: u16) {
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        self.stream.describe(address);
        self.start(receiver::Settings {
            address,
            subscribe: Subscribe {
                source: 1,
                mode: Mode::Pick,
                decimation: 1,
                mask: 0xFFFF,
                lease_ms: 2000,
            },
            raw_seconds: 30.,
            wait_until_free: false,
        });
    }
    #[cfg(feature = "native-smoke")]
    pub fn smoke_record(&mut self, csv: bool) {
        self.record(if csv { Format::Csv } else { Format::Raw });
    }
    /// The number of files of a complete conversion.
    #[cfg(test)]
    pub fn converted(&self) -> Option<usize> {
        let p = self.conversion.as_ref()?.progress();
        (p.outcome == Outcome::Done).then_some(p.files.len())
    }
    #[cfg(test)]
    pub fn follows(&self) -> bool {
        self.end.is_none()
    }
    #[cfg(test)]
    pub fn view(&self) -> View {
        self.stream.view()
    }
}

/// The address of the stream: the text, or the address of the session.
fn address(text: &str, session: Option<&str>) -> Result<SocketAddr, String> {
    let text = text.trim();
    let text = if text.is_empty() {
        session.ok_or("Connect to a device, or enter the address of the stream")?
    } else {
        text
    };
    if let Ok(address) = text.parse::<SocketAddr>() {
        return if address.port() == 0 {
            Err("Port 0 is not possible".into())
        } else {
            Ok(address)
        };
    }
    text.parse::<IpAddr>()
        .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        .map_err(|_| format!("\"{text}\" is not an IP address, for example 192.168.1.10:2012"))
}

/// The settings for the receiver, or the reason why a start is not possible.
fn request(
    s: &Settings,
    address: SocketAddr,
    descriptor: Option<&Descriptor>,
) -> Result<receiver::Settings, &'static str> {
    let descriptor = descriptor.ok_or("Click Describe first: DSHub must know the channels")?;
    let mask = all_channels(descriptor) & !s.skip;
    if mask == 0 {
        return Err("Select one channel or more");
    }
    Ok(receiver::Settings {
        address,
        subscribe: Subscribe {
            source: descriptor.source.id,
            mode: if s.mean { Mode::Mean } else { Mode::Pick },
            decimation: s.decimation.clamp(1, MAX_DECIMATION),
            mask,
            lease_ms: s.lease_ms.clamp(500, 60_000),
        },
        raw_seconds: s.raw_seconds.clamp(1., 600.),
        wait_until_free: false,
    })
}
fn all_channels(descriptor: &Descriptor) -> u32 {
    u32::MAX
        .checked_shr(32u32.saturating_sub(descriptor.channels.len() as u32))
        .unwrap_or(0)
}

/// The channels of one plot, or the lanes of all U32 channels.
#[derive(Debug, PartialEq)]
struct Group {
    key: String,
    /// Positions in the list of the received channels.
    traces: Vec<usize>,
}
fn kind_name(kind: SampleType) -> &'static str {
    match kind {
        SampleType::I32 => "I32",
        SampleType::F32 => "F32",
        SampleType::U32 => "U32",
    }
}
/// The group of a channel: its own type and unit, or the choice of the user.
/// MEAN sends F32 in place of I32, but the group stays the same.
fn group_key(channel: &crate::backend::stream::protocol::Channel, s: &Settings) -> String {
    if channel.kind == SampleType::U32 {
        return FLAGS.into();
    }
    match s.moved.get(&channel.name) {
        Some(group) if group != FLAGS => group.clone(),
        _ if channel.unit.is_empty() => kind_name(channel.kind).into(),
        _ => format!("{} · {}", kind_name(channel.kind), channel.unit),
    }
}
fn groups(descriptor: &Descriptor, channels: &[usize], s: &Settings) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    for (i, channel) in channels.iter().enumerate() {
        let Some(channel) = descriptor.channels.get(*channel) else {
            continue;
        };
        let key = group_key(channel, s);
        match groups.iter_mut().find(|g| g.key == key) {
            Some(group) => group.traces.push(i),
            None => groups.push(Group {
                key,
                traces: vec![i],
            }),
        }
    }
    groups.sort_by_key(|g| g.key == FLAGS);
    groups
}

/// One lane: a named bit or field, or a bit with no name that was high.
#[derive(Debug, Clone, PartialEq)]
struct Lane {
    /// Position in the list of the received channels.
    trace: usize,
    label: FlagLabel,
}
fn lanes(trace: usize, labels: &[FlagLabel], seen: u32) -> Vec<Lane> {
    let named = labels.iter().fold(0, |all, l| all | l.mask());
    let mut lanes: Vec<FlagLabel> = labels.iter().filter(|l| l.mask() != 0).cloned().collect();
    lanes.extend(
        (0..32)
            .filter(|bit| seen & !named & 1 << bit != 0)
            .map(|bit| FlagLabel {
                bit,
                width: 1,
                label: format!("bit {bit}"),
                values: vec![],
            }),
    );
    lanes.sort_by_key(|l| l.bit);
    lanes
        .into_iter()
        .map(|label| Lane { trace, label })
        .collect()
}

/// A part of a lane with one value. `None`: the value changes in it.
#[derive(Debug, PartialEq)]
struct Run {
    from: f64,
    to: f64,
    value: Option<u32>,
}
/// Joins the columns of a lane. The columns are `width` positions wide.
fn runs(columns: &VecDeque<Column>, width: u64, label: &FlagLabel) -> Vec<Run> {
    let mut runs: Vec<Run> = vec![];
    let mut before = None;
    for c in columns {
        let (low, high) = (label.value(c.low as u32), label.value(c.high as u32));
        let value = (low == high).then_some(low);
        let (from, to) = ((c.cell * width) as f64, ((c.cell + 1) * width) as f64);
        let continues = c.joined && before == Some(c.cell);
        match runs.last_mut().filter(|r| continues && r.value == value) {
            Some(run) => run.to = to,
            None => runs.push(Run { from, to, value }),
        }
        before = Some(c.cell + 1);
    }
    runs
}

/// The lowest and the highest value of the traces, with a margin. The range
/// stays as it was while the data is in it and uses most of it, so noise does
/// not move the axis in each frame.
fn fit<'a>(columns: impl Iterator<Item = &'a Column>, before: Option<[f64; 2]>) -> [f64; 2] {
    let (low, high) = columns.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), c| {
        (low.min(c.low), high.max(c.high))
    });
    if !(low.is_finite() && high.is_finite()) {
        return before.unwrap_or([0., 1.]);
    }
    if let Some([a, b]) = before {
        if a <= low && high <= b && high - low >= (b - a) * 0.7 {
            return [a, b];
        }
    }
    let margin = if high > low {
        (high - low) * 0.08
    } else if high != 0. {
        high.abs() * 0.1
    } else {
        1.
    };
    [low - margin, high + margin]
}

/// The time line on the screen: positions to points.
struct Axis {
    left: f64,
    /// Points for each position.
    scale: f64,
}
impl Axis {
    fn new(to: &PlotTransform, rate: f64) -> Self {
        Self {
            left: f64::from(to.position_from_point_x(to.bounds().min()[0]))
                - to.bounds().min()[0] * to.dpos_dvalue_x(),
            scale: to.dpos_dvalue_x() / rate,
        }
    }
    fn x(&self, position: f64) -> f32 {
        (self.left + position * self.scale) as f32
    }
}

/// The mesh of one trace: for each column a bar from the lowest to the highest
/// sample. It starts at the last sample of the column before, so the trace has
/// no holes. The top and the bottom edge are soft.
fn trace_mesh(
    columns: &VecDeque<Column>,
    width: u64,
    axis: &Axis,
    to: &PlotTransform,
    colour: Color32,
) -> egui::Mesh {
    const HALF: f32 = 0.75; // half of the line width, in points
    const SOFT: f32 = 0.5; // half of the soft edge, in points
    const TALL: f32 = 12.; // in points
    let mut mesh = egui::Mesh::default();
    mesh.reserve_vertices(columns.len() * 8);
    mesh.reserve_triangles(columns.len() * 6);
    let frame = to.frame();
    // Values far outside the plot would lose their precision.
    let (low, scale) = (to.bounds().min()[1], to.dpos_dvalue_y());
    let bottom = f64::from(to.position_from_point_y(low));
    let y = |v: f64| {
        ((bottom + (v - low) * scale) as f32).clamp(frame.top() - 10., frame.bottom() + 10.)
    };
    let mut before: Option<(u64, f64)> = None;
    for c in columns {
        if c.low.is_nan() {
            before = None;
            continue;
        }
        let start = before
            .filter(|(cell, _)| c.joined && *cell == c.cell)
            .map_or(c.low, |(_, last)| last);
        before = (!c.last.is_nan()).then_some((c.cell + 1, c.last));
        let (top, bottom) = (y(c.high.max(start)), y(c.low.min(start)));
        let left = axis.x((c.cell * width) as f64);
        let right = axis.x(((c.cell + 1) * width) as f64);
        let first = mesh.vertices.len() as u32;
        // In a tall bar, soft edges are not visible.
        if bottom - top > TALL {
            for y in [top - HALF, bottom + HALF] {
                mesh.colored_vertex(egui::pos2(left, y), colour);
                mesh.colored_vertex(egui::pos2(right, y), colour);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 1, first + 3, first + 2);
            continue;
        }
        for (y, colour) in [
            (top - HALF - SOFT, Color32::TRANSPARENT),
            (top - HALF + SOFT, colour),
            (bottom + HALF - SOFT, colour),
            (bottom + HALF + SOFT, Color32::TRANSPARENT),
        ] {
            mesh.colored_vertex(egui::pos2(left, y), colour);
            mesh.colored_vertex(egui::pos2(right, y), colour);
        }
        for row in [0, 2, 4] {
            let k = first + row;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 3, k + 2);
        }
    }
    mesh
}

/// The lines of one trace with one sample in each column. A line stops at a
/// break and at a value that is not a number.
fn trace_lines(
    columns: &VecDeque<Column>,
    axis: &Axis,
    to: &PlotTransform,
) -> Vec<Vec<egui::Pos2>> {
    let frame = to.frame();
    let mut lines: Vec<Vec<egui::Pos2>> = vec![vec![]];
    for c in columns {
        if !c.joined || c.last.is_nan() {
            lines.push(vec![]);
        }
        if !c.last.is_nan() {
            let y = to
                .position_from_point_y(c.last)
                .clamp(frame.top() - 1e4, frame.bottom() + 1e4);
            if let Some(line) = lines.last_mut() {
                line.push(egui::pos2(axis.x(c.at as f64), y));
            }
        }
    }
    lines.retain(|l| !l.is_empty());
    lines
}

/// A value with five significant digits.
fn short(v: f64) -> String {
    if v.is_nan() {
        return "–".into();
    }
    if v == 0. {
        return "0".into();
    }
    if !(1e-4..1e7).contains(&v.abs()) {
        return format!("{v:.3e}");
    }
    let decimals = (4 - v.abs().log10().floor() as i32).clamp(0, 8) as usize;
    format!("{v:.decimals$}")
}
/// A length of time with a unit that fits.
fn duration(seconds: f64) -> String {
    let (value, unit) = match seconds.abs() {
        s if s < 1e-3 => (seconds * 1e6, "µs"),
        s if s < 1. => (seconds * 1e3, "ms"),
        s if s < 60. => (seconds, "s"),
        _ => (seconds / 60., "min"),
    };
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

fn refusal(r: Refusal) -> String {
    match r {
        Refusal::BadSource => "The device does not have this source".into(),
        Refusal::BadMask => "The device refused the channel selection".into(),
        Refusal::Full => "Another host uses the stream".into(),
        Refusal::BadVersion => "The device uses a different protocol version".into(),
        Refusal::NotSubscribed => "The device has no subscription of this host".into(),
        Refusal::BadDecimation => "The device refused the value of N".into(),
        Refusal::BadRequest => "The device could not read the request".into(),
        Refusal::Unknown(code) => format!("The device refused the request (status {code})"),
    }
}
/// The state as a role and a text.
fn state_text(view: &View) -> (Role, String) {
    let address = || view.address.map(|a| a.to_string()).unwrap_or_default();
    match &view.state {
        State::Stopped => (Role::Idle, "Stopped".into()),
        State::Starting => (Role::Info, "Starting…".into()),
        State::Streaming => (Role::Ok, "Streaming".into()),
        State::NoData(Quiet::Unknown) => (Role::Warn, "No data".into()),
        State::NoData(Quiet::Frozen) => (Role::Warn, "No data: source frozen".into()),
        State::NoData(Quiet::Stopped) => (Role::Warn, "No data: source stopped".into()),
        State::Reconnecting { attempt } => (Role::Warn, format!("Connection lost, try {attempt}")),
        State::WaitingUntilFree => (
            Role::Warn,
            "Another host uses the stream; DSHub tries again each 2 s".into(),
        ),
        State::Refused(r) => (Role::Error, refusal(*r)),
        State::NoAnswer => (Role::Error, format!("No answer from {}", address())),
        State::Lost => (
            Role::Error,
            "Connection lost; DSHub stopped its tries after 30 s".into(),
        ),
        State::Failed(e) => (Role::Error, format!("The network socket failed: {e}")),
    }
}
fn break_text(b: &Break, rate: f64) -> String {
    let time = duration((b.to - b.from) as f64 / rate);
    match b.cause {
        Cause::Lost {
            packets,
            frames,
            skipped,
        } => {
            let network = frames.saturating_sub(skipped);
            let mut text = format!("{frames} frames are missing ({time})");
            if network > 0 {
                text += &format!("\n{network} frames in {packets} lost packets");
            }
            if skipped > 0 {
                text += &format!("\n{skipped} frames that the device skipped");
            }
            text
        }
        Cause::Interrupted { frames } => {
            format!("DSHub subscribed again\n{frames} frames are missing ({time})")
        }
        Cause::Restarted => format!("The source started again\nAbout {time} without data"),
    }
}

/// The receive buffer that the application gets. Linux reports two times the
/// size, because it adds its own data.
fn usable_buffer(reported: usize) -> usize {
    if cfg!(target_os = "linux") {
        reported / 2
    } else {
        reported
    }
}

/// A file with the names of flags.
#[derive(Serialize, Deserialize)]
struct FlagFile {
    dshub_stream_flags: u32,
    flags: StreamFlags,
}
pub fn read_flags(text: &str) -> Result<StreamFlags, String> {
    let file: FlagFile = serde_json::from_str(text)
        .map_err(|e| format!("The file has no names of stream flags: {e}"))?;
    if file.dshub_stream_flags != FILE_VERSION {
        return Err(format!(
            "DSHub cannot read version {} of the stream flags",
            file.dshub_stream_flags
        ));
    }
    Ok(file.flags)
}

pub fn show(ui: &mut egui::Ui, p: &mut Pane, session: &mut Session, profile: &mut Profile) {
    // Before the pane reads the data: a change after this asks for a frame.
    *session
        .stream
        .waker
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((ui.ctx().clone(), ui.ctx().viewport_id()));
    if let Some(import) = session.take_import(&ImportTarget::StreamFlags) {
        match import.and_then(|text| read_flags(&text)) {
            Ok(flags) => {
                let count: usize = flags.values().map(BTreeMap::len).sum();
                for (source, channels) in flags {
                    profile
                        .stream_flags
                        .entry(source)
                        .or_default()
                        .extend(channels);
                }
                session.toast(
                    Role::Info,
                    format!("The Profile has the names of {count} flag channels"),
                );
            }
            Err(e) => session.toast(Role::Error, e),
        }
    }
    let view = session.stream.stream.view();
    let device = session
        .connection
        .as_ref()
        .filter(|c| c.connected)
        .map(|c| c.ip.clone());
    settings_row(ui, &mut p.stream, session, &view, device.as_deref());
    status_row(ui, &view);
    recording_row(ui, &mut session.stream);
    notes(ui, &p.stream, session, &view);
    let live = &mut session.stream;
    let data = match &live.paused {
        Some(data) => data.clone(),
        None => live.stream.snapshot(),
    };
    let Some(descriptor) = data.newest_descriptor().cloned() else {
        empty(ui, &view);
        return;
    };
    view_row(ui, &mut p.stream, live, &data);
    plots(ui, &mut p.stream, live, profile, &data, &descriptor);
    editor(ui, session, profile);
}

fn empty(ui: &mut egui::Ui, view: &View) {
    ui.add_space(24.);
    ui.vertical_centered(|ui| {
        let text = if view.state.active() {
            "DSHub waits for data…"
        } else if view.descriptors.is_empty() {
            "Click Describe to read the channels of the device."
        } else {
            "Click Start to receive the stream."
        };
        ui.label(RichText::new(text).color(theme::of(ui).text_weak));
    });
}

/// The size of a file, in the units of a disk.
fn size(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1e6 => format!("{:.0} kB", b / 1e3),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.2} GB", b / 1e9),
    }
}

/// The names of the files, and where they are.
fn file_label(ui: &mut egui::Ui, progress: &Progress) {
    for file in &progress.files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        ui.label(RichText::new(name).monospace().small())
            .on_hover_text(file.display().to_string());
    }
}

/// The present or the last recording, and the conversion.
fn recording_row(ui: &mut egui::Ui, live: &mut Live) {
    let picked = live.picked.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(file) = picked.filter(|_| !live.converts()) {
        live.convert(file);
    }
    let note = |ui: &mut egui::Ui, role: Role, text: &str| {
        let text = format!("{} {text}", colors::mark(role));
        ui.label(RichText::new(text).color(colors::role(ui, role)));
    };
    let weak = theme::of(ui).text_weak;
    let recording = live.stream.recording().filter(|_| !live.result_hidden);
    if let Some(recording) = recording {
        let p = recording.progress();
        ui.horizontal_wrapped(|ui| {
            match &p.outcome {
                Outcome::Running => {
                    let s = recording.started.elapsed().as_secs();
                    let time = format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                    note(ui, Role::Info, &format!("Recording {time}"));
                }
                Outcome::Failed(e) => {
                    note(ui, Role::Error, &format!("The recording stopped: {e}"));
                }
                Outcome::Done | Outcome::Cancelled => note(ui, Role::Info, "Recorded"),
            }
            ui.label(RichText::new(size(p.bytes)).color(weak));
            if p.dropped > 0 {
                note(
                    ui,
                    Role::Warn,
                    &format!("{} packets not recorded", p.dropped),
                );
            }
            if p.outcome == Outcome::Running {
                if let Some(free) = p.free {
                    let text = format!("{} free on the disk", size(free));
                    ui.label(RichText::new(text).color(weak));
                }
            }
            file_label(ui, &p);
            if p.outcome != Outcome::Running && ui.small_button("Hide").clicked() {
                live.result_hidden = true;
            }
        });
        if p.dropped > 0 {
            ui.label(
                RichText::new("The disk was too slow. The file has a jump of the index there.")
                    .small()
                    .color(weak),
            );
        }
    }
    let Some(p) = live.conversion.as_ref().map(Conversion::progress) else {
        if live.recording() {
            ui.ctx().request_repaint_after(REDRAW);
        }
        return;
    };
    ui.horizontal_wrapped(|ui| match &p.outcome {
        Outcome::Running => {
            ui.add(
                egui::ProgressBar::new(p.part)
                    .desired_width(160.)
                    .show_percentage(),
            );
            ui.label(RichText::new(format!("CSV {}", size(p.bytes))).color(weak));
            file_label(ui, &p);
            if ui.button("Cancel").clicked() {
                if let Some(conversion) = &live.conversion {
                    conversion.cancel();
                }
            }
        }
        outcome => {
            match outcome {
                Outcome::Failed(e) => {
                    note(ui, Role::Error, &format!("The conversion stopped: {e}"));
                }
                Outcome::Cancelled => note(ui, Role::Info, "Conversion cancelled"),
                _ => note(ui, Role::Info, "Converted"),
            }
            if *outcome == Outcome::Done {
                ui.label(RichText::new(size(p.bytes)).color(weak));
                file_label(ui, &p);
            }
            if p.damaged {
                note(
                    ui,
                    Role::Warn,
                    "The end of the raw file is damaged. The CSV has all data before it.",
                );
            }
            if ui.small_button("Hide").clicked() {
                live.conversion = None;
            }
        }
    });
    if live.recording() || live.converts() {
        ui.ctx().request_repaint_after(REDRAW);
    }
}

/// Starts and stops a recording, and starts a conversion.
fn record_menu(ui: &mut egui::Ui, live: &mut Live, active: bool) {
    if live.recording() {
        let stop = ui
            .add_enabled(active, egui::Button::new("Stop recording"))
            .on_hover_text("The stream continues");
        if stop.clicked() {
            live.stream.stop_record();
        }
        return;
    }
    ui.menu_button("Record", |ui| {
        for (format, text, hover) in [
            (
                Format::Raw,
                "Record raw data",
                "A small file with all received data. You can convert it to CSV.",
            ),
            (
                Format::Csv,
                "Record CSV",
                "Text with engineering values, 2 to 3 times the size of raw data",
            ),
        ] {
            let button = ui
                .add_enabled(active && live.folder.is_some(), egui::Button::new(text))
                .on_hover_text(hover)
                .on_disabled_hover_text(if live.folder.is_some() {
                    "Start the stream first"
                } else {
                    "No application data folder is available"
                });
            if button.clicked() {
                live.record(format);
                ui.close();
            }
        }
        ui.separator();
        let free = !live.converts();
        let last = live.raw_file();
        if ui
            .add_enabled(
                free && last.is_some(),
                egui::Button::new("Convert the last recording to CSV"),
            )
            .clicked()
        {
            if let Some(file) = last {
                live.convert(file);
            }
            ui.close();
        }
        if ui
            .add_enabled(free, egui::Button::new("Convert a raw file to CSV…"))
            .on_hover_text("The CSV is in the same folder")
            .clicked()
        {
            live.pick_raw_file();
            ui.close();
        }
    });
}

/// Draws a setting that does not change during a recording.
fn lockable<R>(ui: &mut egui::Ui, locked: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if !locked {
        return add(ui);
    }
    let r = ui.add_enabled_ui(false, add);
    r.response
        .on_hover_text("Stop the recording to change this");
    r.inner
}

fn settings_row(
    ui: &mut egui::Ui,
    s: &mut Settings,
    session: &mut Session,
    view: &View,
    device: Option<&str>,
) {
    let live = &mut session.stream;
    let active = view.state.active();
    let locked = active && live.recording();
    let target = address(&s.address, device);
    // The description must be the one of this address.
    let described = target.is_ok() && view.address == target.clone().ok();
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled(
            !locked,
            egui::TextEdit::singleline(&mut s.address)
                .hint_text(device.map_or("IP address:port".into(), |ip| {
                    format!("{ip}:{DEFAULT_PORT}")
                }))
                .desired_width(150.),
        )
        .on_hover_text(format!(
            "The address of the stream. Empty: the connected device, port {DEFAULT_PORT}."
        ));
        let elsewhere = active && !described;
        let first = described && view.descriptors.is_empty() || !described;
        let button = if first && target.is_ok() && !elsewhere {
            controls::primary(ui, "Describe")
        } else {
            egui::Button::new("Describe")
        };
        let describe = ui
            .add_enabled(target.is_ok() && !view.describing && !elsewhere, button)
            .on_hover_text("Read the sources and the channels of the device");
        let describe = if elsewhere {
            describe.on_disabled_hover_text("Stop the stream before you describe another device")
        } else if let Err(e) = &target {
            describe.on_disabled_hover_text(e)
        } else {
            describe
        };
        if let (true, Ok(target)) = (describe.clicked(), &target) {
            live.stream.describe(*target);
        }
        if described && view.sources.iter().all(|x| x.id != s.source) {
            if let Some(source) = view.sources.first() {
                s.source = source.id;
            }
        }
        let descriptor = view.descriptors.get(&s.source).filter(|_| described);
        if let Some(descriptor) = descriptor {
            lockable(ui, locked, |ui| {
                egui::ComboBox::from_id_salt("stream-source")
                    .selected_text(&descriptor.source.name)
                    .show_ui(ui, |ui| {
                        for source in &view.sources {
                            let text = format!(
                                "{} · {} channels · {} Hz",
                                source.name, source.channels, source.rate_hz
                            );
                            if ui
                                .selectable_value(&mut s.source, source.id, text)
                                .changed()
                            {
                                s.skip = 0;
                            }
                        }
                    })
                    .response
                    .on_hover_text("The source of the stream");
            });
            lockable(ui, locked, |ui| channels_menu(ui, s, descriptor));
        }
        lockable(ui, locked, |ui| {
            controls::segmented(ui, &mut s.mean, &[(false, "PICK"), (true, "MEAN")]);
        });
        ui.add_enabled(
            !locked,
            egui::DragValue::new(&mut s.decimation)
                .range(1..=MAX_DECIMATION)
                .prefix("N "),
        )
        .on_hover_text(
            "The device sends one frame for each N frames. PICK sends one of them, \
             and MEAN sends the mean value.",
        );
        lockable(ui, locked, |ui| {
            ui.menu_button("More", |ui| {
                egui::Grid::new("stream-more")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Lease");
                        ui.add(
                            egui::DragValue::new(&mut s.lease_ms)
                                .range(500..=60_000)
                                .speed(50)
                                .suffix(" ms"),
                        )
                        .on_hover_text("The device stops the stream this time after DSHub is gone");
                        ui.end_row();
                        ui.label("Raw samples in memory");
                        ui.add(
                        egui::DragValue::new(&mut s.raw_seconds)
                            .range(1. ..=600.)
                            .speed(1)
                            .suffix(" s"),
                    )
                    .on_hover_text(
                        "The limit is 512 MB. Older data stays for 10 min, with the lowest and \
                     the highest value of each 256 frames.",
                    );
                        ui.end_row();
                    });
            })
        });
        let wanted = match &target {
            Ok(target) => request(s, *target, descriptor.map(|d| &**d)).map_err(str::to_string),
            Err(e) => Err(e.clone()),
        };
        if active {
            let changed = wanted.as_ref().ok().filter(|_| !locked).filter(|w| {
                view.settings.is_some_and(|now| {
                    receiver::Settings {
                        wait_until_free: now.wait_until_free,
                        ..**w
                    } != now
                })
            });
            if let Some(wanted) = changed {
                let apply = controls::primary_button(ui, "Apply")
                    .on_hover_text("Start a new stream with these settings");
                if apply.clicked() {
                    live.start(*wanted);
                }
                ui.weak("Apply starts a new stream and clears the plots.");
            }
            if ui.button("Stop").clicked() {
                live.stop();
            }
        } else {
            let button = if wanted.is_ok() {
                controls::primary(ui, "Start")
            } else {
                egui::Button::new("Start")
            };
            let start = ui.add_enabled(wanted.is_ok(), button);
            match wanted {
                Ok(wanted) => {
                    if start.clicked() {
                        live.start(wanted);
                    }
                    if view.state == State::Refused(Refusal::Full)
                        && ui
                            .button("Wait until free")
                            .on_hover_text("Try again each 2 s")
                            .clicked()
                    {
                        live.start(receiver::Settings {
                            wait_until_free: true,
                            ..wanted
                        });
                    }
                }
                Err(e) => {
                    start.on_disabled_hover_text(e);
                }
            }
        }
        record_menu(ui, live, active);
    });
}

fn channels_menu(ui: &mut egui::Ui, s: &mut Settings, descriptor: &Descriptor) {
    let all = all_channels(descriptor);
    let selected = (all & !s.skip).count_ones();
    ui.menu_button(
        format!("Channels {selected}/{}", descriptor.channels.len()),
        |ui| {
            ui.horizontal(|ui| {
                if ui.button("All").clicked() {
                    s.skip = 0;
                }
                if ui.button("None").clicked() {
                    s.skip = all;
                }
            });
            egui::ScrollArea::vertical()
                .max_height(420.)
                .show(ui, |ui| {
                    for (c, channel) in descriptor.channels.iter().enumerate() {
                        let mut on = s.skip & 1 << c == 0;
                        let text = match channel.unit.as_str() {
                            "" => format!("{} · {}", channel.name, kind_name(channel.kind)),
                            unit => {
                                format!("{} · {} · {unit}", channel.name, kind_name(channel.kind))
                            }
                        };
                        if ui.checkbox(&mut on, text).changed() {
                            s.skip ^= 1 << c;
                        }
                    }
                });
        },
    );
}

fn status_row(ui: &mut egui::Ui, view: &View) {
    let (role, text) = state_text(view);
    ui.horizontal_wrapped(|ui| {
        let colour = colors::role(ui, role);
        ui.label(RichText::new(format!("{} {text}", colors::mark(role))).color(colour));
        let weak = theme::of(ui).text_weak;
        let mut item = |text: String, bad: bool, hover: &str| {
            let text = if bad {
                RichText::new(format!("{} {text}", icons::WARNING))
                    .color(colors::role(ui, Role::Warn))
            } else {
                RichText::new(text).color(weak)
            };
            ui.label(text).on_hover_text(hover);
        };
        let Some(subscription) = view.subscription.filter(|_| view.settings.is_some()) else {
            return;
        };
        let c = &view.counters;
        item(
            format!("lease {:.1} s", f64::from(subscription.lease_ms) / 1000.),
            false,
            "The device stops the stream this time after the last renewal",
        );
        if view.state == State::Streaming {
            item(
                format!("{:.0} packets/s", view.packets_per_s),
                false,
                "Received packets, mean of the last 5 s",
            );
            item(
                format!("{:.2} kframes/s", view.frames_per_s / 1000.),
                false,
                "Received frames after PICK or MEAN, mean of the last 5 s",
            );
        }
        item(
            format!("lost {} packets", c.lost_packets),
            c.lost_packets > 0,
            "Packets that did not arrive since the last SUBSCRIBE",
        );
        item(
            format!("skipped {} frames", c.skipped_frames),
            c.skipped_frames > 0,
            "Frames that the device did not put in a packet",
        );
        if c.late > 0 {
            item(
                format!("late {}", c.late),
                true,
                "Late or double packets. DSHub does not use them.",
            );
        }
        if c.bad + c.foreign > 0 {
            item(
                format!("bad {}", c.bad + c.foreign),
                true,
                "Packets that are not correct, or do not agree with the subscription",
            );
        }
        if view.interruptions > 0 {
            item(
                format!("interruptions {}", view.interruptions),
                true,
                "How many times DSHub subscribed again by itself. The other counters then start at 0.",
            );
        }
        if let Some(device) = view.device {
            let state = match device.state {
                SourceState::Running => "running".to_string(),
                SourceState::Frozen => "frozen".into(),
                SourceState::Stopped => "stopped".into(),
                SourceState::Unknown(code) => format!("state {code}"),
            };
            item(
                format!(
                    "device: {state}, dropped {} packets, gaps {} frames",
                    device.packets_dropped, device.frames_gap
                ),
                device.packets_dropped > 0 || device.frames_gap > 0,
                "The counters of the device since the last SUBSCRIBE",
            );
        }
    });
}

/// The hints and problems below the status line.
fn notes(ui: &mut egui::Ui, s: &Settings, session: &Session, view: &View) {
    let note = |ui: &mut egui::Ui, role: Role, text: String| {
        ui.label(
            RichText::new(format!("{} {text}", colors::mark(role)))
                .small()
                .color(colors::role(ui, role)),
        );
    };
    match &view.problem {
        Some(Problem::NoAnswer) => note(
            ui,
            Role::Error,
            format!(
                "No answer to Describe from {}",
                view.address.map(|a| a.to_string()).unwrap_or_default()
            ),
        ),
        Some(Problem::Refused(r)) => note(ui, Role::Error, refusal(*r)),
        Some(Problem::Socket(e)) => {
            note(ui, Role::Error, format!("The network socket failed: {e}"))
        }
        None => {}
    }
    let buffer = usable_buffer(view.buffer);
    if view.state.active() && view.buffer > 0 && buffer < WANTED_BUFFER {
        let remedy = if cfg!(target_os = "linux") {
            format!(
                " Remedy: sudo sysctl -w net.core.rmem_max={WANTED_BUFFER}, then start the \
                 stream again."
            )
        } else {
            String::new()
        };
        note(
            ui,
            Role::Warn,
            format!(
                "The system gives a receive buffer of only {} KB. A short delay of this computer \
                 can lose packets.{remedy}",
                buffer / 1024
            ),
        );
    }
    if !s.mean && s.decimation > 1 {
        note(
            ui,
            Role::Info,
            "PICK with N > 1: a fast signal can show as a false slow signal, and short pulses \
             of the flags can be missing."
                .into(),
        );
    }
    if session.stream.paused.is_some() {
        note(
            ui,
            Role::Info,
            "Paused: the plots stay, and the reception continues.".into(),
        );
    }
}

/// Pause, Follow, the time window and the cursors.
fn view_row(ui: &mut egui::Ui, s: &mut Settings, live: &mut Live, data: &Snapshot) {
    let rate = data.layout.rate_hz.max(1e-3);
    ui.horizontal_wrapped(|ui| {
        let paused = live.paused.is_some();
        let label = if paused { "Resume" } else { "Pause" };
        if ui
            .button(label)
            .on_hover_text("Stop only the plots. The reception continues.")
            .clicked()
        {
            live.paused = (!paused).then(|| data.clone());
        }
        let mut follow = live.end.is_none();
        if ui
            .toggle_value(&mut follow, "Follow")
            .on_hover_text("Show the newest data")
            .changed()
        {
            live.end = (!follow).then_some(data.end as f64 / rate);
        }
        let text = WINDOWS
            .iter()
            .find(|(w, _)| *w == s.span)
            .map_or_else(|| duration(s.span), |(_, text)| text.to_string());
        ui.label(RichText::new("Window").color(theme::of(ui).text_weak));
        egui::ComboBox::from_id_salt("stream-window")
            .selected_text(text)
            .width(80.)
            .show_ui(ui, |ui| {
                for (seconds, text) in WINDOWS {
                    ui.selectable_value(&mut s.span, seconds, text);
                }
            });
        let mut cursors = live.cursors.is_some();
        if ui.toggle_value(&mut cursors, "Cursors").changed() {
            let end = live.end.unwrap_or(data.end as f64 / rate);
            live.cursors = cursors.then_some([end - s.span * 0.7, end - s.span * 0.3]);
        }
        if let Some([a, b]) = live.cursors {
            let step = (b - a).abs();
            ui.monospace(format!(
                "A {a:.6} s   B {b:.6} s   Δt {}   {}",
                duration(b - a),
                if step > 0. {
                    format!("{} Hz", short(1. / step))
                } else {
                    String::new()
                }
            ));
        }
        let hidden: Vec<String> = s
            .plots
            .iter()
            .filter(|(_, p)| p.hidden)
            .map(|(key, _)| key.clone())
            .collect();
        if !hidden.is_empty() {
            ui.menu_button(format!("Hidden plots {}", hidden.len()), |ui| {
                for key in hidden {
                    if ui.button(format!("Show {key}")).clicked() {
                        s.plots.entry(key).or_default().hidden = false;
                        ui.close();
                    }
                }
            });
        }
        let end = live.end.unwrap_or(data.end as f64 / rate);
        if ((end - s.span) * rate) < data.raw_start() as f64 && data.oldest < data.raw_start() {
            ui.label(
                RichText::new(format!(
                    "Data older than {} has only the lowest and the highest value of each 256 frames",
                    duration((data.end - data.raw_start()) as f64 / rate)
                ))
                .small()
                .color(theme::of(ui).text_weak),
            );
        }
    });
}

/// What all plots of a frame have in common.
struct Common<'a> {
    data: &'a Snapshot,
    descriptor: &'a Descriptor,
    rate: f64,
    /// The view, in seconds.
    from: f64,
    to: f64,
    /// The time below the pointer.
    pointer: Option<f64>,
    /// The width of a column, in positions.
    column: u64,
    /// One sample or less in each column.
    single: bool,
    gutter: f32,
    dark: bool,
}

fn plots(
    ui: &mut egui::Ui,
    s: &mut Settings,
    live: &mut Live,
    profile: &Profile,
    data: &Snapshot,
    descriptor: &Descriptor,
) {
    if live.line != data.revision() {
        live.line = data.revision();
        live.seen.clear();
        live.ranges.clear();
        live.newest = (f64::NEG_INFINITY, vec![]);
        live.cursors = None;
    }
    let rate = data.layout.rate_hz.max(1e-3);
    s.span = s.span.clamp(*SPAN.start(), *SPAN.end());
    let (oldest, newest) = (data.oldest as f64 / rate, data.end as f64 / rate);
    live.end = live.end.map(|end| end.clamp(oldest.min(newest), newest));
    let to = live.end.unwrap_or(newest);
    let from = to - s.span;
    let first = (from * rate).max(0.) as u64;
    let column = data.column_width(s.span * rate / f64::from(live.width.max(1.)), first);
    let cells = (first / column).saturating_sub(1)
        ..(((to * rate).max(0.) / column as f64).ceil() as u64 + 1).max(first / column + 1);
    live.columns.update(data, column, cells);
    let now = ui.input(|i| i.time);
    if !(0. ..VALUES).contains(&(now - live.newest.0)) {
        let newest = live.columns.columns.iter().map(|c| c.back().copied());
        live.newest = (now, newest.collect());
    }

    let labels = profile.stream_flags.get(&descriptor.source.name);
    let groups = groups(descriptor, &data.layout.channels, s);
    let mut all_lanes = vec![];
    for group in groups.iter().filter(|g| g.key == FLAGS) {
        for &trace in &group.traces {
            let seen = live.seen.entry(trace).or_default();
            for c in &live.columns.columns[trace] {
                *seen |= c.high as u32;
            }
            let name = &descriptor.channels[data.layout.channels[trace]].name;
            let labels = labels.and_then(|l| l.get(name)).map_or(&[][..], |l| l);
            all_lanes.extend(lanes(trace, labels, *seen));
        }
    }
    let names = all_lanes.iter().map(|l| l.label.label.as_str());
    let gutter = (table_fit::widest(ui, egui::TextStyle::Small, names) + 10.).clamp(GUTTER, 150.);
    let common = Common {
        data,
        descriptor,
        rate,
        from,
        to,
        pointer: live.pointer.map(|x| from + x * s.span),
        column,
        single: column == data.layout.step,
        gutter,
        dark: ui.visuals().dark_mode,
    };

    // The plots with no fixed height share the space that is left.
    let shown = |s: &Settings, key: &str| !s.plots.get(key).is_some_and(|p| p.hidden);
    let visible: Vec<&Group> = groups.iter().filter(|g| shown(s, &g.key)).collect();
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2.;
    let lanes_height = all_lanes.len().max(1) as f32 * LANE + 4.;
    let axis_height = 22.;
    let fixed: f32 = visible
        .iter()
        .map(|g| {
            row + if g.key == FLAGS {
                lanes_height
            } else {
                s.plots.get(&g.key).and_then(|p| p.height).unwrap_or(0.)
            }
        })
        .sum::<f32>()
        + axis_height;
    let shared = visible
        .iter()
        .filter(|g| g.key != FLAGS && s.plots.get(&g.key).is_none_or(|p| p.height.is_none()))
        .count();
    let height = ((ui.available_height() - fixed - 6.) / shared.max(1) as f32).max(110.);
    let mut pointer = None;
    egui::ScrollArea::vertical()
        .id_salt("stream-plots")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, group) in visible.iter().enumerate() {
                let last = i + 1 == visible.len();
                let extra = if last { axis_height } else { 0. };
                let over = if group.key == FLAGS {
                    flag_plot(
                        ui,
                        s,
                        live,
                        &common,
                        group,
                        &all_lanes,
                        lanes_height + extra,
                        last,
                    )
                } else {
                    let own = s.plots.get(&group.key).and_then(|p| p.height);
                    let height = own.unwrap_or(height);
                    value_plot(ui, s, live, &common, group, &groups, height + extra, last)
                };
                pointer = over.or(pointer);
            }
        });
    if pointer != live.pointer {
        live.pointer = pointer;
        // The plots above the pointer show the new time in the next frame.
        ui.ctx().request_repaint();
    }
}

/// The grid lines of an axis, at steps of 1, 2 or 5. egui_plot has only steps
/// of 1 and 10, and a plot of low height then has one value on its axis.
/// `space` is the shortest distance, as a multiple of the one in the input.
fn grid(input: &egui_plot::GridInput, space: f64) -> Vec<egui_plot::GridMark> {
    let shortest = input.base_step_size * space;
    let (low, high) = input.bounds;
    if !(shortest.is_normal() && low.is_finite() && high.is_finite()) {
        return vec![];
    }
    let power = 10f64.powi(shortest.log10().floor() as i32);
    let step_size = [1., 2., 5., 10.]
        .map(|m| m * power)
        .into_iter()
        .find(|step| *step >= shortest)
        .unwrap_or(10. * power);
    let first = (low / step_size).ceil();
    // The number of lines has a limit, also for bounds that are not useful.
    (0..200)
        .map(|i| (first + f64::from(i)) * step_size)
        .take_while(|value| *value <= high)
        .map(|value| egui_plot::GridMark { value, step_size })
        .collect()
}

/// Draws the axes and the grid of one plot, and moves the view.
#[allow(clippy::too_many_arguments)]
fn axes(
    ui: &mut egui::Ui,
    s: &mut Settings,
    live: &mut Live,
    common: &Common,
    key: &str,
    range: [f64; 2],
    height: f32,
    last: bool,
) -> (PlotTransform, Option<f64>) {
    let flags = key == FLAGS;
    // Quiet lines: the traces and the flags are more important.
    let grid = theme::of(ui).text_weak.gamma_multiply(0.25);
    let (from, to) = (common.from, common.to);
    let shown = theme::plot_tone(ui, |ui| {
        egui_plot::Plot::new(("stream-plot", key))
            .height(height)
            .show_axes([last, true])
            .show_grid([true, !flags])
            .y_axis_min_width(common.gutter)
            .grid_spacing(24.0..=300.0)
            .x_grid_spacer(|input| self::grid(&input, 4.))
            .y_grid_spacer(|input| self::grid(&input, 1.3))
            .grid_fade(0.)
            .grid_color(grid)
            .x_axis_formatter(|mark, _| {
                let decimals = (-mark.step_size.log10().floor()).clamp(0., 9.) as usize;
                format!("{:.decimals$} s", mark.value)
            })
            .y_axis_formatter(move |mark, range| {
                let span = range.end() - range.start();
                if flags || mark.value - range.start() < span * 0.03 {
                    return String::new();
                }
                let decimals = (-mark.step_size.log10().floor()).clamp(0., 9.) as usize;
                format!("{:.decimals$}", mark.value)
            })
            .label_formatter(|_| None)
            .show_x(false)
            .show_y(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_drag(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false)
            .show(ui, |plot| {
                plot.set_plot_bounds(egui_plot::PlotBounds::from_min_max(
                    [from, range[0]],
                    [to, range[1]],
                ));
            })
    });
    let (response, transform) = (shown.response, shown.transform);
    let frame = *transform.frame();
    live.width = frame.width();
    let hover = response.hover_pos().filter(|pos| frame.contains(*pos));
    let pointer = hover.map(|pos| transform.value_from_position(pos));

    // A cursor line below the pointer moves in place of the view.
    let near = live.cursors.zip(response.hover_pos()).and_then(|(c, pos)| {
        (0..2)
            .map(|i| (i, (transform.position_from_point_x(c[i]) - pos.x).abs()))
            .filter(|(_, distance)| *distance <= 6.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    });
    if response.drag_started() {
        live.dragged = near;
    }
    if near.is_some() || live.dragged.is_some() && response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if response.dragged() {
        let delta = response.drag_delta();
        match (
            live.dragged,
            &mut live.cursors,
            response.interact_pointer_pos(),
        ) {
            (Some(i), Some(cursors), Some(pos)) => {
                cursors[i] = transform.value_from_position(pos).x;
            }
            _ => {
                if delta.x != 0. {
                    live.end = Some(to - f64::from(delta.x) / transform.dpos_dvalue_x());
                }
                let fixed = s.plots.get_mut(key).and_then(|p| p.range.as_mut());
                if let Some(fixed) = fixed {
                    let move_y = f64::from(delta.y) / transform.dpos_dvalue_y();
                    *fixed = fixed.map(|v| v - move_y);
                }
            }
        }
    } else {
        live.dragged = None;
    }
    // Scroll zooms the time around the pointer, and Shift + scroll zooms the
    // values. A view that follows keeps its end at the newest data.
    if let Some(at) = pointer {
        let (delta, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
        // egui turns Shift + scroll into a horizontal scroll.
        let amount = f64::from(delta.x + delta.y);
        if amount != 0. {
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            let factor = (-amount / 200.).exp();
            if !shift {
                let span = (s.span * factor).clamp(*SPAN.start(), *SPAN.end());
                if live.end.is_some() {
                    live.end = Some(at.x + (to - at.x) * span / s.span);
                }
                s.span = span;
            } else if !flags {
                s.plots.entry(key.into()).or_default().range =
                    Some(range.map(|v| at.y + (v - at.y) * factor));
            }
            ui.ctx().request_repaint();
        }
    }
    if response.double_clicked() {
        live.end = None;
        if let Some(plot) = s.plots.get_mut(key) {
            plot.range = None;
        }
    }
    // From the screen and not from the time: the rounding of the time changes
    // while the view moves, and a still pointer would then ask for frames.
    let place = |pos: egui::Pos2| f64::from((pos.x - frame.left()) / frame.width());
    (transform, hover.map(place))
}

/// Draws the breaks, the cursors and the time below the pointer.
fn marks(ui: &egui::Ui, live: &Live, common: &Common, to: &PlotTransform, pointer: Option<f64>) {
    let pointer = pointer.map_or(common.pointer, |x| {
        Some(common.from + x * (common.to - common.from))
    });
    let axis = Axis::new(to, common.rate);
    let frame = *to.frame();
    let painter = ui.painter_at(frame);
    let warn = colors::role(ui, Role::Warn);
    let band = |from: u64, to: u64| {
        let (a, b) = (axis.x(from as f64), axis.x(to as f64));
        // A short break must stay visible.
        let more = ((2. - (b - a)) / 2.).max(0.);
        egui::Rect::from_x_y_ranges(
            (a - more).max(frame.left() - 4.)..=(b + more).min(frame.right() + 4.),
            frame.y_range(),
        )
    };
    let (first, last) = (
        (common.from * common.rate).max(0.) as u64,
        (common.to * common.rate).max(0.) as u64,
    );
    let breaks = &common.data.breaks;
    let start = breaks.partition_point(|b| b.to < first);
    let mut drawn = f32::NEG_INFINITY;
    let mut hovered = None;
    for b in breaks.iter().skip(start).take_while(|b| b.from <= last) {
        let rect = band(b.from, b.to);
        if pointer.is_some_and(|t| rect.expand(4.).x_range().contains(axis.x(t * common.rate))) {
            hovered = Some(b);
        }
        // Many breaks in one pixel show as one.
        if rect.right() < drawn + 1. {
            continue;
        }
        drawn = rect.right();
        painter.rect_filled(rect, 0., warn.gamma_multiply(0.25));
        let top = egui::pos2(rect.center().x, frame.top());
        painter.add(egui::Shape::convex_polygon(
            vec![
                top + egui::vec2(-4., 0.),
                top + egui::vec2(4., 0.),
                top + egui::vec2(0., 6.),
            ],
            warn,
            egui::Stroke::NONE,
        ));
    }
    for range in common.data.unknown_scale() {
        if range.end < first || range.start > last {
            continue;
        }
        let rect = band(range.start, range.end);
        painter.rect_filled(rect, 0., warn.gamma_multiply(0.12));
        if rect.width() > 80. {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "scale unknown",
                egui::FontId::proportional(11.),
                warn,
            );
        }
    }
    let accent = colors::role(ui, Role::Accent);
    for (i, t) in live.cursors.iter().flatten().enumerate() {
        let x = axis.x(t * common.rate);
        if frame.x_range().contains(x) {
            painter.vline(x, frame.y_range(), egui::Stroke::new(1_f32, accent));
            painter.text(
                egui::pos2(x + 4., frame.bottom() - 2.),
                egui::Align2::LEFT_BOTTOM,
                ["A", "B"][i],
                egui::FontId::monospace(12.),
                accent,
            );
        }
    }
    if let Some(t) = pointer {
        let x = axis.x(t * common.rate);
        let colour = theme::of(ui).text_weak.gamma_multiply(0.6);
        painter.vline(x, frame.y_range(), egui::Stroke::new(1_f32, colour));
    }
    if let Some(b) = hovered {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique("stream-break"),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| ui.label(break_text(b, common.rate)));
    }
}

/// The column of a trace below the pointer, or the newest one.
fn column_at(live: &Live, trace: usize, common: &Common) -> Option<Column> {
    match common.pointer {
        Some(t) => {
            let columns = &live.columns.columns[trace];
            let cell = (t * common.rate).max(0.) as u64 / common.column;
            let i = columns.partition_point(|c| c.cell < cell);
            columns.get(i).filter(|c| c.cell == cell).copied()
        }
        None => live.newest.1.get(trace).copied().flatten(),
    }
}

#[allow(clippy::too_many_arguments)]
fn value_plot(
    ui: &mut egui::Ui,
    s: &mut Settings,
    live: &mut Live,
    common: &Common,
    group: &Group,
    groups: &[Group],
    height: f32,
    last: bool,
) -> Option<f64> {
    let channel = |trace: usize| &common.descriptor.channels[common.data.layout.channels[trace]];
    let visible = |s: &Settings, trace: usize| !s.hidden.contains(&channel(trace).name);
    let automatic = fit(
        group
            .traces
            .iter()
            .filter(|t| visible(s, **t))
            .flat_map(|t| &live.columns.columns[*t])
            .filter(|c| !c.low.is_nan()),
        live.ranges.get(&group.key).copied(),
    );
    live.ranges.insert(group.key.clone(), automatic);
    ui.horizontal(|ui| {
        plot_menu(ui, s, common, group, groups, automatic);
        ui.label(theme::caption(ui, &group.key));
        // Values and names never make the pane wider.
        egui::ScrollArea::horizontal()
            .id_salt(("stream-legend", &group.key))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                for (i, &trace) in group.traces.iter().enumerate() {
                    let on = visible(s, trace);
                    let value = column_at(live, trace, common).map_or(f64::NAN, |c| c.last);
                    let colour = if on {
                        theme::trace(common.dark, i).0
                    } else {
                        theme::of(ui).text_weak
                    };
                    let mut text = egui::text::LayoutJob::default();
                    let font = egui::TextStyle::Small.resolve(ui.style());
                    let format = |font, colour| egui::TextFormat::simple(font, colour);
                    text.append(
                        if on { "■ " } else { "□ " },
                        0.,
                        format(font.clone(), colour),
                    );
                    text.append(
                        &channel(trace).name,
                        0.,
                        format(font.clone(), theme::of(ui).text),
                    );
                    text.append(
                        &format!(" {:>9}", short(value)),
                        0.,
                        format(egui::FontId::monospace(font.size), theme::of(ui).text_weak),
                    );
                    let hover = if on {
                        "Hide this trace"
                    } else {
                        "Show this trace"
                    };
                    if ui
                        .add(egui::Button::new(text).frame(false))
                        .on_hover_text(hover)
                        .clicked()
                    {
                        let name = channel(trace).name.clone();
                        if !s.hidden.remove(&name) {
                            s.hidden.insert(name);
                        }
                    }
                }
            });
    });
    let range = s.plots.get(&group.key).and_then(|p| p.range);
    let range = range
        .filter(|[a, b]| a.is_finite() && b.is_finite() && b > a)
        .unwrap_or(automatic);
    let (to, pointer) = axes(ui, s, live, common, &group.key, range, height, last);
    let painter = ui.painter_at(*to.frame());
    let axis = Axis::new(&to, common.rate);
    for (i, &trace) in group.traces.iter().enumerate() {
        if !visible(s, trace) {
            continue;
        }
        let columns = &live.columns.columns[trace];
        let colour = theme::trace(common.dark, i).0;
        if common.single {
            // With few samples, a dot shows each of them.
            let dots = axis.scale * common.column as f64 > 8.;
            for line in trace_lines(columns, &axis, &to) {
                if dots || line.len() == 1 {
                    for point in &line {
                        painter.circle_filled(*point, 2., colour);
                    }
                }
                painter.line(line, egui::Stroke::new(1.5_f32, colour));
            }
        } else {
            painter.add(trace_mesh(columns, common.column, &axis, &to, colour));
        }
    }
    marks(ui, live, common, &to, pointer);
    pointer
}

/// The menu of one plot: the range, the height and its channels.
fn plot_menu(
    ui: &mut egui::Ui,
    s: &mut Settings,
    common: &Common,
    group: &Group,
    groups: &[Group],
    automatic: [f64; 2],
) {
    let fixed = s.plots.get(&group.key).is_some_and(|p| p.range.is_some());
    let label = if fixed { "Y fixed" } else { "Y auto" };
    ui.menu_button(RichText::new(label).small(), |ui| {
        let plot = s.plots.entry(group.key.clone()).or_default();
        let mut auto = plot.range.is_none();
        if ui.checkbox(&mut auto, "Automatic Y range").changed() {
            plot.range = (!auto).then_some(automatic);
        }
        if let Some([low, high]) = &mut plot.range {
            let speed = ((*high - *low).abs() / 200.).max(1e-9);
            ui.horizontal(|ui| {
                ui.label("From");
                ui.add(egui::DragValue::new(low).speed(speed));
                ui.label("to");
                ui.add(egui::DragValue::new(high).speed(speed));
            });
        }
        let mut share = plot.height.is_none();
        if ui.checkbox(&mut share, "Automatic height").changed() {
            plot.height = (!share).then_some(200.);
        }
        if let Some(height) = &mut plot.height {
            ui.add(egui::Slider::new(height, 80. ..=800.).text("Height"));
        }
        if ui.button("Hide this plot").clicked() {
            plot.hidden = true;
            ui.close();
        }
        ui.separator();
        for &trace in &group.traces {
            let channel = &common.descriptor.channels[common.data.layout.channels[trace]];
            ui.menu_button(format!("Move {}", channel.name), |ui| {
                for other in groups
                    .iter()
                    .filter(|g| g.key != FLAGS && g.key != group.key)
                {
                    if ui.button(format!("To {}", other.key)).clicked() {
                        s.moved.insert(channel.name.clone(), other.key.clone());
                        ui.close();
                    }
                }
                if ui.button("To a new plot").clicked() {
                    let key = (1..)
                        .map(|n| format!("Plot {n}"))
                        .find(|key| groups.iter().all(|g| g.key != *key))
                        .unwrap_or_default();
                    s.moved.insert(channel.name.clone(), key);
                    ui.close();
                }
                let moved = s.moved.contains_key(&channel.name);
                if ui
                    .add_enabled(moved, egui::Button::new("Back to the automatic plot"))
                    .clicked()
                {
                    s.moved.remove(&channel.name);
                    ui.close();
                }
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn flag_plot(
    ui: &mut egui::Ui,
    s: &mut Settings,
    live: &mut Live,
    common: &Common,
    group: &Group,
    lanes: &[Lane],
    height: f32,
    last: bool,
) -> Option<f64> {
    ui.horizontal(|ui| {
        ui.menu_button(RichText::new("Names").small(), |ui| {
            for &trace in &group.traces {
                let name = &common.descriptor.channels[common.data.layout.channels[trace]].name;
                if ui.button(format!("Edit the bits of {name}…")).clicked() {
                    live.editor = Some((common.descriptor.source.name.clone(), name.clone()));
                    ui.close();
                }
            }
            if ui.button("Hide the flags").clicked() {
                s.plots.entry(FLAGS.into()).or_default().hidden = true;
                ui.close();
            }
        });
        ui.label(theme::caption(ui, FLAGS));
        for &trace in &group.traces {
            let name = &common.descriptor.channels[common.data.layout.channels[trace]].name;
            let value = column_at(live, trace, common)
                .map_or("–".into(), |c| format!("0x{:08X}", c.last as u32));
            ui.label(RichText::new(name).small());
            ui.label(
                RichText::new(value)
                    .small()
                    .monospace()
                    .color(theme::of(ui).text_weak),
            );
        }
        if lanes.is_empty() {
            ui.weak("No bit was high");
        }
    });
    let count = lanes.len().max(1) as f64;
    let (to, pointer) = axes(ui, s, live, common, FLAGS, [0., count], height, last);
    let axis = Axis::new(&to, common.rate);
    let frame = *to.frame();
    let painter = ui.painter_at(frame);
    let names = ui.painter().clone();
    let (weak, line) = (theme::of(ui).text_weak, theme::of(ui).ghost);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let lane_height = frame.height() / count as f32;
    let mut mesh = egui::Mesh::default();
    let mut texts = vec![];
    for (i, lane) in lanes.iter().enumerate() {
        let top = frame.top() + i as f32 * lane_height;
        let bottom = top + lane_height;
        painter.hline(frame.x_range(), bottom, egui::Stroke::new(1_f32, line));
        let name = names.layout_no_wrap(lane.label.label.clone(), small.clone(), weak);
        let left = (frame.left() - 6. - name.size().x).max(frame.left() - common.gutter);
        names
            .with_clip_rect(egui::Rect::from_x_y_ranges(
                frame.left() - common.gutter..=frame.left() - 4.,
                top..=bottom,
            ))
            .galley(
                egui::pos2(left, (top + bottom - name.size().y) / 2.),
                name,
                weak,
            );
        let colour = theme::trace(common.dark, i).0;
        let (high, low) = (top + 3., bottom - 3.);
        for run in runs(
            &live.columns.columns[lane.trace],
            common.column,
            &lane.label,
        ) {
            let x = axis.x(run.from).max(frame.left())..=axis.x(run.to).min(frame.right());
            if x.is_empty() {
                continue;
            }
            let part = |a: f32, b: f32| egui::Rect::from_x_y_ranges(x.clone(), a..=b);
            match run.value {
                // The value changes in each column of this part.
                None => mesh.add_colored_rect(part(high, low), colour.gamma_multiply(0.55)),
                Some(value) if lane.label.width > 1 => {
                    mesh.add_colored_rect(part(high, low), colour.gamma_multiply(0.18));
                    mesh.add_colored_rect(part(high, high + 1.), colour);
                    mesh.add_colored_rect(part(low - 1., low), colour);
                    let text = match lane.label.value_name(value) {
                        Some(name) => format!("{value} {name}"),
                        None => value.to_string(),
                    };
                    texts.push((part(high, low), text));
                }
                Some(0) => mesh.add_colored_rect(part(low - 1.5, low), colour.gamma_multiply(0.7)),
                Some(_) => {
                    mesh.add_colored_rect(part(high, low), colour.gamma_multiply(0.3));
                    mesh.add_colored_rect(part(high, high + 1.5), colour);
                }
            }
        }
    }
    painter.add(mesh);
    // A name shows only where it fits.
    for (rect, text) in texts.into_iter().filter(|(rect, _)| rect.width() > 14.) {
        let text = painter.layout_no_wrap(text, small.clone(), theme::of(ui).text);
        if text.size().x + 6. <= rect.width() {
            let at = egui::pos2(rect.left() + 3., rect.center().y - text.size().y / 2.);
            painter.galley(at, text, weak);
        }
    }
    marks(ui, live, common, &to, pointer);
    pointer
}

/// The window that edits the names of the flags of one channel. The Profile
/// keeps them.
fn editor(ui: &mut egui::Ui, session: &mut Session, profile: &mut Profile) {
    let Some((source, channel)) = session.stream.editor.clone() else {
        return;
    };
    let mut open = true;
    egui::Window::new(format!("Bits of {channel}"))
        .id(egui::Id::unique("stream-flag-names"))
        .open(&mut open)
        .default_width(420.)
        .show(ui.ctx(), |ui| {
            ui.weak(format!(
                "The Profile \"{}\" keeps these names for the source {source}.",
                profile.name
            ));
            let saved = profile
                .stream_flags
                .get(&source)
                .and_then(|c| c.get(&channel));
            let mut labels = saved.cloned().unwrap_or_default();
            let before = labels.clone();
            egui::ScrollArea::vertical()
                .max_height(420.)
                .show(ui, |ui| label_rows(ui, &mut labels));
            ui.horizontal(|ui| {
                let used = labels.iter().fold(0, |all, l| all | l.mask());
                let free = (0..32u8).find(|b| used & 1 << b == 0);
                if let (true, Some(bit)) = (ui.button("Add a bit").clicked(), free) {
                    labels.push(FlagLabel {
                        bit,
                        width: 1,
                        label: format!("BIT_{bit}"),
                        values: vec![],
                    });
                }
                let field = (0..29u8).find(|b| used & 0b1111 << b == 0);
                if let (true, Some(bit)) = (ui.button("Add a field").clicked(), field) {
                    labels.push(FlagLabel {
                        bit,
                        width: 4,
                        label: format!("FIELD_{bit}"),
                        values: vec![],
                    });
                }
            });
            if labels != before {
                let channels = profile.stream_flags.entry(source.clone()).or_default();
                if labels.is_empty() {
                    channels.remove(&channel);
                } else {
                    channels.insert(channel.clone(), labels);
                }
                profile.stream_flags.retain(|_, c| !c.is_empty());
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Import…")
                    .on_hover_text("Read names from a file into the Profile")
                    .clicked()
                {
                    session.pick_file(ImportTarget::StreamFlags, "Stream flags", &["json"]);
                }
                let any = !profile.stream_flags.is_empty();
                if ui
                    .add_enabled(any, egui::Button::new("Export…"))
                    .on_hover_text("Write all names of stream flags in the Profile to a file")
                    .clicked()
                {
                    let file = FlagFile {
                        dshub_stream_flags: FILE_VERSION,
                        flags: profile.stream_flags.clone(),
                    };
                    if let Ok(text) = serde_json::to_string_pretty(&file) {
                        session.export(text, "stream-flags.json", "json");
                    }
                }
            });
        });
    if !open {
        session.stream.editor = None;
    }
}

fn label_rows(ui: &mut egui::Ui, labels: &mut Vec<FlagLabel>) {
    let mut remove = None;
    for (i, label) in labels.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.label("Bit");
                ui.add(egui::DragValue::new(&mut label.bit).range(0..=31));
                ui.label("Width");
                let widest = 32 - label.bit.min(31);
                ui.add(egui::DragValue::new(&mut label.width).range(1..=widest));
                ui.add(egui::TextEdit::singleline(&mut label.label).desired_width(190.));
                if ui
                    .small_button(icons::CLOSE)
                    .on_hover_text("Remove this name")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
            if label.width > 1 {
                ui.indent("values", |ui| value_rows(ui, &mut label.values));
            }
        });
    }
    if let Some(i) = remove {
        labels.remove(i);
    }
}
fn value_rows(ui: &mut egui::Ui, values: &mut Vec<ValueLabel>) {
    let mut remove = None;
    for (i, value) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut value.value).desired_width(40.));
            ui.label("=");
            ui.add(egui::TextEdit::singleline(&mut value.label).desired_width(190.));
            if ui
                .small_button(icons::CLOSE)
                .on_hover_text("Remove this value")
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        values.remove(i);
    }
    if ui.small_button("Add a value name").clicked() {
        values.push(ValueLabel {
            value: values.len().to_string(),
            label: String::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::stream::protocol::{Channel, Source};

    fn descriptor() -> Descriptor {
        let mut channels = vec![];
        for (names, kind, unit) in [
            (vec!["ADC0", "ADC1"], SampleType::I32, "V"),
            (vec!["VIN", "VOUT"], SampleType::F32, "V"),
            (vec!["FLAGS"], SampleType::U32, ""),
            (vec!["P", "DUTY"], SampleType::F32, ""),
        ] {
            channels.extend(names.into_iter().map(|name| Channel {
                name: name.into(),
                unit: unit.into(),
                kind,
                scale: 1.,
                offset: 0.,
            }));
        }
        Descriptor {
            source: Source {
                id: 1,
                name: "ADC".into(),
                channels: 7,
                descriptor_version: 0,
                state: SourceState::Running,
                rate_hz: 48_000.,
            },
            channels,
        }
    }
    fn keys(groups: Vec<Group>) -> Vec<(String, Vec<usize>)> {
        groups.into_iter().map(|g| (g.key, g.traces)).collect()
    }
    fn list(groups: &[(&str, &[usize])]) -> Vec<(String, Vec<usize>)> {
        groups
            .iter()
            .map(|(key, traces)| (key.to_string(), traces.to_vec()))
            .collect()
    }

    #[test]
    fn the_type_and_the_unit_give_the_plots() {
        let mut s = Settings::default();
        let all: Vec<usize> = (0..7).collect();
        assert_eq!(
            keys(groups(&descriptor(), &all, &s)),
            list(&[
                ("I32 · V", &[0, 1]),
                ("F32 · V", &[2, 3]),
                ("F32", &[5, 6]),
                (FLAGS, &[4]),
            ])
        );
        // A moved channel, and channels that are not selected.
        s.moved.insert("VOUT".into(), "I32 · V".into());
        s.moved.insert("P".into(), "Plot 1".into());
        assert_eq!(
            keys(groups(&descriptor(), &[0, 3, 5, 6], &s)),
            list(&[("I32 · V", &[0, 1]), ("Plot 1", &[2]), ("F32", &[3])])
        );
    }

    #[test]
    fn a_start_needs_a_description_and_one_channel() {
        let target = address("10.0.0.7", None).unwrap();
        assert_eq!(target.port(), DEFAULT_PORT);
        let d = descriptor();
        let mut s = Settings::default();
        assert!(request(&s, target, None).is_err());
        assert_eq!(request(&s, target, Some(&d)).unwrap().subscribe.mask, 0x7F);
        s.skip = 0b11;
        assert_eq!(request(&s, target, Some(&d)).unwrap().subscribe.mask, 0x7C);
        s.skip = 0x7F;
        assert!(request(&s, target, Some(&d)).is_err());
    }

    #[test]
    fn the_address_comes_from_the_text_or_from_the_session() {
        let text = |text, session| address(text, session).map(|a| a.to_string());
        assert_eq!(text("", Some("10.0.0.7")), Ok("10.0.0.7:2012".into()));
        assert_eq!(
            text(" 10.0.0.8:99 ", Some("10.0.0.7")),
            Ok("10.0.0.8:99".into())
        );
        assert!(text("", None).is_err());
        assert!(text("10.0.0.8:0", None).is_err());
        assert!(text("board", None).is_err());
    }

    fn column(cell: u64, joined: bool, low: u32, high: u32) -> Column {
        Column {
            cell,
            at: cell * 10,
            joined,
            first: low.into(),
            low: low.into(),
            high: high.into(),
            last: high.into(),
        }
    }

    #[test]
    fn lanes_show_named_flags_and_bits_that_were_high() {
        let flags = read_flags(include_str!("../../docs/specs/scripts/sce-cc-flags.json")).unwrap();
        let labels = &flags["ADC"]["FLAGS"];
        // Bits 9 and 10 are in the field. Bit 20 has no name.
        let lanes = lanes(4, labels, 1 << 9 | 1 << 10 | 1 << 20);
        let names: Vec<&str> = lanes.iter().map(|l| l.label.label.as_str()).collect();
        assert_eq!(
            names,
            [
                "Regulation",
                "Loop on",
                "Duty minimum",
                "Duty maximum",
                "Setpoint",
                "bit 20"
            ]
        );
        let field = &lanes[4].label;
        assert_eq!(field.value(0x0000_0305), 3);
        assert_eq!(field.value_name(3), Some("Waveform mode 3"));
        assert_eq!(field.value_name(9), None);
    }

    #[test]
    fn a_damaged_file_of_names_gives_an_error() {
        assert!(read_flags("{}").is_err());
        assert!(read_flags(r#"{"dshub_stream_flags":2,"flags":{}}"#).is_err());
        // Bits that do not exist cause no panic.
        let text = r#"{"dshub_stream_flags":1,"flags":{"A":{"B":[
            {"bit":200,"label":"x"},{"bit":31,"width":255,"label":"y"},{"bit":3,"width":0,"label":"z"}]}}}"#;
        let labels = &read_flags(text).unwrap()["A"]["B"];
        assert_eq!(labels[0].mask(), 0);
        assert_eq!(labels[0].value(u32::MAX), 0);
        assert_eq!(labels[1].mask(), 1 << 31);
        assert_eq!(lanes(0, labels, 0).len(), 1);
    }

    #[test]
    fn runs_join_equal_columns_and_stop_at_a_break() {
        let columns: VecDeque<Column> = [
            column(0, false, 0b01, 0b01),
            column(1, true, 0b01, 0b11),
            column(2, true, 0b00, 0b01),
            column(3, false, 0b01, 0b01),
            column(5, true, 0b01, 0b01),
        ]
        .into();
        let bit = |bit| FlagLabel {
            bit,
            width: 1,
            label: String::new(),
            values: vec![],
        };
        let list = |bit_no| -> Vec<(f64, f64, Option<u32>)> {
            runs(&columns, 10, &bit(bit_no))
                .iter()
                .map(|r| (r.from, r.to, r.value))
                .collect()
        };
        assert_eq!(
            list(0),
            [
                (0., 20., Some(1)),
                (20., 30., None),
                (30., 40., Some(1)),
                (50., 60., Some(1))
            ]
        );
        assert_eq!(
            list(1),
            [
                (0., 10., Some(0)),
                (10., 20., None),
                (20., 30., Some(0)),
                (30., 40., Some(0)),
                (50., 60., Some(0))
            ]
        );
    }

    #[test]
    fn new_data_asks_for_one_frame() {
        let ctx = egui::Context::default();
        let waker = Waker::default();
        let frame = || {
            let mut output = ctx.run_ui(Default::default(), |_| {});
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        // The first frames of egui ask for more frames.
        while frame().is_zero() {}
        for _ in 0..3 {
            *waker.lock().unwrap() = Some((ctx.clone(), egui::ViewportId::ROOT));
            wake_window(&waker);
            assert!(ctx.has_requested_repaint());
            assert!(!frame().is_zero(), "a second frame for the same data");
            // The pane did not show in that frame, so it gets no more frames.
            wake_window(&waker);
            assert!(!ctx.has_requested_repaint());
        }
    }

    #[test]
    fn noise_does_not_move_the_automatic_range() {
        let range = |low, high, before| fit([column(0, true, low, high)].iter(), before);
        let first = range(100, 200, None);
        assert_eq!(first, [92., 208.]);
        assert_eq!(range(105, 195, Some(first)), first);
        // Outside the range, or much smaller than it: a new range.
        assert_ne!(range(80, 200, Some(first)), first);
        assert_ne!(range(140, 160, Some(first)), first);
        assert_eq!(fit([].iter(), Some(first)), first);
    }

    #[test]
    fn the_grid_has_round_steps_and_a_limit() {
        let marks = |low, high, step| -> Vec<f64> {
            let input = egui_plot::GridInput {
                bounds: (low, high),
                base_step_size: step,
            };
            grid(&input, 1.).iter().map(|m| m.value).collect()
        };
        assert_eq!(marks(-15., 42., 12.), [0., 20., 40.]);
        assert_eq!(marks(9., 26., 3.), [10., 15., 20., 25.]);
        assert_eq!(marks(0.9, 3.1, 0.51), [1., 2., 3.]);
        assert!(marks(0., f64::INFINITY, 1.).is_empty());
        assert!(marks(0., 1., 0.).is_empty());
        assert_eq!(marks(0., 1e9, 1.).len(), 200);
    }

    #[test]
    fn values_and_times_read_well() {
        assert_eq!(
            [0., 12.345678, -0.012345678, 123456., 1.5e9, f64::NAN].map(short),
            ["0", "12.346", "-0.012346", "123456", "1.500e9", "–"]
        );
        assert_eq!(
            [0.000_02, 0.0105, 3., 90.].map(duration),
            ["20 µs", "10.5 ms", "3 s", "1.5 min"]
        );
    }
}
