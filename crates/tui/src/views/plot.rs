//! The Plot view: one plot, and the table of its traces.
use super::{frame, glyph, Pen, Theme};
use crate::{
    app::{value_text, App},
    plot::{self, span_text, Axis, Canvas, Trace},
    text::{clean, cut, left, right, time_of_day, width},
};
use dshub_core::model::*;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

/// The columns for the numbers of the Y axis, and for the trace numbers.
const AXIS: u16 = 9;
const NUMBERS: u16 = 2;

/// The areas of the plot and of the table.
fn areas(area: Rect, traces: usize) -> (Rect, Rect) {
    let table = (traces.max(1) as u16 + 3).min(area.height / 2);
    let plot = Rect::new(area.x, area.y, area.width, area.height - table);
    (plot, Rect::new(area.x, plot.bottom(), area.width, table))
}
/// The cells of the drawing for a body of this size.
pub fn cells(area: Rect, traces: usize) -> (usize, usize) {
    let (plot, _) = areas(area, traces);
    (
        plot.width.saturating_sub(2 + AXIS + NUMBERS) as usize,
        plot.height.saturating_sub(4) as usize,
    )
}

/// The style of a trace. Its number also shows, because colour alone is not
/// sufficient.
pub fn style(theme: Theme, trace: usize) -> Style {
    const COLOURS: [Color; plot::TRACES] = [
        Color::Cyan,
        Color::Yellow,
        Color::Green,
        Color::Magenta,
        Color::Blue,
        Color::Red,
        Color::LightCyan,
        Color::LightMagenta,
    ];
    theme.colour(COLOURS[trace % COLOURS.len()])
}

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let shown = app.plot();
    let (top, table) = areas(area, shown.traces.len());
    let state = &app.plotting;
    let mode = match state.paused {
        Some(end) => format!("‖ Paused at {}", time_of_day(end * 1000.)),
        None => "live".into(),
    };
    let range = if shown.range.is_some() {
        "typed"
    } else {
        "auto"
    };
    let title = format!(
        "Plot {} of {}  {}  {mode}  Y {range}  ⟳ {} ms",
        state.plot + 1,
        plot::PLOTS,
        span_text(shown.span),
        app.settings.plot_ms
    );
    let inner = frame(buf, top, &title, theme);
    if shown.traces.is_empty() {
        let text =
            " This plot is empty. Select a value in Registers, Parameters or System, then G.";
        Pen::line(buf, inner, 0).put(text, theme.plain());
    } else {
        drawing(app, theme, buf, inner);
    }
    traces(app, theme, buf, table);
}

/// The row of the same dot that the line uses.
pub fn row_of(v: f64, axis: Axis, rows: usize, ascii: bool) -> usize {
    let high = Canvas::dots(ascii).1 as f64;
    let part = (axis.high - v) / (axis.high - axis.low);
    let dot = (part * (rows as f64 * high - 1.)).round();
    (dot / high).floor().clamp(0., rows as f64 - 1.) as usize
}
/// The numbers of an axis with their rows, with a free row between them.
pub fn numbers(axis: Axis, rows: usize, ascii: bool) -> Vec<(usize, String)> {
    let mut free = 0;
    let mut out = vec![];
    for (value, text) in axis.numbers().iter().rev() {
        let row = row_of(*value, axis, rows, ascii);
        if row >= free {
            out.push((row, grouped(text)));
            free = row + 2;
        }
    }
    out
}

fn drawing(app: &App, theme: Theme, buf: &mut Buffer, inner: Rect) {
    let Some(picture) = &app.plotting.picture else {
        return;
    };
    let shown = app.plot();
    let (columns, rows) = (
        inner.width.saturating_sub(AXIS + NUMBERS) as usize,
        inner.height.saturating_sub(2) as usize,
    );
    // A picture for a different size comes before the next calculation.
    let dots = Canvas::dots(app.ascii).0;
    if columns * dots != picture.count || rows == 0 {
        return;
    }
    let axis = picture.axis;
    let mut canvas = Canvas::new(columns, rows, app.ascii);
    for (i, (line, _)) in picture.lines.iter().enumerate() {
        canvas.draw(line, axis, shown.traces[i].scale, i);
    }
    // The axes and their numbers.
    let left_side = inner.x + AXIS;
    for row in 0..rows as u16 {
        let mut pen = Pen::line(buf, inner, row);
        pen.x = left_side - 1;
        pen.put("│", theme.weak());
    }
    for (row, text) in numbers(axis, rows, app.ascii) {
        let text = right(&clean(&text), AXIS as usize - 1);
        Pen::line(buf, inner, row as u16).put(&text, theme.weak());
    }
    let mut pen = Pen::line(buf, inner, rows as u16);
    pen.x = left_side - 1;
    pen.put(&format!("└{}", "─".repeat(columns)), theme.weak());
    let texts = times(app, columns, picture.start, picture.end);
    time_line(theme, buf, inner, AXIS, columns, &texts);
    // The cursors are behind the lines.
    if let Some((cursors, active)) = app.plotting.cursors {
        for (i, time) in cursors.into_iter().enumerate() {
            let part = (time - picture.start) / (picture.end - picture.start);
            if !(0. ..1.).contains(&part) {
                continue;
            }
            let x = left_side + (part * columns as f64) as u16;
            let style = if i == active {
                theme.strong()
            } else {
                theme.weak()
            };
            for row in 0..rows as u16 {
                buf.set_string(x, inner.y + row, "┊", style);
            }
            let name = if i == 0 { "A" } else { "B" };
            buf.set_string(x, inner.y + rows as u16, name, style);
        }
    }
    for y in 0..rows {
        for x in 0..columns {
            if let Some((c, trace)) = canvas.cell(x, y) {
                let place = (left_side + x as u16, inner.y + y as u16);
                buf[place].set_char(c).set_style(style(theme, trace));
            }
        }
    }
    // The number of each trace at the height of its last sample.
    let mut used = vec![];
    for (i, (line, _)) in picture.lines.iter().enumerate() {
        let Some(last) = line.last() else { continue };
        let value = last.last * shown.traces[i].scale;
        if value < axis.low || value > axis.high {
            continue;
        }
        let row = row_of(value, axis, rows, app.ascii) as u16;
        let column = used.iter().filter(|r| **r == row).count() as u16;
        used.push(row);
        if column < NUMBERS {
            let x = left_side + columns as u16 + column;
            buf.set_string(x, inner.y + row, (i + 1).to_string(), style(theme, i));
        }
    }
}

/// The times below the drawing: before now, or the time of day.
fn times(app: &App, columns: usize, start: f64, end: f64) -> Vec<String> {
    let parts = if columns >= 80 { 4 } else { 2 };
    let text = |i| {
        let before = (end - start) * (1. - i as f64 / parts as f64);
        if app.plotting.paused.is_some() {
            time_of_day((end - before) * 1000.)
        } else if i == parts {
            "now".into()
        } else {
            format!("-{}", span_text(before))
        }
    };
    (0..=parts).map(text).collect()
}
/// Texts at equal distances below a drawing, in the last line of `area`.
pub fn time_line(
    theme: Theme,
    buf: &mut Buffer,
    area: Rect,
    gutter: u16,
    columns: usize,
    texts: &[String],
) {
    let last = texts.len().saturating_sub(1).max(1);
    for (i, text) in texts.iter().enumerate() {
        let length = width(text);
        let x = i * columns / last;
        let x = x.saturating_sub(if i == 0 { 0 } else { length / 2 });
        let x = x.min(columns.saturating_sub(length));
        let mut pen = Pen::line(buf, area, area.height - 1);
        pen.x = area.x + gutter + x as u16;
        pen.put(text, theme.weak());
    }
}

/// A number in 11 columns or less.
fn number(v: f64) -> String {
    let decimals = match v.abs() {
        a if a >= 1000. => 1,
        a if a >= 1. => 3,
        _ => 6,
    };
    let text = format!("{v:.decimals$}");
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    let text = if text == "-0" { "0" } else { text };
    let wide = clean(&grouped(text));
    if width(&wide) <= 11 {
        wide
    } else if text.len() <= 11 {
        text.into()
    } else {
        format!("{v:.3e}")
    }
}

pub fn scale_text(scale: f64) -> String {
    if scale == 1. {
        String::new()
    } else {
        format!(" ×{}", format_number(scale))
    }
}

fn traces(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let shown = app.plot();
    let cursors = app.plotting.cursors.map(|c| c.0);
    let title = match cursors {
        Some([a, b]) => format!("Traces  B − A = {} s", number(b - a)),
        None => "Traces".into(),
    };
    let inner = frame(buf, area, &title, theme);
    let columns = inner.width as usize;
    // A wide terminal has room for a note after the unit.
    let note = if columns >= 90 { 26 } else { 0 };
    let name = columns
        .saturating_sub(3 + 4 * 12 + 1 + 8 + note)
        .clamp(16, 40);
    let heads = match cursors {
        Some(_) => ["Now", "A", "B", "B − A"],
        None => ["Now", "Min", "Max", "Mean"],
    };
    let mut head = format!("   {}", left("Trace", name));
    for h in heads {
        head += &format!(" {}", right(h, 11));
    }
    Pen::line(buf, inner, 0).put(&format!("{head} Unit"), theme.weak());
    let rows = inner.height.saturating_sub(1) as usize;
    let more = shown.traces.len() > rows;
    let list = shown.traces.iter().enumerate();
    for (i, trace) in list.take(if more { rows.saturating_sub(1) } else { rows }) {
        let mut pen = Pen::line(buf, inner, i as u16 + 1);
        row(app, trace, i, name, theme, &mut pen);
    }
    if more && rows > 0 {
        let text = format!("   and {} more: E shows all", shown.traces.len() + 1 - rows);
        Pen::line(buf, inner, rows as u16).put(&text, theme.weak());
    }
}

fn row(app: &App, trace: &Trace, i: usize, name: usize, theme: Theme, pen: &mut Pen) {
    let b = &trace.binding;
    let key = (b.space, b.address);
    let scale = scale_text(trace.scale);
    let room = name.saturating_sub(width(&scale));
    let label = format!("{}{scale}", cut(&clean(&b.name), room));
    pen.put(
        &format!("{}{} ", i + 1, if app.ascii { "-" } else { "━" }),
        style(theme, i),
    );
    pen.put(&left(&label, name), theme.plain());
    if !plot::usable(trace, app.profile()) {
        let text = "  ! Needs review: the map has a different entry";
        pen.put(text, theme.role(Role::Warn));
        return;
    }
    let meta = app.profile().metadata(b.space, &b.name);
    let entry = app.profile().entry_at(b.space, b.address);
    let reading = app.seen.get(&key).filter(|r| r.valid);
    let now = match (&entry, reading) {
        (Some(e), Some(r)) => value_text(e, r.value, DisplayFormat::Native, meta),
        _ => "—".into(),
    };
    let stats = app.plotting.picture.as_ref();
    let stats = stats.and_then(|p| p.lines.get(i)).and_then(|l| l.1);
    let mut values = vec![now];
    match app.plotting.cursors {
        Some((times, _)) => {
            let points = app.session.histories.get(&key);
            let read = |t| points.and_then(|p| plot::value_at(p, t));
            let read = |t| read(t).map(|v| plot::engineering(v, meta));
            let [a, b] = times.map(read);
            values.extend([a, b, a.zip(b).map(|(a, b)| b - a)].map(show));
        }
        None => values.extend(
            [
                stats.map(|s| s.low),
                stats.map(|s| s.high),
                stats.map(|s| s.mean),
            ]
            .map(show),
        ),
    }
    let trouble = app.trouble(key, true);
    for (n, v) in values.iter().enumerate() {
        let style = match trouble {
            Some((role, _)) if n == 0 => theme.role(role),
            _ => theme.plain(),
        };
        let mark = if n == 0 && trouble.is_some_and(|t| t.0 == Role::Warn) {
            "!"
        } else {
            " "
        };
        pen.put(mark, style).put(&right(v, 11), style);
    }
    let unit = meta.map_or_else(String::new, |m| clean(&m.unit));
    pen.put(&format!(" {unit}"), theme.plain());
    let (text, style) = if trace.hidden {
        ("hidden".into(), theme.weak())
    } else if let Some((role, text)) = trouble {
        (format!("{} {text}", glyph(role)), theme.role(role))
    } else if let Some(gap) = stats.and_then(|s| s.gap) {
        let gap = number((gap * 10.).round() / 10.);
        (format!("gap {gap} s"), theme.weak())
    } else {
        return;
    };
    // A cut note says nothing.
    if usize::from(pen.end - pen.x) > width(&text) {
        pen.put(" ", style).put(&text, style);
    }
}
fn show(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), number)
}
