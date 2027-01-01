//! The model of the Stream view: the receiver, the picture of its data and
//! the start dialog. Nothing here knows the terminal.
//!
//! The samples stay on this computer. The picture has only the lowest and the
//! highest sample of each column.
use crate::{
    plot,
    text::{clean, Field},
};
use dshub_core::{
    backend::stream::{
        protocol::{Descriptor, MAX_DECIMATION},
        receiver::{self, Problem, State, Stream, View},
        record::{Disk, Format, Outcome, Progress},
        store::{Column, Columns, Snapshot},
    },
    communicator::now_ms,
    model::{FlagLabel, Profile, Role},
    stream_view::{self, Settings, FLAGS, WINDOWS},
};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap},
    hash::{Hash, Hasher},
    net::SocketAddr,
    ops::RangeInclusive,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// The raw samples in memory, in seconds. The full stream of an SCE-CC needs
/// 3 MB for each second.
pub const RAW_SECONDS: f64 = 10.;
/// The numbers change at most two times each second, so a person can read them.
const VALUES: f64 = 500.;
const LEASE: RangeInclusive<u32> = 500..=60_000;
const MEMORY: RangeInclusive<u32> = 1..=600;

pub fn default_settings() -> Settings {
    Settings {
        raw_seconds: RAW_SECONDS,
        ..Default::default()
    }
}
/// The settings from the file, with each value in its limits.
pub fn check(s: &mut Settings) {
    if !WINDOWS.iter().any(|w| w.0 == s.span) {
        s.span = Settings::default().span;
    }
    s.decimation = s.decimation.clamp(1, MAX_DECIMATION);
    s.lease_ms = s.lease_ms.clamp(500, 60_000);
    s.raw_seconds = s.raw_seconds.clamp(1., 600.);
}
/// A longer or a shorter time window.
pub fn zoom(s: &mut Settings, longer: bool) {
    let i = WINDOWS.iter().position(|w| w.0 >= s.span).unwrap_or(2);
    let i = if longer { i + 1 } else { i.saturating_sub(1) };
    s.span = WINDOWS[i.min(WINDOWS.len() - 1)].0;
}
pub fn window_name(span: f64) -> String {
    let known = WINDOWS.iter().find(|w| w.0 == span);
    known.map_or_else(|| stream_view::duration(span), |w| w.1.into())
}

/// A value in 9 columns or less.
fn value_text(v: f64) -> String {
    let text = stream_view::short(v);
    if text.chars().count() <= 9 {
        text
    } else {
        format!("{v:.2e}")
    }
}

/// One channel in a plot.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub name: String,
    pub value: String,
    pub line: Vec<plot::Column>,
}
/// What a cell of a lane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Empty,
    Value(u32),
    /// The value changes in this cell.
    Changes,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub label: FlagLabel,
    pub cells: Vec<Mark>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub traces: Vec<Trace>,
    pub range: [f64; 2],
}

/// What the view shows. It is calculated again only for new data or a key.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// The times on the time line of the stream, in seconds.
    pub from: f64,
    pub to: f64,
    /// The cells of a line, and the columns of dots in them.
    pub cells: usize,
    pub dots: usize,
    pub groups: Vec<Group>,
    /// The words of the flag channels, and the lanes.
    pub words: Vec<(String, String)>,
    pub lanes: Vec<Lane>,
    /// The cells with a loss, from the first to the last.
    pub breaks: Vec<(usize, usize)>,
    /// The cause and the length of the last visible loss.
    pub note: Option<String>,
    /// The data that it shows.
    key: Key,
}
type Key = (u64, u64, u64, usize, usize, u64);

/// The dots and cells of the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub cells: usize,
    /// The columns of dots in one cell.
    pub wide: usize,
}

#[derive(Default)]
pub struct Live {
    /// `None` until the user opens the start dialog.
    stream: Option<Stream>,
    pub view: View,
    /// The data of a test, in place of a stream.
    #[cfg(test)]
    pub data: Option<Snapshot>,
    /// Where the recordings go. `None` if there is no data folder.
    pub folder: Option<PathBuf>,
    pub recording: Option<(Progress, Duration)>,
    /// The time at the right side of a paused picture. `None`: the newest data.
    pub paused: Option<f64>,
    /// The first row of the plots on the screen.
    pub top: usize,
    pub picture: Option<Picture>,
    /// The time line of the present data. A new one starts all of this again.
    revision: u64,
    columns: Columns,
    /// The bits of each flag channel that were high.
    seen: BTreeMap<usize, u32>,
    ranges: BTreeMap<String, [f64; 2]>,
    values: (f64, Vec<Option<Column>>),
    /// The user knows the result of the last recording.
    told: bool,
}

impl Live {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            ..Default::default()
        }
    }
    /// Whether a packet can go out.
    #[cfg(test)]
    pub fn has_socket(&self) -> bool {
        self.stream.is_some()
    }
    pub fn active(&self) -> bool {
        self.view.state.active()
    }
    pub fn records(&self) -> bool {
        let last = self.recording.as_ref();
        last.is_some_and(|r| r.0.outcome == Outcome::Running)
    }
    fn stream(
        &mut self,
        runtime: &tokio::runtime::Handle,
        notify: impl Fn() + Send + 'static,
    ) -> &Stream {
        self.stream
            .get_or_insert_with(|| Stream::new(runtime, Default::default(), notify))
    }
    pub fn describe(
        &mut self,
        address: SocketAddr,
        runtime: &tokio::runtime::Handle,
        notify: impl Fn() + Send + 'static,
    ) {
        // A test must not send a packet to the network.
        if cfg!(test) && !address.ip().is_loopback() {
            return;
        }
        self.stream(runtime, notify).describe(address);
    }
    pub fn start(&mut self, settings: receiver::Settings) {
        if let Some(stream) = &self.stream {
            stream.start(settings);
        }
        self.paused = None;
        self.top = 0;
    }
    pub fn stop(&self) {
        if let Some(stream) = &self.stream {
            stream.stop();
        }
    }
    pub fn record(&mut self, format: Format) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("There is no data folder")?;
        let stream = self.stream.as_ref().ok_or("There is no stream")?;
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let time = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S");
        let path = folder.join(format!("stream-{time}.{}", format.extension()));
        stream.record(path, format, Disk::default());
        self.told = false;
        self.refresh();
        Ok(())
    }
    /// A recording with the disk of a test.
    #[cfg(test)]
    pub fn record_to(&self, disk: Disk) {
        let stream = self.stream.as_ref().unwrap();
        stream.record("test.raw".into(), Format::Raw, disk);
    }
    pub fn stop_record(&self) {
        if let Some(stream) = &self.stream {
            stream.stop_record();
        }
    }
    /// Tells the device to stop, and completes the file.
    pub fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.close();
        }
    }
    /// Reads the state. Returns news for the user.
    pub fn refresh(&mut self) -> Vec<(Role, String)> {
        let Some(stream) = &self.stream else {
            return vec![];
        };
        let before = std::mem::replace(&mut self.view, stream.view()).state;
        self.recording = stream
            .recording()
            .map(|r| (r.progress(), r.started.elapsed()));
        let mut news = vec![];
        if self.view.state != before {
            let (role, text) = stream_view::state_text(&self.view);
            if role == Role::Error {
                news.push((role, format!("Stream: {text}")));
            }
        }
        if let Some((p, _)) = self.recording.as_ref().filter(|_| !self.told) {
            let news_of = match &p.outcome {
                Outcome::Running => None,
                Outcome::Failed(e) => Some((
                    Role::Error,
                    format!("The recording of the stream stopped: {}", clean(e)),
                )),
                Outcome::Done | Outcome::Cancelled => {
                    let lost = match p.dropped {
                        0 => String::new(),
                        n => format!(". The disk was too slow: {n} packets are not in it"),
                    };
                    let role = if lost.is_empty() {
                        Role::Ok
                    } else {
                        Role::Warn
                    };
                    let text = format!(
                        "Recorded {}: {}{lost}",
                        file_name(p),
                        stream_view::size(p.bytes)
                    );
                    Some((role, text))
                }
            };
            self.told = news_of.is_some();
            news.extend(news_of);
        }
        news
    }
    /// What the status line and the state lines show.
    pub fn hash(&self, all: bool, h: &mut impl Hasher) {
        let v = &self.view;
        format!("{:?}{:?}{:?}", v.state, v.problem, v.address).hash(h);
        (v.describing, self.records()).hash(h);
        for (id, d) in &v.descriptors {
            (id, d.source.descriptor_version).hash(h);
        }
        if all {
            let c = &v.counters;
            (c.lost_frames, c.skipped_frames, v.interruptions).hash(h);
            (v.packets_per_s.round() as u64).hash(h);
            if let Some((p, time)) = self.recording.as_ref().filter(|_| self.records()) {
                (p.dropped, p.bytes / 100_000, time.as_secs()).hash(h);
            }
            if let Some(p) = &self.picture {
                (p.key, p.to.to_bits()).hash(h);
                let values = p.groups.iter().flat_map(|g| &g.traces).map(|t| &t.value);
                values.for_each(|v| v.hash(h));
            }
        }
    }

    fn snapshot(&self) -> Option<Snapshot> {
        #[cfg(test)]
        if let Some(data) = &self.data {
            return Some(data.clone());
        }
        let data = self.stream.as_ref()?.snapshot();
        data.newest_descriptor().is_some().then_some(data)
    }
    /// Calculates the picture, if it is not the same as before.
    pub fn calculate(&mut self, s: &Settings, profile: &Profile, size: Size) {
        let Some(data) = self.snapshot().filter(|_| size.cells > 0) else {
            self.picture = None;
            return;
        };
        let Some(descriptor) = data.newest_descriptor().cloned() else {
            self.picture = None;
            return;
        };
        if self.revision != data.revision() {
            self.revision = data.revision();
            self.seen.clear();
            self.ranges.clear();
            self.values = (f64::NEG_INFINITY, vec![]);
            self.paused = None;
        }
        let rate = data.layout.rate_hz.max(1e-3);
        let (oldest, newest) = (data.oldest as f64 / rate, data.end as f64 / rate);
        self.paused = self.paused.map(|end| end.clamp(oldest, newest));
        let dots = size.cells * size.wide;
        let dot = s.span / dots as f64;
        // A live picture ends with a full column, so old columns do not change.
        let to = self.paused.unwrap_or_else(|| (newest / dot).ceil() * dot);
        let mut hidden = DefaultHasher::new();
        s.hidden.hash(&mut hidden);
        let key = (
            data.revision(),
            data.end,
            s.span.to_bits(),
            size.cells,
            size.wide,
            hidden.finish(),
        );
        let now = now_ms();
        let waits = now - self.values.0 < VALUES && data.end > 0;
        let old = self.picture.as_ref();
        if waits && old.is_some_and(|old| old.key == key && old.to == to) {
            return;
        }
        let from = to - s.span;
        // More columns than dots, so that no dot is without its samples.
        let first = (from * rate).max(0.) as u64;
        let width = data.column_width(dot * rate / 4., first);
        let cells = (first / width).saturating_sub(1)
            ..(((to * rate).max(0.) / width as f64).ceil() as u64 + 1).max(first / width + 1);
        self.columns.update(&data, width, cells);
        if !waits || self.values.1.len() != self.columns.columns.len() {
            let last = self.columns.columns.iter().map(|c| c.back().copied());
            self.values = (now, last.collect());
        }

        let scale = Scale {
            from: from * rate,
            dot: dot * rate,
            dots,
            width,
            narrow: width == data.layout.step || width as f64 <= dot * rate,
        };
        let labels = profile.stream_flags.get(&descriptor.source.name);
        let mut groups = vec![];
        let (mut words, mut lanes) = (vec![], vec![]);
        for group in stream_view::groups(&descriptor, &data.layout.channels, s) {
            let flags = group.key == FLAGS;
            let mut traces = vec![];
            for &trace in &group.traces {
                let columns = &self.columns.columns[trace];
                let channel = &descriptor.channels[data.layout.channels[trace]];
                let value = self.values.1.get(trace).copied().flatten();
                if flags {
                    let seen = self.seen.entry(trace).or_default();
                    *seen |= columns.iter().fold(0, |all, c| all | c.high as u32);
                }
                if s.hidden.contains(&channel.name) {
                    continue;
                }
                if flags {
                    let seen = self.seen.get(&trace).copied().unwrap_or_default();
                    let labels = labels.and_then(|l| l.get(&channel.name));
                    for lane in stream_view::lanes(trace, labels.map_or(&[], |l| l), seen) {
                        lanes.push(Lane {
                            cells: scale.lane(columns, &lane.label, size),
                            label: lane.label,
                        });
                    }
                    let word = value.map_or("–".into(), |c| format!("0x{:08X}", c.last as u32));
                    words.push((clean(&channel.name), word));
                } else {
                    traces.push(Trace {
                        name: clean(&channel.name),
                        value: value.map_or("–".into(), |c| value_text(c.last)),
                        line: scale.line(columns),
                    });
                }
            }
            if !traces.is_empty() {
                let lines = traces.iter().flat_map(|t| &t.line);
                let lines = lines.filter(|c| (0..dots as i64).contains(&c.at));
                let range = fit(lines, self.ranges.get(&group.key).copied());
                self.ranges.insert(group.key.clone(), range);
                groups.push(Group {
                    name: clean(&group.key),
                    traces,
                    range,
                });
            }
        }
        let place = |position: u64| {
            let cell = (position as f64 - scale.from) / (scale.dot * size.wide as f64);
            cell.floor().clamp(-1., size.cells as f64) as i64
        };
        let last = size.cells as i64 - 1;
        let visible = data
            .breaks
            .iter()
            .filter(|b| place(b.to) >= 0 && place(b.from) <= last);
        let visible: Vec<_> = visible.collect();
        let breaks = visible.iter().map(|b| {
            let a = place(b.from).clamp(0, last);
            // The cell with the first new sample shows the curve, if possible.
            let to = place(b.to.saturating_sub(1).max(b.from));
            (a as usize, to.clamp(a, last) as usize)
        });
        let mut note = visible.last().map(|b| {
            let text = stream_view::break_text(b, rate).replace('\n', ", ");
            match visible.len() {
                1 => text,
                n => format!("{n} losses. The last one: {text}"),
            }
        });
        let start = scale.from.max(0.) as u64;
        let end = (to * rate).max(0.) as u64;
        if data
            .unknown_scale()
            .any(|r| r.start < end && r.end > start && !r.is_empty())
        {
            note = Some("The device changed its channels: the new scale is not known yet".into());
        }
        self.picture = Some(Picture {
            from,
            to,
            cells: size.cells,
            dots,
            breaks: breaks.collect(),
            note,
            groups,
            words,
            lanes,
            key,
        });
    }
    /// The names and the state of the received channels.
    pub fn channels(&self) -> Vec<String> {
        let Some(data) = self.snapshot() else {
            return vec![];
        };
        let Some(descriptor) = data.newest_descriptor() else {
            return vec![];
        };
        let all = data.layout.channels.iter();
        all.filter_map(|c| Some(descriptor.channels.get(*c)?.name.clone()))
            .collect()
    }
    /// Moves a paused picture, or pauses a live one. `parts` are tenths of the
    /// window.
    pub fn go(&mut self, parts: f64, span: f64) {
        let Some(p) = &self.picture else { return };
        // The limits come with the next calculation.
        self.paused = Some(p.to + parts * span / 10.);
    }
}
pub fn file_name(p: &Progress) -> String {
    let last = p.files.last().and_then(|f| f.file_name());
    clean(&last.unwrap_or_default().to_string_lossy())
}
/// The range of a plot. It stays while the data is in it and uses most of it.
fn fit<'a>(lines: impl Iterator<Item = &'a plot::Column>, before: Option<[f64; 2]>) -> [f64; 2] {
    let columns: Vec<_> = lines
        .map(|c| Column {
            cell: 0,
            at: 0,
            joined: true,
            first: c.first,
            low: c.low,
            high: c.high,
            last: c.last,
        })
        .collect();
    stream_view::fit(columns.iter(), before)
}

/// From positions on the time line to the dots of the drawing.
struct Scale {
    /// The position at the left side, and the positions in one dot.
    from: f64,
    dot: f64,
    dots: usize,
    /// The positions in one column of the data.
    width: u64,
    /// A column has one sample, or it is not wider than a dot.
    narrow: bool,
}
impl Scale {
    fn line(&self, columns: &std::collections::VecDeque<Column>) -> Vec<plot::Column> {
        let mut out: Vec<plot::Column> = Vec::with_capacity(self.dots + 2);
        let place = |position: f64| ((position - self.from) / self.dot).floor() as i64;
        let mut lost = false;
        for c in columns {
            if c.low.is_nan() || c.high.is_nan() {
                lost = true;
                continue;
            }
            let joined = c.joined && !std::mem::take(&mut lost);
            // Only a column that is wider than a dot has more than one dot.
            let a = place(c.at as f64);
            let b = if self.narrow {
                a
            } else {
                (place(((c.cell + 1) * self.width) as f64 - 1e-6)).max(a)
            };
            match out.last_mut().filter(|o| o.at == a) {
                Some(o) => {
                    (o.low, o.high, o.last) = (o.low.min(c.low), o.high.max(c.high), c.last);
                    // A dot with data on each side of a loss: the loss shows.
                    o.joined &= joined;
                }
                None => out.push(plot::Column {
                    at: a,
                    first: c.first,
                    low: c.low,
                    high: c.high,
                    last: c.last,
                    joined: joined && !out.is_empty(),
                }),
            }
            for at in a + 1..=b.min(self.dots as i64) {
                out.push(plot::Column {
                    at,
                    first: c.last,
                    low: c.low,
                    high: c.high,
                    last: c.last,
                    joined: true,
                });
            }
        }
        out
    }
    fn lane(
        &self,
        columns: &std::collections::VecDeque<Column>,
        label: &FlagLabel,
        size: Size,
    ) -> Vec<Mark> {
        let mut out = vec![Mark::Empty; size.cells];
        let cell = self.dot * size.wide as f64;
        // A wide column has all its cells. The end of a narrow one can be in the
        // next cell, which can be a loss.
        let end = match self.width as f64 {
            width if width <= cell => width,
            _ => 0.,
        };
        for run in stream_view::runs(columns, self.width, label) {
            let a = ((run.from - self.from) / cell).floor();
            let b = ((run.to - end - self.from) / cell - 1e-9).floor().max(a);
            if b < 0. || a >= size.cells as f64 {
                continue;
            }
            let new = run.value.map_or(Mark::Changes, Mark::Value);
            for mark in &mut out[a.max(0.) as usize..=(b as usize).min(size.cells - 1)] {
                *mark = match *mark {
                    Mark::Empty => new,
                    old if old == new => new,
                    _ => Mark::Changes,
                };
            }
        }
        out
    }
}

/// The lines of the start dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Address,
    Source,
    Samples,
    Decimation,
    Lease,
    Memory,
    Channels,
}
impl Row {
    pub const ALL: [Self; 7] = [
        Self::Address,
        Self::Source,
        Self::Samples,
        Self::Decimation,
        Self::Lease,
        Self::Memory,
        Self::Channels,
    ];
    pub fn step(self, back: bool) -> Self {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[(i + if back { n - 1 } else { 1 }) % n]
    }
}
/// The start dialog. Only Enter starts a stream.
#[derive(Debug, Clone)]
pub struct Start {
    pub address: Field,
    pub source: u8,
    pub mean: bool,
    pub decimation: Field,
    pub lease: Field,
    pub memory: Field,
    pub skip: u32,
    pub row: Row,
    pub channel: usize,
    /// The device that got the question for its channels.
    pub asked: Option<SocketAddr>,
    pub error: Option<String>,
}
impl Start {
    pub fn new(s: &Settings) -> Self {
        Self {
            address: Field::new(&s.address),
            source: s.source,
            mean: s.mean,
            decimation: Field::new(&s.decimation.to_string()),
            lease: Field::new(&s.lease_ms.to_string()),
            memory: Field::new(&s.raw_seconds.round().to_string()),
            skip: s.skip,
            row: Row::Address,
            channel: 0,
            asked: None,
            error: None,
        }
    }
    pub fn field(&mut self) -> Option<&mut Field> {
        match self.row {
            Row::Address => Some(&mut self.address),
            Row::Decimation => Some(&mut self.decimation),
            Row::Lease => Some(&mut self.lease),
            Row::Memory => Some(&mut self.memory),
            _ => None,
        }
    }
    /// The channels of the selected source, if the device gave them.
    pub fn descriptor<'a>(&self, view: &'a View) -> Option<&'a Arc<Descriptor>> {
        let same = self.asked.is_some() && view.address == self.asked;
        view.descriptors.get(&self.source).filter(|_| same)
    }
    /// Selects a source that the device has.
    pub fn follow(&mut self, view: &View) {
        let has = |id: u8| view.descriptors.contains_key(&id);
        if self.asked.is_some() && view.address == self.asked && !has(self.source) {
            // The others can come later, so it waits for the last one.
            if let Some(id) = view.descriptors.keys().next().filter(|_| !view.describing) {
                (self.source, self.skip) = (*id, 0);
            }
        }
    }
    pub fn next_source(&mut self, view: &View, back: bool) {
        let ids: Vec<u8> = view.descriptors.keys().copied().collect();
        let i = ids.iter().position(|id| *id == self.source).unwrap_or(0);
        let by = if back { ids.len().max(1) - 1 } else { 1 };
        if let Some(id) = ids.get((i + by) % ids.len().max(1)) {
            if *id != self.source {
                (self.source, self.skip, self.channel) = (*id, 0, 0);
            }
        }
    }
    /// The settings, if each field has a correct value.
    pub fn settings(&self, old: &Settings) -> Result<Settings, String> {
        let number = |field: &Field, name: &str, limits: RangeInclusive<u32>| {
            let value = field.text().trim().parse::<u32>().ok();
            value.filter(|v| limits.contains(v)).ok_or(format!(
                "{name}: type a number from {} to {}",
                limits.start(),
                limits.end()
            ))
        };
        let last = u32::from(MAX_DECIMATION);
        Ok(Settings {
            address: self.address.text().trim().into(),
            source: self.source,
            mean: self.mean,
            decimation: number(&self.decimation, "N", 1..=last)? as u16,
            lease_ms: number(&self.lease, "Lease", LEASE)? as u16,
            raw_seconds: number(&self.memory, "Memory", MEMORY)?.into(),
            skip: self.skip,
            ..old.clone()
        })
    }
}

/// Why the channels of a device do not show.
pub fn problem_text(problem: &Problem) -> String {
    match problem {
        Problem::NoAnswer => "The device did not answer. Enter asks again".into(),
        Problem::Refused(r) => stream_view::refusal(*r),
        Problem::Socket(e) => format!("The network socket failed: {}", clean(e)),
    }
}
/// The state in the words of this program.
pub fn state_text(view: &View) -> (Role, String) {
    match view.state {
        State::Stopped if view.settings.is_none() => (Role::Idle, "No stream".into()),
        _ => stream_view::state_text(view),
    }
}
