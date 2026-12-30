//! The model of the Plot view: traces, time, columns of samples and dots.
//! Nothing here knows the session or the terminal.
use dshub_core::model::{Binding, Metadata, Profile};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// The plots of a Profile, and the traces of a plot.
pub const PLOTS: usize = 4;
pub const TRACES: usize = 8;
/// The time that a plot can show, in seconds.
pub const SPANS: [f64; 10] = [10., 20., 30., 60., 120., 300., 600., 1200., 1800., 3600.];
/// The times between two samples of the traces.
pub const POLL: [u64; 6] = [50, 100, 200, 500, 1000, 2000];
/// The longest time that the program keeps for a paused plot.
const KEEP: f64 = 7200.;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub binding: Binding,
    #[serde(default)]
    pub hidden: bool,
    /// The factor for the drawing. The table shows the real values.
    #[serde(default = "one")]
    pub scale: f64,
}
fn one() -> f64 {
    1.
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plot {
    pub traces: Vec<Trace>,
    pub span: f64,
    /// The typed range of the Y axis; `None` is automatic.
    pub range: Option<[f64; 2]>,
}
impl Default for Plot {
    fn default() -> Self {
        Self {
            traces: vec![],
            span: 60.,
            range: None,
        }
    }
}
impl Plot {
    /// A longer or a shorter time.
    pub fn zoom(&mut self, longer: bool) {
        let i = SPANS.iter().position(|s| *s >= self.span).unwrap_or(3);
        let i = if longer { i + 1 } else { i.saturating_sub(1) };
        self.span = SPANS[i.min(SPANS.len() - 1)];
    }
    /// Adds a trace, or removes it. `None` if there is no room.
    pub fn toggle(&mut self, binding: Binding) -> Option<bool> {
        if let Some(i) = self.traces.iter().position(|t| t.binding == binding) {
            self.traces.remove(i);
            return Some(false);
        }
        if self.traces.len() >= TRACES {
            return None;
        }
        self.traces.push(Trace {
            binding,
            hidden: false,
            scale: 1.,
        });
        Some(true)
    }
}

/// The plots from the settings file, with each value in its limits.
pub fn checked(saved: Option<&Vec<Plot>>) -> Vec<Plot> {
    let mut plots = saved.cloned().unwrap_or_default();
    plots.resize_with(PLOTS, Plot::default);
    for p in &mut plots {
        p.traces.truncate(TRACES);
        for t in &mut p.traces {
            if !(1e-6..=1e6).contains(&t.scale) {
                t.scale = 1.;
            }
        }
        if !SPANS.contains(&p.span) {
            p.span = Plot::default().span;
        }
        p.range = p
            .range
            .filter(|[a, b]| a.is_finite() && b.is_finite() && a < b);
    }
    plots
}
/// The time of samples to keep: the longest plot and 10 min to move back in,
/// or all of a paused picture.
pub fn keep_seconds(plots: &[Plot], paused: Option<f64>, now: f64) -> f64 {
    let used = plots.iter().filter(|p| !p.traces.is_empty());
    let span = used.map(|p| p.span).fold(60., f64::max);
    let paused = paused.map_or(0., |end| now - end + span);
    (span + 600.).max(paused).min(KEEP)
}

/// A decoded value with the scaling of the Profile.
pub fn engineering(decoded: f64, meta: Option<&Metadata>) -> f64 {
    meta.and_then(Metadata::scaling)
        .map_or(decoded, |(scale, offset)| decoded * scale + offset)
}

/// The samples of one column of dots. The line through them has the same top
/// and bottom as a line through all samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// Negative: at the left of the picture.
    pub at: i64,
    pub first: f64,
    pub low: f64,
    pub high: f64,
    pub last: f64,
    /// The line comes from the column before; else there is a gap.
    pub joined: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub low: f64,
    pub high: f64,
    pub mean: f64,
    /// The longest gap in the visible time, in seconds.
    pub gap: Option<f64>,
}

/// The longest time between two samples that the line joins: 5 times the
/// typical (median) time, as in DSHub.
fn gap_limit(points: &VecDeque<[f64; 2]>, from: usize, to: usize) -> f64 {
    let times = points.range(from..to).map(|p| p[0]);
    let mut steps: Vec<f64> = times
        .clone()
        .zip(times.skip(1))
        .map(|(a, b)| b - a)
        .collect();
    if steps.len() < 2 {
        return f64::INFINITY;
    }
    let middle = steps.len() / 2;
    let median = *steps.select_nth_unstable_by(middle, f64::total_cmp).1;
    if median > 0. {
        median * 5.
    } else {
        f64::INFINITY
    }
}

/// The samples from `start` to `end` in `count` columns.
pub fn columns(
    points: &VecDeque<[f64; 2]>,
    start: f64,
    end: f64,
    count: usize,
    value: impl Fn(f64) -> f64,
) -> (Vec<Column>, Option<Stats>) {
    // One sample before the start, so that the line begins at the left side.
    let from = points.partition_point(|p| p[0] < start).saturating_sub(1);
    let to = points.partition_point(|p| p[0] < end);
    if from >= to || count == 0 {
        return (vec![], None);
    }
    let limit = gap_limit(points, from, to);
    let step = (end - start) / count as f64;
    let mut out: Vec<Column> = Vec::with_capacity(count + 1);
    let mut stats: Option<(Stats, usize)> = None;
    let mut before: Option<f64> = None;
    for [time, raw] in points.range(from..to) {
        let v = value(*raw);
        let at = ((time - start) / step).floor() as i64;
        let pause = before.map_or(0., |b| time - b);
        let joined = before.is_some() && pause <= limit;
        match out.last_mut().filter(|c| c.at == at && joined) {
            Some(c) => {
                (c.low, c.high, c.last) = (c.low.min(v), c.high.max(v), v);
            }
            None => out.push(Column {
                at,
                first: v,
                low: v,
                high: v,
                last: v,
                joined,
            }),
        }
        before = Some(*time);
        if *time >= start {
            let (s, n) = stats.get_or_insert((
                Stats {
                    low: v,
                    high: v,
                    mean: 0.,
                    gap: None,
                },
                0,
            ));
            *n += 1;
            s.mean += (v - s.mean) / *n as f64;
            (s.low, s.high) = (s.low.min(v), s.high.max(v));
            if pause > limit {
                s.gap = Some(s.gap.map_or(pause, |g| g.max(pause)));
            }
        }
    }
    (out, stats.map(|s| s.0))
}
/// The value of the sample that is nearest to a time.
pub fn value_at(points: &VecDeque<[f64; 2]>, time: f64) -> Option<f64> {
    let i = points.partition_point(|p| p[0] < time);
    let near = [i.checked_sub(1), Some(i)].into_iter().flatten();
    let near = near.filter_map(|i| points.get(i));
    let best = near.min_by(|a, b| (a[0] - time).abs().total_cmp(&(b[0] - time).abs()))?;
    Some(best[1])
}

/// A Y axis: its ends and the step between its numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub low: f64,
    pub high: f64,
    pub step: f64,
}
impl Axis {
    /// Round numbers around all values, so that the axis moves seldom.
    pub fn automatic(low: f64, high: f64, numbers: usize) -> Self {
        let (mut low, mut high) = (low, high);
        if high - low < 1e-9 * low.abs().max(high.abs()).max(1e-3) {
            let more = (low.abs() * 0.1).max(1.);
            (low, high) = (low - more, high + more);
        }
        let step = Self::round_step(high - low, numbers);
        Self {
            low: (low / step).floor() * step,
            high: (high / step).ceil() * step,
            step,
        }
    }
    pub fn typed([low, high]: [f64; 2], numbers: usize) -> Self {
        Self {
            low,
            high,
            step: Self::round_step(high - low, numbers),
        }
    }
    /// 1, 2 or 5 and a power of ten.
    fn round_step(length: f64, numbers: usize) -> f64 {
        let rough = length / numbers.max(1) as f64;
        let power = 10f64.powf(rough.log10().floor());
        let part = rough / power;
        let part = [1., 2., 5.].into_iter().find(|p| part <= p * 1.0001);
        part.unwrap_or(10.) * power
    }
    /// The numbers on the axis, with only the necessary decimals.
    pub fn numbers(&self) -> Vec<(f64, String)> {
        let decimals = (-self.step.log10().floor()).clamp(0., 9.) as usize;
        let first = (self.low / self.step - 1e-6).ceil() as i64;
        let last = (self.high / self.step + 1e-6).floor() as i64;
        let all = (first..=last).take(200).map(|i| i as f64 * self.step);
        all.map(|v| {
            let large = v.abs() >= 1e9;
            let text = if large {
                format!("{v:.3e}")
            } else {
                format!("{:.decimals$}", if v == 0. { 0. } else { v })
            };
            (v, text)
        })
        .collect()
    }
}

/// Cells with dots: 2 × 4 braille dots, or one character in ASCII.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    ascii: bool,
    /// The dots and the last trace of each cell.
    cells: Vec<(u8, u8)>,
}
impl Canvas {
    pub fn new(width: usize, height: usize, ascii: bool) -> Self {
        Self {
            width,
            height,
            ascii,
            cells: vec![(0, 0); width * height],
        }
    }
    /// The dots in one cell: columns and rows.
    pub fn dots(ascii: bool) -> (usize, usize) {
        if ascii {
            (1, 1)
        } else {
            (2, 4)
        }
    }
    /// The character of a cell and its trace.
    pub fn cell(&self, x: usize, y: usize) -> Option<(char, usize)> {
        let (dots, trace) = self.cells[y * self.width + x];
        let trace = trace as usize;
        match dots {
            0 => None,
            _ if self.ascii => char::from_digit(trace as u32 + 1, 36).map(|c| (c, trace)),
            _ => char::from_u32(0x2800 + u32::from(dots)).map(|c| (c, trace)),
        }
    }
    /// The dots of column `x` between two heights, from the top.
    fn fill(&mut self, x: i64, a: f64, b: f64, trace: usize) {
        const BITS: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
        let (wide, high) = Self::dots(self.ascii);
        let rows = (self.height * high) as f64;
        let (a, b) = (a.min(b).round(), a.max(b).round());
        if x < 0 || x as usize >= self.width * wide || b < 0. || a >= rows || a.is_nan() {
            return;
        }
        let x = x as usize;
        for y in a.max(0.) as usize..=b.min(rows - 1.) as usize {
            let cell = &mut self.cells[y / high * self.width + x / wide];
            *cell = (cell.0 | BITS[x % wide][y % high], trace as u8);
        }
    }
    /// The line of one trace.
    pub fn draw(&mut self, columns: &[Column], axis: Axis, scale: f64, trace: usize) {
        let (wide, high) = Self::dots(self.ascii);
        let rows = (self.height * high) as f64 - 1.;
        let limit = (self.width * wide) as i64;
        let y = |v: f64| (axis.high - v * scale) / (axis.high - axis.low) * rows;
        let mut before: Option<Column> = None;
        for c in columns {
            if let Some(b) = before.filter(|_| c.joined) {
                // Each column gets the part of the line that crosses it.
                let (from, to) = (y(b.last), y(c.first));
                let length = (c.at - b.at) as f64;
                for x in b.at.max(0)..=c.at.min(limit) {
                    let part = |x: f64| {
                        from + (to - from) * ((x - b.at as f64) / length.max(1.)).clamp(0., 1.)
                    };
                    self.fill(x, part(x as f64 - 0.5), part(x as f64 + 0.5), trace);
                }
            }
            self.fill(c.at, y(c.low), y(c.high), trace);
            before = Some(*c);
        }
    }
}

/// What the Plot view shows, calculated from the samples. It is calculated
/// again only when the time moves by one column, or after a key.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub start: f64,
    pub end: f64,
    /// When it was calculated, in seconds.
    pub made: f64,
    /// The columns of dots.
    pub count: usize,
    pub axis: Axis,
    /// For each trace of the plot; empty if it is hidden or needs a review.
    pub lines: Vec<(Vec<Column>, Option<Stats>)>,
}

/// The state of the view that the settings do not keep.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub plot: usize,
    /// The time at the right side of a paused plot, in seconds.
    pub paused: Option<f64>,
    /// The times of the two cursors, and the one that the arrows move.
    pub cursors: Option<([f64; 2], usize)>,
    pub picture: Option<Picture>,
}

/// The end of a live picture: a full column, so that old columns do not move.
pub fn live_end(now: f64, span: f64, count: usize) -> f64 {
    let step = span / count.max(1) as f64;
    ((now / step).floor() + 1.) * step
}
pub fn usable(trace: &Trace, profile: &Profile) -> bool {
    trace.binding.matches(profile)
}
/// A time as "45 s", "10 min" or "1 h".
pub fn span_text(seconds: f64) -> String {
    match seconds {
        s if s >= 3600. => format!("{} h", s / 3600.),
        s if s >= 120. => format!("{} min", s / 60.),
        s => format!("{s} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(count: usize, step: f64, value: impl Fn(usize) -> f64) -> VecDeque<[f64; 2]> {
        (0..count).map(|i| [i as f64 * step, value(i)]).collect()
    }

    #[test]
    fn each_column_keeps_the_lowest_and_the_highest_sample() {
        // One hour at 5 Hz with one high and one low sample.
        let points = samples(18_000, 0.2, |i| match i {
            9_000 => 500.,
            12_345 => -500.,
            _ => (i % 7) as f64,
        });
        let (columns, stats) = columns(&points, 0., 3600., 180, |v| v);
        assert_eq!(columns.len(), 180);
        let stats = stats.unwrap();
        assert_eq!((stats.low, stats.high, stats.gap), (-500., 500., None));
        assert_eq!(columns[90].high, 500.);
        assert_eq!(columns[(12_345. * 0.2 / 20.) as usize].low, -500.);
        assert!(columns.iter().skip(1).all(|c| c.joined));
        let mean = points.iter().map(|p| p[1]).sum::<f64>() / 18_000.;
        assert!((stats.mean - mean).abs() < 1e-9);
    }

    #[test]
    fn a_line_stops_at_a_gap() {
        let mut points = samples(100, 0.2, |_| 1.);
        points.extend((0..100).map(|i| [25. + i as f64 * 0.2, 1.]));
        let (lines, stats) = columns(&points, 0., 60., 120, |v| v);
        assert_eq!(lines.iter().filter(|c| !c.joined).count(), 2);
        assert!((stats.unwrap().gap.unwrap() - 5.2).abs() < 1e-6);
        let mut canvas = Canvas::new(60, 5, false);
        canvas.draw(&lines, Axis::automatic(1., 1., 4), 1., 0);
        let empty = |x: usize| (0..5).all(|y| canvas.cell(x, y).is_none());
        assert!(!empty(10) && empty(22) && !empty(30) && empty(50));
    }

    #[test]
    fn values_out_of_a_typed_range_stop_nothing() {
        let points = samples(50, 1., |i| if i % 2 == 0 { 1e30 } else { -1e30 });
        for ascii in [false, true] {
            let (lines, _) = columns(&points, 20., 40., 40, |v| v);
            let mut canvas = Canvas::new(20, 4, ascii);
            canvas.draw(&lines, Axis::typed([0., 1.], 4), 1., 7);
            // Between two samples, the line crosses the full height.
            assert!(canvas.cell(11, 2).is_some());
        }
        assert_eq!(columns(&points, 5., 5., 0, |v| v).0, vec![]);
        assert_eq!(columns(&VecDeque::new(), 0., 5., 9, |v| v), (vec![], None));
    }

    #[test]
    fn an_axis_has_round_numbers() {
        let axis = Axis::automatic(-3., 6043., 4);
        assert_eq!((axis.low, axis.high, axis.step), (-2000., 8000., 2000.));
        let axis = Axis::automatic(0.11, 0.34, 4);
        let text: Vec<_> = axis.numbers().into_iter().map(|n| n.1).collect();
        assert_eq!(text, ["0.1", "0.2", "0.3", "0.4"]);
        let flat = Axis::automatic(6000., 6000., 4);
        assert!(flat.low < 6000. && flat.high > 6000.);
        let zero = Axis::automatic(0., 0., 4);
        assert!(zero.low < 0. && zero.high > 0.);
    }

    #[test]
    fn wrong_settings_get_the_default() {
        let wrong = Plot {
            span: f64::NAN,
            range: Some([5., 1.]),
            traces: vec![],
        };
        let plots = checked(Some(&vec![wrong; 9]));
        assert_eq!(plots, vec![Plot::default(); PLOTS]);
        assert_eq!(keep_seconds(&plots, None, 1e6), 660.);
        assert_eq!(keep_seconds(&plots, Some(1e6 - 900.), 1e6), 960.);
        assert_eq!(keep_seconds(&plots, Some(0.), 1e6), KEEP);
    }

    #[test]
    fn a_cursor_reads_the_nearest_sample() {
        let points = samples(5, 1., |i| i as f64);
        assert_eq!(value_at(&points, 2.4), Some(2.));
        assert_eq!(value_at(&points, 2.6), Some(3.));
        assert_eq!(value_at(&points, 99.), Some(4.));
        assert_eq!(value_at(&VecDeque::new(), 1.), None);
    }
}
