//! The rules for a view of a data stream: its settings, the plots of the
//! channels, the lanes of the flags, and the texts. It has no user interface,
//! so DSHub and `dshub-tui` show the same.
use crate::backend::stream::{
    protocol::{Channel, Descriptor, Mode, Refusal, SampleType, Subscribe, MAX_DECIMATION},
    receiver::{self, Quiet, State, View},
    store::{Break, Cause, Column},
};
use crate::model::{FlagLabel, Role};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::{IpAddr, SocketAddr},
};

/// The key of the group with the flags. It is always the last one.
pub const FLAGS: &str = "Flags";

/// The time windows of the menu, in seconds.
pub const WINDOWS: [(f64, &str); 9] = [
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
pub const SPAN: std::ops::RangeInclusive<f64> = 0.000_2..=600.;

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

/// The address of the stream: the text, or the address of the session. `port`
/// is the port when the text has none.
pub fn address(text: &str, session: Option<&str>, port: u16) -> Result<SocketAddr, String> {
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
        .map(|ip| SocketAddr::new(ip, port))
        .map_err(|_| format!("\"{text}\" is not an IP address, for example 192.168.1.10:{port}"))
}

/// The settings for the receiver, or the reason why a start is not possible.
pub fn request(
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

pub fn all_channels(descriptor: &Descriptor) -> u32 {
    u32::MAX
        .checked_shr(32u32.saturating_sub(descriptor.channels.len() as u32))
        .unwrap_or(0)
}

/// The channels of one plot, or the lanes of all U32 channels.
#[derive(Debug, PartialEq)]
pub struct Group {
    pub key: String,
    /// Positions in the list of the received channels.
    pub traces: Vec<usize>,
}

pub fn kind_name(kind: SampleType) -> &'static str {
    match kind {
        SampleType::I32 => "I32",
        SampleType::F32 => "F32",
        SampleType::U32 => "U32",
    }
}

/// The group of a channel: its own type and unit, or the choice of the user.
/// MEAN sends F32 in place of I32, but the group stays the same.
pub fn group_key(channel: &Channel, s: &Settings) -> String {
    if channel.kind == SampleType::U32 {
        return FLAGS.into();
    }
    match s.moved.get(&channel.name) {
        Some(group) if group != FLAGS => group.clone(),
        _ if channel.unit.is_empty() => kind_name(channel.kind).into(),
        _ => format!("{} · {}", kind_name(channel.kind), channel.unit),
    }
}

pub fn groups(descriptor: &Descriptor, channels: &[usize], s: &Settings) -> Vec<Group> {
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
pub struct Lane {
    /// Position in the list of the received channels.
    pub trace: usize,
    pub label: FlagLabel,
}

pub fn lanes(trace: usize, labels: &[FlagLabel], seen: u32) -> Vec<Lane> {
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
pub struct Run {
    pub from: f64,
    pub to: f64,
    pub value: Option<u32>,
}

/// Joins the columns of a lane. The columns are `width` positions wide.
pub fn runs(columns: &VecDeque<Column>, width: u64, label: &FlagLabel) -> Vec<Run> {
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
pub fn fit<'a>(columns: impl Iterator<Item = &'a Column>, before: Option<[f64; 2]>) -> [f64; 2] {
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

/// A value with five significant digits.
pub fn short(v: f64) -> String {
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
pub fn duration(seconds: f64) -> String {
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

pub fn refusal(r: Refusal) -> String {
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
pub fn state_text(view: &View) -> (Role, String) {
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

pub fn break_text(b: &Break, rate: f64) -> String {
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
pub fn usable_buffer(reported: usize) -> usize {
    if cfg!(target_os = "linux") {
        reported / 2
    } else {
        reported
    }
}

/// The size of a file, in the units of a disk.
pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1e6 => format!("{:.0} kB", b / 1e3),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.2} GB", b / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::stream::protocol::{Source, SourceState};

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
        let target = address("10.0.0.7", None, 22012).unwrap();
        assert_eq!(target.port(), 22012);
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
        let text = |text, session| address(text, session, 22012).map(|a| a.to_string());
        assert_eq!(text("", Some("10.0.0.7")), Ok("10.0.0.7:22012".into()));
        assert_eq!(
            text(" 10.0.0.8:99 ", Some("10.0.0.7")),
            Ok("10.0.0.8:99".into())
        );
        assert!(text("", None).is_err());
        assert!(text("10.0.0.8:0", None).is_err());
        assert!(text("board", None).is_err());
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
}
