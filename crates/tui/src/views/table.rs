//! Registers, Parameters and System.
use super::{frame, glyph, inspector, outcome, title, Pen, Theme};
use crate::{
    app::{short_name, value_name, value_text, App},
    text::{clean, left, right, width},
};
use dshub_core::model::*;
use ratatui::{buffer::Buffer, layout::Rect};

const WRITE: usize = 11;

pub fn draw(app: &App, space: Space, theme: Theme, buf: &mut Buffer, area: Rect) {
    let mut table = area;
    if app.inspecting() {
        let columns = if app.wide() { 30 } else { 40 };
        table.width -= columns;
        let side = Rect::new(table.right(), area.y, columns, area.height);
        inspector::draw(app, theme, buf, side);
    }
    let list = &app.tables[space as usize];
    let entries = app.entries(space);
    let parsed = app.profile().parsed(space);
    let mut text = title(space.title(), entries.len(), parsed.entries.len(), list);
    text += &if app.auto[space as usize] {
        format!("  ⟳ {} ms", app.settings.poll_ms)
    } else {
        "  Auto-read off".into()
    };
    if app.format != DisplayFormat::Native {
        text += &format!("  {}", app.format.title());
    }
    let inner = frame(buf, table, &text, theme);
    if parsed.entries.is_empty() {
        let text = match parsed.errors.first() {
            Some(e) => format!("The map has an error: {}", clean(e)),
            None => "The Profile has no entries here. P selects a Profile.".into(),
        };
        Pen::line(buf, inner, 0).put(&text, theme.plain());
        return;
    }
    let profile = app.profile();
    // The columns after the name. The unit column also shows value names.
    let labels = |e: &Entry| {
        let meta = profile.metadata(space, &e.name);
        let unit = meta.map_or(0, |m| width(&clean(&m.unit)));
        let names = meta.map_or(0, |m| {
            let names = m
                .value_list
                .iter()
                .map(|v| width(short_name(&clean(&v.label))));
            names.max().unwrap_or(0)
        });
        if unit > 0 {
            unit
        } else {
            names
        }
    };
    let unit = parsed.entries.iter().map(labels).max().unwrap_or(0);
    let unit = unit.clamp(4, if inner.width >= 100 { 14 } else { 8 });
    let value = match app.format {
        DisplayFormat::Binary => 32,
        _ => 13,
    };
    // Address, marks and spaces: 5 + 2 + 1 + 1 + 2 + 1.
    let writes = space != Space::SysRegister;
    let fixed = 12 + value + unit + if writes { WRITE + 1 } else { 0 };
    // In a wide terminal, the values stay near the names.
    let names = parsed.entries.iter().map(|e| width(&clean(&e.name)));
    let longest = names.max().unwrap_or(0).max(24);
    let name = (inner.width as usize).saturating_sub(fixed);
    let name = name.min(longest).max(8);
    let mut pen = Pen::line(buf, inner, 0);
    let mut head = format!(
        " Addr {}  {} {}",
        left("Name", name),
        right("Value", value),
        left("Unit", unit)
    );
    if writes {
        head += "    Last write";
    }
    pen.put(&head, theme.weak());
    for (row, e) in app.visible(space).iter().enumerate() {
        let key = (space, e.address);
        let meta = profile.metadata(space, &e.name);
        let selected = list.top + row == list.selected;
        let base = if selected {
            theme.selected()
        } else {
            theme.plain()
        };
        let trouble = app.trouble(key, app.auto[space as usize]);
        let reading = app.seen.get(&key);
        let shown = match reading {
            Some(r) if r.valid => value_text(e, r.value, app.format, meta),
            _ => "—".into(),
        };
        // The unit, or the name of the value if there is no unit.
        let label = meta.map_or_else(String::new, |m| clean(&m.unit));
        let label = match reading.filter(|r| r.valid && label.is_empty()) {
            Some(r) => {
                let name = value_name(e, r.value, meta).unwrap_or_default();
                short_name(&name).to_string()
            }
            None => label,
        };
        let writable = e.writable && writes;
        let mut pen = Pen::line(buf, inner, row as u16 + 1);
        pen.put(
            &format!("{:>5} {}", e.address, left(&clean(&e.name), name)),
            base,
        );
        let (mark, style) = match trouble {
            // A value that was never read shows a dash, and needs no mark.
            Some((role, _)) if role != Role::Idle => (glyph(role), base.patch(theme.role(role))),
            Some(_) => (" ", base.patch(theme.weak())),
            None => (" ", base),
        };
        pen.put(&format!(" {mark}"), style);
        pen.put(&right(&shown, value), style);
        pen.put(&format!(" {} ", left(&label, unit)), base);
        pen.put(if writable { "RW" } else { "R " }, base);
        if writes {
            let done = app.session.writes.get(&key).map(|o| outcome(o.status));
            let (style, text) = match done {
                Some((role, text)) => (base.patch(theme.role(role)), text),
                None => (base, ""),
            };
            pen.put(" ", base).put(&left(text, WRITE), style);
        }
    }
    if entries.is_empty() {
        Pen::line(buf, inner, 1).put(" No name agrees with the filter", theme.weak());
    }
}
