//! The Stream view: one plot for each type and unit of the channels, the lanes
//! of the flags, and the losses.
use super::{frame, glyph, plot, Pen, Theme};
use crate::{
    app::App,
    plot::{Axis, Canvas},
    stream::{file_name, problem_text, state_text, window_name, Group, Mark, Picture},
    text::{clean, cut, right, width},
};
use dshub_core::{
    backend::stream::{protocol::Mode, record::Outcome},
    model::*,
    stream_view::{duration, size},
};
use ratatui::{buffer::Buffer, layout::Rect};

/// The lowest plot, in rows.
const LOWEST: usize = 5;
/// The most rows for the names and values of one plot.
const NAMES: usize = 3;
/// The columns after the drawing, for the numbers of the traces.
const NUMBERS: u16 = 2;

/// The columns for the values of an axis and for the names of the flags.
fn gutter(width: u16) -> u16 {
    if width >= 100 {
        15
    } else {
        10
    }
}
/// The cells of the drawing in a terminal of this width.
pub fn cells(width: u16) -> usize {
    width.saturating_sub(2 + gutter(width) + NUMBERS).into()
}
/// The lines above the plots.
fn head(app: &App) -> u16 {
    1 + u16::from(app.stream.recording.is_some() && app.stream.records())
}
/// The rows for the plots, in a body with this height.
pub fn page(app: &App, height: u16) -> usize {
    height.saturating_sub(3 + head(app)).max(1).into()
}

/// The rows of all plots and lanes. They can be more than the page.
pub struct Rows {
    /// The names and values of each plot.
    names: Vec<Vec<Vec<usize>>>,
    /// The rows of a drawing.
    plot: usize,
    pub total: usize,
}
pub fn rows(p: &Picture, width: u16, page: usize) -> Rows {
    let names: Vec<_> = p.groups.iter().map(|g| names(g, width)).collect();
    let lanes = match p.words.len() {
        0 => 0,
        _ => 1 + p.lanes.len(),
    };
    let used = names.iter().map(Vec::len).sum::<usize>() + lanes;
    let count = p.groups.len();
    let plot = (page.saturating_sub(used) / count.max(1)).max(LOWEST);
    Rows {
        total: used + plot * count,
        names,
        plot,
    }
}
/// The text of one trace: its number, its name and its last value. The value
/// has a fixed width, so the other names do not move.
fn name_text(g: &Group, i: usize) -> String {
    let t = &g.traces[i];
    format!("{} {} {}", i + 1, cut(&t.name, 16), right(&t.value, 9))
}
/// The traces in each line of names.
fn names(g: &Group, columns: u16) -> Vec<Vec<usize>> {
    let room = columns.saturating_sub(4) as usize;
    let mut used = width(&g.name);
    let mut lines = vec![vec![]];
    for i in 0..g.traces.len() {
        let length = width(&name_text(g, i)) + 2;
        if used + length > room {
            if lines.len() == NAMES {
                break;
            }
            lines.push(vec![]);
            used = 1;
        }
        used += length;
        if let Some(line) = lines.last_mut() {
            line.push(i);
        }
    }
    lines
}

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let live = &app.stream;
    let mode = match (live.paused, live.active()) {
        (Some(_), _) => "‖ Paused",
        (None, true) => "live",
        (None, false) => "stopped",
    };
    let window = window_name(app.settings.stream.span);
    let title = match &live.picture {
        Some(_) => format!("Stream  {window}  {mode}"),
        None => "Stream".into(),
    };
    let inner = frame(buf, area, &title, theme);
    state_line(app, theme, &mut Pen::line(buf, inner, 0));
    if head(app) == 2 {
        recording_line(app, theme, &mut Pen::line(buf, inner, 1));
    }
    let Some(p) = &live.picture else {
        return empty(app, theme, buf, inner);
    };
    // A picture for a different size comes before the next calculation.
    if p.cells != cells(area.width) {
        return;
    }
    if let Some(note) = &p.note {
        let line = Rect::new(area.x + 2, area.bottom() - 1, area.width - 4, 1);
        let text = cut(&format!(" ! {} ", clean(note)), line.width.into());
        Pen::line(buf, line, 0).put(&text, theme.role(Role::Warn));
    }
    let page = page(app, area.height);
    let body = Rect::new(
        inner.x,
        inner.y + head(app),
        inner.width,
        (page as u16).min(inner.height.saturating_sub(1 + head(app))),
    );
    let rows = rows(p, area.width, page);
    let screen = Screen {
        theme,
        ascii: app.ascii,
        body,
        gutter: gutter(area.width),
        top: live.top,
        p,
    };
    let mut row = 0;
    for (group, names) in p.groups.iter().zip(&rows.names) {
        for (n, line) in names.iter().enumerate() {
            if let Some(mut pen) = screen.line(buf, row + n) {
                let start = if n == 0 { &*group.name } else { "" };
                pen.put(&format!(" {start}"), theme.strong());
                for i in line {
                    let text = format!("  {}", name_text(group, *i));
                    pen.put(&text, plot::style(theme, *i));
                }
            }
        }
        row += names.len();
        screen.plot(group, buf, row, rows.plot);
        row += rows.plot;
    }
    screen.lanes(buf, row);
    // More rows are above or below the screen.
    let more = rows.total.saturating_sub(page);
    if more > 0 {
        let up = if live.top > 0 { "↑" } else { " " };
        let down = if live.top < more { "↓" } else { " " };
        let line = Rect::new(area.x, area.y, area.width - 2, 1);
        let text = format!(" {up}{down} ");
        let mut pen = Pen::line(buf, line, 0);
        pen.x = line.right() - 4;
        pen.put(&text, theme.strong());
    }
    // The times.
    let bottom = Rect::new(inner.x, body.bottom(), inner.width, 1);
    let parts = if p.cells >= 80 { 4 } else { 2 };
    let times: Vec<_> = (0..=parts)
        .map(|i| {
            let before = (p.to - p.from) * (1. - i as f64 / parts as f64);
            match (i == parts, live.paused) {
                (true, None) if live.active() => "now".into(),
                (true, _) => format!("{:.6} s", p.to),
                _ => format!("-{}", duration(before)),
            }
        })
        .collect();
    plot::time_line(theme, buf, bottom, screen.gutter, p.cells, &times);
    for (from, _) in &p.breaks {
        let x = bottom.x + screen.gutter + *from as u16;
        // A changed time would be wrong.
        if (x - 1..=x + 1).all(|x| buf[(x, bottom.y)].symbol() == " ") {
            buf.set_string(x, bottom.y, "!", theme.role(Role::Warn));
        }
    }
}

/// A part of the rows of all plots is on the screen.
struct Screen<'a> {
    theme: Theme,
    ascii: bool,
    body: Rect,
    gutter: u16,
    top: usize,
    p: &'a Picture,
}
impl Screen<'_> {
    /// The line of a row, if it is on the screen.
    fn line<'b>(&self, buf: &'b mut Buffer, row: usize) -> Option<Pen<'b>> {
        let row = row.checked_sub(self.top)? as u16;
        (row < self.body.height).then(|| Pen::line(buf, self.body, row))
    }
    /// The character of a cell with a loss.
    fn loss(&self, x: usize) -> Option<&'static str> {
        let (a, b) = self.p.breaks.iter().find(|(a, b)| (*a..=*b).contains(&x))?;
        Some(match (self.ascii, a == b) {
            (true, _) => ":",
            (false, true) => "╎",
            (false, false) => "░",
        })
    }
    fn plot(&self, group: &Group, buf: &mut Buffer, first: usize, rows: usize) {
        // Nothing of this plot is on the screen.
        if first + rows <= self.top || first >= self.top + usize::from(self.body.height) {
            return;
        }
        let theme = self.theme;
        let axis = Axis::typed(group.range, (rows / 2).clamp(4, 10));
        let mut canvas = Canvas::new(self.p.cells, rows, self.ascii);
        for (i, t) in group.traces.iter().enumerate() {
            canvas.draw(&t.line, axis, 1., i);
        }
        let texts = plot::numbers(axis, rows, self.ascii);
        for y in 0..rows {
            let Some(mut pen) = self.line(buf, first + y) else {
                continue;
            };
            let text = texts.iter().find(|t| t.0 == y).map_or("", |t| &t.1);
            let room = self.gutter as usize - 1;
            pen.put(&right(&clean(text), room), theme.weak())
                .put("│", theme.weak());
            for x in 0..self.p.cells {
                let place = (pen.x + x as u16, pen.y);
                if let Some((c, trace)) = canvas.cell(x, y) {
                    pen.buf[place]
                        .set_char(c)
                        .set_style(plot::style(theme, trace));
                } else if let Some(mark) = self.loss(x) {
                    pen.buf[place]
                        .set_symbol(mark)
                        .set_style(theme.role(Role::Warn));
                }
            }
        }
        // The number of each trace at the height of its last sample.
        let mut used = vec![];
        for (i, t) in group.traces.iter().enumerate() {
            let Some(last) = t.line.last().map(|c| c.last) else {
                continue;
            };
            let row = plot::row_of(last, axis, rows, self.ascii);
            let column = used.iter().filter(|r| **r == row).count() as u16;
            used.push(row);
            if column >= NUMBERS {
                continue;
            }
            if let Some(mut pen) = self.line(buf, first + row) {
                pen.x += self.gutter + self.p.cells as u16 + column;
                let number = char::from_digit(i as u32 + 1, 36).unwrap_or('+');
                pen.put(&number.to_string(), plot::style(theme, i));
            }
        }
    }
    fn lanes(&self, buf: &mut Buffer, first: usize) {
        let theme = self.theme;
        if self.p.words.is_empty() {
            return;
        }
        if let Some(mut pen) = self.line(buf, first) {
            pen.put(" Flags", theme.strong());
            for (name, word) in &self.p.words {
                pen.put(&format!("  {name} {word}"), theme.weak());
            }
            if self.p.lanes.is_empty() {
                pen.put("  No bit was high", theme.weak());
            }
        }
        for (i, lane) in self.p.lanes.iter().enumerate() {
            let Some(mut pen) = self.line(buf, first + 1 + i) else {
                continue;
            };
            let room = self.gutter as usize - 2;
            let name = cut(&clean(&lane.label.label), room);
            pen.put(&format!(" {name}"), theme.plain());
            pen.x = self.body.x + self.gutter;
            let (high, low, changes) = match self.ascii {
                true => ("#", "_", "%"),
                false => ("▆", "▁", "▒"),
            };
            let accent = theme.role(Role::Accent);
            let mut x = 0;
            while x < lane.cells.len() {
                let mark = lane.cells[x];
                let same = lane.cells[x..].iter().take_while(|m| **m == mark);
                let length = same.count();
                match mark {
                    Mark::Empty => {
                        for x in x..x + length {
                            let mark = self.loss(x).unwrap_or(" ");
                            pen.put(mark, theme.role(Role::Warn));
                        }
                    }
                    Mark::Changes => {
                        pen.put(&changes.repeat(length), accent);
                    }
                    Mark::Value(v) if lane.label.width > 1 => {
                        let name = lane.label.value_name(v).map(clean);
                        let text = format!("{v} {}", name.unwrap_or_default());
                        // A cut number is a wrong number.
                        let fits = length > width(&v.to_string());
                        let text = if fits { text.trim_end() } else { "" };
                        let end = pen.x + length as u16;
                        pen.put("│", accent)
                            .put(&cut(text, length - 1), theme.plain());
                        pen.x = end;
                    }
                    Mark::Value(0) => {
                        pen.put(&low.repeat(length), theme.weak());
                    }
                    Mark::Value(_) => {
                        pen.put(&high.repeat(length), accent);
                    }
                }
                x += length;
            }
        }
    }
}

fn state_line(app: &App, theme: Theme, pen: &mut Pen) {
    let view = &app.stream.view;
    let (role, text) = state_text(view);
    let text = format!(" {} {}", glyph(role), clean(&text));
    pen.put(&text, theme.role(role));
    let Some(settings) = view.settings.filter(|_| app.stream.picture.is_some()) else {
        return;
    };
    let source = view
        .sources
        .iter()
        .find(|s| s.id == settings.subscribe.source);
    if let Some(s) = source {
        let count = settings.subscribe.mask.count_ones();
        let rate = format_number(f64::from(s.rate_hz) / 1000.);
        let text = format!("  {} {count} ch {rate} kHz", clean(&s.name));
        pen.put(&text, theme.plain());
    }
    let c = &view.counters;
    if app.stream.active() {
        let rate = grouped(&format!("{:.0}", view.packets_per_s));
        pen.put(&clean(&format!("  {rate} packets/s")), theme.plain());
    }
    let lost = c.lost_frames.saturating_sub(c.skipped_frames);
    for (name, count) in [("lost", lost), ("skipped", c.skipped_frames)] {
        let style = if count > 0 {
            theme.role(Role::Warn)
        } else {
            theme.plain()
        };
        let count = clean(&grouped(&count.to_string()));
        pen.put(&format!("  {name} {count}"), style);
    }
    if let Some(s) = view.subscription.filter(|_| app.stream.active()) {
        let lease = duration(f64::from(s.lease_ms) / 1000.);
        let text = format!("  lease {lease}");
        if usize::from(pen.end.saturating_sub(pen.x)) >= width(&text) {
            pen.put(&text, theme.plain());
        }
        if s.decimation > 1 {
            let mode = if s.mode == Mode::Mean {
                "mean of"
            } else {
                "one of"
            };
            pen.put(&format!("  {mode} {}", s.decimation), theme.plain());
        }
    }
    if view.interruptions > 0 {
        let text = format!("  {} interruptions", view.interruptions);
        pen.put(&text, theme.role(Role::Warn));
    }
}
fn recording_line(app: &App, theme: Theme, pen: &mut Pen) {
    let Some((p, time)) = &app.stream.recording else {
        return;
    };
    if p.outcome != Outcome::Running {
        return;
    }
    let s = time.as_secs();
    let text = format!(" ● Recording {}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    pen.put(&text, theme.role(Role::Error));
    pen.put(&format!("  {}", size(p.bytes)), theme.plain());
    if let Some(free) = p.free {
        pen.put(&format!("  {} free", size(free)), theme.plain());
    }
    let role = if p.dropped > 0 {
        theme.role(Role::Warn)
    } else {
        theme.plain()
    };
    pen.put(&format!("  {} packets not in the file", p.dropped), role);
    pen.put(&format!("  {}", file_name(p)), theme.weak());
}

fn empty(app: &App, theme: Theme, buf: &mut Buffer, inner: Rect) {
    let text = if app.stream.active() {
        " The first data did not come yet."
    } else {
        " S starts a stream. The device then sends its samples to this computer."
    };
    Pen::line(buf, inner, 2).put(text, theme.plain());
    if let Some(problem) = &app.stream.view.problem {
        let text = format!(" {} {}", glyph(Role::Error), problem_text(problem));
        Pen::line(buf, inner, 3).put(&text, theme.role(Role::Error));
    }
}
