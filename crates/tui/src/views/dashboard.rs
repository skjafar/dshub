//! The Dashboard view: the widgets of the Profile in cards.
use super::{glyph, outcome, Pen, Theme};
use crate::{
    app::{value_text, App},
    dash::{bit_columns, bit_count, pad_rows, pad_width, Item, Place},
    plot::{self, Axis, Canvas},
    text::{clean, cut, left, right, width, wrap},
};
use dshub_core::{model::*, session::WriteOutcome};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

/// The columns of a value.
const VALUE: usize = 11;
const WRITE: &str = "[ Write ]";

/// The columns of a label. It leaves room for a value and a button.
fn label_width(columns: u16) -> usize {
    (columns as usize).saturating_sub(32).clamp(8, 24)
}
/// The columns of a unit: the rest of a line with a value, a button and its
/// result.
fn unit_width(columns: u16) -> usize {
    let used = label_width(columns) + VALUE + width(WRITE) + 5;
    (columns as usize).saturating_sub(used).clamp(4, 12)
}
/// The format of a widget. A decimal value shows with its scaling, as in DSHub.
pub fn format_of(format: DisplayFormat, meta: Option<&Metadata>) -> DisplayFormat {
    if format == DisplayFormat::Decimal && meta.and_then(Metadata::scaling).is_some() {
        DisplayFormat::Native
    } else {
        format
    }
}

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let state = &app.dash;
    let sheet = &state.sheet;
    let all = &app.profile().dashboards;
    let page = usize::from(area.height.saturating_sub(1));
    let mut pen = Pen::line(buf, area, 0);
    let Some(shown) = all.get(state.dashboard) else {
        pen.put(
            " The Profile has no dashboard. Make one in DSHub.",
            theme.plain(),
        );
        return;
    };
    pen.put(" ", theme.plain())
        .put(&clean(&shown.name), theme.strong())
        .put(
            &format!("  {} of {}", state.dashboard + 1, all.len()),
            theme.weak(),
        );
    if sheet.height > page {
        let last = (state.top + page).min(sheet.height);
        let text = format!("  rows {}–{last} of {}", state.top + 1, sheet.height);
        pen.put(&text, theme.weak());
        let more = match (state.top > 0, last < sheet.height) {
            (true, true) => "  ▲▼",
            (true, false) => "  ▲",
            _ => "  ▼",
        };
        pen.put(more, theme.role(Role::Accent));
    }
    if sheet.cards.is_empty() {
        let text = " This dashboard is empty. You can change it in DSHub.";
        Pen::line(buf, area, 1).put(text, theme.plain());
        return;
    }
    // A row of the sheet on the screen.
    let row_of = |y: usize| {
        let row = y.checked_sub(state.top).filter(|r| *r < page)?;
        Some(area.y + 1 + row as u16)
    };
    for card in &sheet.cards {
        let place = card.place;
        for row in 0..place.height {
            let Some(y) = row_of(place.y + usize::from(row)) else {
                continue;
            };
            let line = Rect::new(area.x + place.x, y, place.width, 1).intersection(area);
            let inside = usize::from(line.width).saturating_sub(2);
            let mut pen = Pen::line(buf, line, 0);
            if row == 0 {
                let title = if card.title.is_empty() {
                    String::new()
                } else {
                    format!(" {} ", cut(&card.title, inside.saturating_sub(2)))
                };
                pen.put("╭", theme.weak()).put(&title, theme.plain());
                let rest = inside.saturating_sub(width(&title));
                pen.put(&"─".repeat(rest), theme.weak())
                    .put("╮", theme.weak());
            } else if row + 1 == place.height {
                pen.put(&format!("╰{}╯", "─".repeat(inside)), theme.weak());
            } else {
                pen.put("│", theme.weak());
                pen.x = line.right() - 1;
                pen.put("│", theme.weak());
            }
        }
    }
    let selected = state.selected.and_then(|i| sheet.controls.get(i));
    for (i, item) in sheet.items.iter().enumerate() {
        let Place { x, y, .. } = item.place;
        if y >= state.top + page || y + usize::from(item.place.height) <= state.top {
            continue;
        }
        // A widget can be partly on the screen: draw it, then copy its rows.
        let size = Rect::new(0, 0, item.place.width, item.place.height);
        let mut own = Buffer::empty(size);
        let part = selected.filter(|c| c.item == i).map(|c| c.part);
        draw_item(app, item, part, theme, &mut own);
        for row in 0..size.height {
            let Some(to) = row_of(y + usize::from(row)) else {
                continue;
            };
            for column in 0..size.width {
                let place = (area.x + x + column, to);
                if place.0 < area.right() {
                    buf[place] = own[(column, row)].clone();
                }
            }
        }
    }
}

/// The values of one entry, ready to show.
struct Reading {
    entry: Entry,
    raw: Option<i32>,
    value: Option<f64>,
    text: String,
    unit: String,
    trouble: Option<(Role, &'static str)>,
}
fn reading(app: &App, b: &Binding, format: DisplayFormat, unit: &str, ms: u64) -> Option<Reading> {
    let profile = app.profile();
    if !b.matches(profile) {
        return None;
    }
    let entry = profile.entry_at(b.space, b.address)?;
    let meta = profile.metadata(b.space, &entry.name);
    let raw = app.seen.get(&(b.space, b.address));
    let raw = raw.filter(|r| r.valid).map(|r| r.value);
    let format = format_of(format, meta);
    let unit = match unit.trim() {
        "" => meta.map_or("", |m| m.unit.as_str()),
        unit => unit,
    };
    Some(Reading {
        raw,
        value: raw.map(|v| entry.engineering(v, meta)),
        text: raw.map_or_else(|| "—".into(), |v| value_text(&entry, v, format, meta)),
        unit: clean(unit.trim()),
        trouble: app.trouble((b.space, b.address), ms <= app.settings.poll_ms),
        entry,
    })
}
/// The style and the mark of a value: a problem with the reading comes before
/// a rule of the widget.
fn state(r: &Reading, rule: Option<&Threshold>, theme: Theme) -> (Style, &'static str) {
    match (r.trouble, rule) {
        (Some((Role::Idle, _)), _) => (theme.weak(), " "),
        (Some((role, _)), _) => (theme.role(role), glyph(role)),
        (None, Some(t)) => (theme.role(t.role), glyph(t.role)),
        (None, None) => (theme.plain(), " "),
    }
}
/// The text of the last result, as long as there is room for it.
fn result(pen: &mut Pen, done: Option<&WriteOutcome>, theme: Theme) {
    if let Some((role, text)) = done.map(|o| outcome(o.status)) {
        let room = usize::from(pen.end.saturating_sub(pen.x));
        let short: String = text.chars().take(1).collect();
        let text = if width(text) < room { text } else { &short };
        pen.put(" ", theme.plain()).put(text, theme.role(role));
    }
}
fn review(b: &Binding, theme: Theme, pen: &mut Pen) {
    pen.put("! Needs review: ", theme.role(Role::Warn));
    let text = format!("{} was at address {}", clean(&b.name), b.address);
    pen.put(&text, theme.plain());
}
fn arrow(d: Direction) -> &'static str {
    match d {
        Direction::Up => "↑",
        Direction::Down => "↓",
        Direction::Left => "←",
        Direction::Right => "→",
        Direction::UpLeft => "↖",
        Direction::UpRight => "↗",
        Direction::DownLeft => "↙",
        Direction::DownRight => "↘",
    }
}
fn bar(pen: &mut Pen, part: Option<f64>, columns: usize, style: Style, ascii: bool, theme: Theme) {
    let full = (part.unwrap_or(0.).clamp(0., 1.) * columns as f64).round() as usize;
    let (on, off) = if ascii { ("#", "-") } else { ("█", "░") };
    pen.put(&on.repeat(full), style)
        .put(&off.repeat(columns - full), theme.weak());
}

fn draw_item(app: &App, item: &Item, part: Option<usize>, theme: Theme, buf: &mut Buffer) {
    let w = &item.widget;
    let area = buf.area;
    let columns = area.width;
    let label = clean(w.label.trim());
    let names = label_width(columns);
    let units = unit_width(columns);
    let selected = |wanted: usize, style: Style| {
        if part == Some(wanted) {
            style.patch(theme.selected())
        } else {
            style
        }
    };
    // A control that cannot work now is weak.
    let ready = app.session.controlled() && !app.session.read_only;
    let usable = if ready { theme.strong() } else { theme.weak() };
    // Widgets with more than one line have their label first.
    let head = item.head();
    let lines = matches!(
        w.kind,
        WidgetKind::DeviceInfo
            | WidgetKind::DataTable
            | WidgetKind::AlarmList
            | WidgetKind::DirectionalControl
            | WidgetKind::StatusMatrix
    );
    if head > 0 && lines {
        Pen::line(buf, area, 0).put(&label, theme.weak());
    }
    match w.kind {
        WidgetKind::Label => {
            let mut style = match w.tone {
                TextTone::Normal => theme.plain(),
                TextTone::Weak => theme.weak(),
                TextTone::Accent => theme.role(Role::Accent),
            };
            if w.bold {
                style = style.patch(theme.strong());
            }
            for (row, line) in wrap(&label, columns.into()).iter().enumerate() {
                Pen::line(buf, area, row as u16).put(line, style);
            }
            return;
        }
        WidgetKind::Container => {
            Pen::line(buf, area, 0).put(&label, theme.strong());
            return;
        }
        WidgetKind::DeviceInfo => return device(app, theme, buf, head),
        WidgetKind::DataTable | WidgetKind::AlarmList => {
            return table(app, item, part, theme, buf);
        }
        WidgetKind::DirectionalControl => {
            let rows = pad_rows(w);
            let one = pad_width(columns);
            for (i, d) in w.directions.iter().enumerate() {
                let (column, row) = d.direction.cell();
                let row = rows.iter().position(|r| *r == row).unwrap_or(0) as u16;
                let name = match clean(d.label.trim()) {
                    name if name.is_empty() => arrow(d.direction).to_string(),
                    name => name,
                };
                let room = usize::from(one).saturating_sub(5);
                let mut pen = Pen::line(buf, area, head + row);
                pen.x = column as u16 * one;
                pen.put(&format!("[ {} ]", left(&name, room)), selected(i, usable));
            }
            // The last result, in the free middle or at the right side.
            let sent = w.directions.iter();
            let sent = sent.filter_map(|d| app.session.commands.get(&d.command));
            let last = sent.max_by(|a, b| a.sent_at.total_cmp(&b.sent_at));
            let middle = rows.iter().position(|r| *r == 1);
            let mut pen = Pen::line(buf, area, head + middle.unwrap_or(0) as u16);
            pen.x = if middle.is_some() { one } else { one * 3 };
            if middle.is_some() {
                pen.end = one * 2;
            }
            result(&mut pen, last, theme);
            if w.directions.is_empty() {
                Pen::line(buf, area, head).put("No directions", theme.weak());
            }
            return;
        }
        WidgetKind::Button => {
            let style = match w.style {
                _ if !ready => theme.weak(),
                ButtonStyle::Danger => theme.role(Role::Error).patch(theme.strong()),
                ButtonStyle::Neutral => theme.plain(),
                ButtonStyle::Action => theme.strong(),
            };
            let done = match (w.command, &w.binding) {
                (Some(code), _) => app.session.commands.get(&code),
                (None, Some(b)) => app.session.writes.get(&(b.space, b.address)),
                _ => None,
            };
            let moved = w.command.is_none();
            let moved = moved
                && w.binding
                    .as_ref()
                    .is_some_and(|b| !b.matches(app.profile()));
            let room = usize::from(columns).saturating_sub(6);
            let mut pen = Pen::line(buf, area, 0);
            pen.put(&format!("[ {} ]", cut(&label, room)), selected(0, style));
            if moved {
                pen.put(" !", theme.role(Role::Warn));
            } else if let Some((role, text)) = done.map(|o| outcome(o.status)) {
                let mark: String = text.chars().take(1).collect();
                pen.put(" ", theme.plain()).put(&mark, theme.role(role));
            }
            return;
        }
        _ => {}
    }
    // The other kinds show one entry.
    let Some(b) = &w.binding else {
        let text = format!("{label}  No entry is selected in DSHub");
        Pen::line(buf, area, 0).put(text.trim(), theme.weak());
        return;
    };
    let ms = match w.kind {
        WidgetKind::MiniPlot => w.poll_ms,
        _ => app.settings.poll_ms,
    };
    let Some(r) = reading(app, b, w.format, &w.unit, ms) else {
        let mut pen = Pen::line(buf, area, 0);
        review(b, theme, &mut pen);
        return;
    };
    let rule = r
        .value
        .and_then(|v| w.thresholds.iter().find(|t| t.matches(v)));
    let (style, mark) = state(&r, rule, theme);
    let done = app.session.writes.get(&(b.space, b.address));
    let value = |pen: &mut Pen, text: &str| {
        pen.put(mark, style)
            .put(&right(text, VALUE), style)
            .put(&format!(" {}", left(&r.unit, units)), theme.plain());
    };
    // The words of the rule, or of the problem.
    let words = match (r.trouble, rule) {
        (Some((_, text)), _) => text.to_string(),
        (None, Some(t)) => clean(t.label.trim()),
        _ => String::new(),
    };
    let mut pen = Pen::line(buf, area, 0);
    match w.kind {
        WidgetKind::ValueRead | WidgetKind::Gauge | WidgetKind::ProgressBar => {
            let text = match r.value {
                Some(v) if w.scaled => {
                    clean(&grouped(&format!("{:.*}", w.decimals.min(9), v * w.factor)))
                }
                _ => r.text.clone(),
            };
            let shown = w.kind != WidgetKind::ProgressBar || w.show_value;
            pen.put(&left(&label, names), theme.weak());
            value(&mut pen, if shown { &text } else { "" });
            pen.put(" ", theme.plain()).put(&words, style);
            let mut pen = Pen::line(buf, area, 1);
            if w.kind == WidgetKind::ValueRead {
                if w.scaled && w.show_raw {
                    let text = format!("Raw {} {}", r.text, clean(w.secondary_unit.trim()));
                    pen.x += names as u16 + 1;
                    pen.put(text.trim_end(), theme.weak());
                }
                return;
            }
            if w.max <= w.min {
                pen.put("The maximum must be more than the minimum", theme.weak());
                return;
            }
            let part = r.value.map(|v| (v - w.min) / (w.max - w.min));
            let limit = |v: f64| clean(&grouped(&format_number(v)));
            let (low, high) = (limit(w.min), limit(w.max));
            let limits = w.kind == WidgetKind::Gauge || w.show_limits;
            let mut room = usize::from(columns);
            if limits {
                room = room.saturating_sub(width(&low) + width(&high) + 2);
                pen.put(&format!("{low} "), theme.weak());
            }
            let fill = match (r.trouble, rule) {
                (None, None) => theme.role(Role::Accent),
                _ => style,
            };
            bar(&mut pen, part, room, fill, app.ascii, theme);
            if limits {
                pen.put(&format!(" {high}"), theme.weak());
            }
        }
        WidgetKind::StateLed | WidgetKind::LedIndicator => {
            pen.put(&left(&label, names), theme.weak())
                .put(" ", theme.plain());
            let (style, mark, text) = match (r.trouble, rule) {
                (Some((Role::Idle, _)), _) => (theme.weak(), "—", words),
                (Some((role, _)), Some(t)) => {
                    let text = format!("{} ({words})", clean(t.label.trim()));
                    (theme.role(role), glyph(role), text)
                }
                (Some((role, _)), None) => (theme.role(role), glyph(role), words),
                (None, Some(t)) => (theme.role(t.role), glyph(t.role), words),
                // No state agrees: the lamp is off, and the value helps.
                (None, None) => (theme.weak(), "○", r.text.clone()),
            };
            pen.put(mark, style).put(&format!(" {text}"), style);
        }
        WidgetKind::Dropdown => {
            pen.put(&left(&label, names), theme.weak()).put(mark, style);
            let current = app.option_of(w, &r.entry, r.raw);
            let text = match current.and_then(|i| w.options.get(i)) {
                Some(o) => clean(&o.label),
                None => r.text.clone(),
            };
            let room = usize::from(pen.end.saturating_sub(pen.x)).saturating_sub(7);
            let text = format!("‹ {} ›", cut(&text, room));
            pen.put(&text, selected(0, usable));
            result(&mut pen, done, theme);
        }
        WidgetKind::ValueWrite => {
            pen.put(&left(&label, names), theme.weak());
            value(&mut pen, if w.show_value { &r.text } else { "" });
            pen.put(" ", theme.plain()).put(WRITE, selected(0, usable));
            result(&mut pen, done, theme);
        }
        WidgetKind::StatusMatrix => {
            let meta = app.profile().metadata(b.space, &b.name);
            let named = meta.filter(|m| !m.bits.is_empty());
            let (across, one) = bit_columns(named.is_some(), columns);
            let bits = bit_count(w);
            for i in 0..bits {
                let bit = (bits - 1 - i) as u8;
                let on = r.raw.map(|v| v as u32 & (1 << bit) != 0);
                let (style, mark) = match on {
                    Some(true) => (theme.role(w.set_role), "●"),
                    Some(false) => (theme.weak(), "○"),
                    None => (theme.weak(), "—"),
                };
                let mut pen = Pen::line(buf, area, head + i / across);
                pen.x += i % across * one;
                let name = named.and_then(|m| m.bit_name(bit));
                match name {
                    Some(name) => {
                        let text = left(&clean(name), usize::from(one).saturating_sub(3));
                        pen.put(mark, style).put(&format!(" {text}"), style);
                    }
                    None => {
                        pen.put(&format!("{bit:>2}"), theme.weak()).put(mark, style);
                    }
                }
            }
        }
        WidgetKind::MiniPlot => {
            if head > 0 {
                let name = if item.own { "Now" } else { &label };
                pen.put(&left(name, names), theme.weak());
                value(&mut pen, &r.text);
                pen.put(" ", theme.plain()).put(&words, style);
            }
            mini(app, w, b, theme, buf, head);
        }
        _ => {}
    }
}

/// The right side of a small plot: its last sample, as in DSHub.
pub fn mini_end(app: &App, w: &Widget, b: &Binding, columns: u16) -> Option<f64> {
    let last = app.session.histories.get(&(b.space, b.address))?.back()?[0];
    let dots = mini_columns(columns) * Canvas::dots(app.ascii).0;
    Some(plot::live_end(last, w.time_span.max(1.), dots))
}
/// The columns for the numbers of a small plot.
const AXIS: u16 = 8;
fn mini_columns(columns: u16) -> usize {
    columns.saturating_sub(AXIS + 1).max(1).into()
}
fn mini(app: &App, w: &Widget, b: &Binding, theme: Theme, buf: &mut Buffer, head: u16) {
    let area = buf.area;
    let rows = usize::from(area.height.saturating_sub(head));
    let columns = mini_columns(area.width);
    for row in head..area.height {
        let mut pen = Pen::line(buf, area, row);
        pen.x = AXIS;
        pen.put("│", theme.weak());
    }
    let Some(end) = mini_end(app, w, b, area.width) else {
        return;
    };
    let Some(points) = app.session.histories.get(&(b.space, b.address)) else {
        return;
    };
    let meta = app.profile().metadata(b.space, &b.name);
    let dots = columns * Canvas::dots(app.ascii).0;
    let start = end - w.time_span.max(1.);
    let value = |v| plot::engineering(v, meta);
    let (line, _) = plot::columns(points, start, end, dots, value);
    let low = line.iter().map(|c| c.low).fold(f64::INFINITY, f64::min);
    let high = line
        .iter()
        .map(|c| c.high)
        .fold(f64::NEG_INFINITY, f64::max);
    if low > high || !low.is_finite() || !high.is_finite() {
        return;
    }
    let axis = Axis::automatic(low, high, 2);
    let mut canvas = Canvas::new(columns, rows, app.ascii);
    canvas.draw(&line, axis, 1., 0);
    for (row, v) in [(head, axis.high), (area.height - 1, axis.low)] {
        let text = right(&clean(&grouped(&format_number(v))), usize::from(AXIS) - 1);
        Pen::line(buf, area, row).put(&text, theme.weak());
    }
    for y in 0..rows {
        for x in 0..columns {
            if let Some((c, _)) = canvas.cell(x, y) {
                buf[(AXIS + 1 + x as u16, head + y as u16)]
                    .set_char(c)
                    .set_style(theme.colour(Color::Cyan));
            }
        }
    }
}

fn device(app: &App, theme: Theme, buf: &mut Buffer, head: u16) {
    let area = buf.area;
    let Some(c) = &app.session.connection else {
        Pen::line(buf, area, head).put("Not connected", theme.weak());
        return;
    };
    let (role, state) = if c.reconnecting {
        (Role::Warn, "Reconnecting")
    } else if app.session.connected() {
        (Role::Ok, "Connected")
    } else {
        (Role::Error, "Connection lost")
    };
    let control = if app.session.controlled() {
        "This session".to_string()
    } else {
        dshub_core::session::control_interface_name(c.control_state as i32).to_string()
    };
    let lines = [
        (
            "State",
            format!("{} {state}", glyph(role)),
            theme.role(role),
        ),
        (
            "Device",
            app.device_name().unwrap_or_else(|| "—".into()),
            theme.plain(),
        ),
        (
            "Address",
            format!("{}:{}", clean(&c.ip), c.port),
            theme.plain(),
        ),
        ("Control", control, theme.plain()),
    ];
    for (row, (name, text, style)) in lines.into_iter().enumerate() {
        Pen::line(buf, area, head + row as u16)
            .put(&left(name, 10), theme.weak())
            .put(&text, style);
    }
}

/// A Data Table or an Alarm List.
fn table(app: &App, item: &Item, part: Option<usize>, theme: Theme, buf: &mut Buffer) {
    let (w, area) = (&item.widget, buf.area);
    let names = label_width(area.width);
    let units = unit_width(area.width);
    let alarms = w.kind == WidgetKind::AlarmList;
    if w.show_header {
        let text = format!(
            "{} {} {}",
            left("Name", names),
            right("Value", VALUE),
            left("Unit", units)
        );
        Pen::line(buf, area, item.head()).put(&text, theme.weak());
    }
    let ready = app.session.controlled() && !app.session.read_only;
    let mut line = item.first_row();
    let mut unknown = false;
    for (i, b) in w.rows.iter().enumerate() {
        let row_style = w.row_styles.get(&b.name);
        let format = row_style.map_or(w.format, |s| s.format);
        let Some(r) = reading(app, b, format, "", app.settings.poll_ms) else {
            review(b, theme, &mut Pen::line(buf, area, line));
            line += 1;
            continue;
        };
        let rules = row_style.map_or(&w.thresholds, |s| &s.thresholds);
        let rule = r.value.and_then(|v| rules.iter().find(|t| t.matches(v)));
        let active = rule.is_some_and(|t| matches!(t.role, Role::Warn | Role::Error));
        if alarms && !w.show_inactive && r.value.is_some() && !active {
            unknown |= r.trouble.is_some();
            continue;
        }
        let name = row_style
            .map(|s| clean(s.label.trim()))
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| clean(&b.name));
        let (style, mark) = state(&r, rule, theme);
        let words = rule.map_or(String::new(), |t| clean(t.label.trim()));
        let mut pen = Pen::line(buf, area, line);
        line += 1;
        pen.put(&left(&name, names), theme.plain()).put(mark, style);
        if alarms && !words.is_empty() {
            // The words of an alarm say more than its number.
            pen.put(&format!(" {words}"), style);
            continue;
        }
        pen.put(&right(&r.text, VALUE), style)
            .put(&format!(" {}", left(&r.unit, units)), theme.plain());
        if !alarms && r.entry.writable && b.space != Space::SysRegister {
            let mut style = if ready { theme.strong() } else { theme.weak() };
            if part == Some(i) {
                style = style.patch(theme.selected());
            }
            pen.put(" ", theme.plain()).put(WRITE, style);
            let done = app.session.writes.get(&(b.space, b.address));
            result(&mut pen, done, theme);
        } else {
            pen.put(&format!(" {words}"), style);
        }
    }
    if line == item.first_row() {
        let (style, text) = match (w.rows.is_empty(), unknown) {
            (true, _) => (theme.weak(), "No entries"),
            (_, true) => (theme.role(Role::Warn), "! The values are old"),
            _ => (theme.role(Role::Ok), "✔ No active alarms"),
        };
        Pen::line(buf, area, line).put(text, style);
    }
}
