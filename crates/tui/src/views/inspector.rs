//! All facts about the selected entry.
use super::{frame, glyph, Pen, Theme};
use crate::{
    app::{value_name, value_text, App},
    plot::engineering,
    text::{clean, time_of_day, wrap},
};
use dshub_core::{communicator::now_ms, model::*};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let inner = frame(buf, area, "Inspector", theme);
    let Some((space, e)) = app.selected() else {
        return;
    };
    let columns = inner.width as usize;
    let mut lines: Vec<(String, Style)> = vec![];
    let mut add = |text: String, style: Style| {
        lines.extend(wrap(&text, columns).into_iter().map(|l| (l, style)));
    };
    let meta = app.profile().metadata(space, &e.name);
    let key = (space, e.address);
    add(clean(&e.name), theme.strong());
    add(format!("Address  {}", e.address), theme.plain());
    add(format!("Type     {}", e.data_type), theme.plain());
    let writable = e.writable && space != Space::SysRegister;
    let access = if writable { "read, write" } else { "read-only" };
    add(format!("Access   {access}"), theme.plain());
    let polled = app.auto[space as usize];
    let reading = app.seen.get(&key);
    if let Some(r) = reading.filter(|r| r.valid) {
        let unit = meta.map_or("", |m| m.unit.as_str());
        let value = value_text(&e, r.value, DisplayFormat::Native, meta);
        add(format!("Value    {value} {}", clean(unit)), theme.plain());
        if let Some(name) = value_name(&e, r.value, meta) {
            add(format!("         {name}"), theme.plain());
        }
        add(format!("Raw      0x{:08X}", r.value as u32), theme.plain());
    }
    if let Some(m) = meta {
        let unit = clean(&m.unit);
        let number =
            |v: Option<f64>| v.map_or_else(|| "–".into(), |v| clean(&grouped(&format_number(v))));
        if m.min.is_some() || m.max.is_some() {
            add(
                format!("Limits   {} … {} {unit}", number(m.min), number(m.max)),
                theme.plain(),
            );
        }
        if let Some((scale, offset)) = m.scaling() {
            let text = format!(
                "Scaling  × {} + {}",
                format_number(scale),
                format_number(offset)
            );
            add(text, theme.plain());
        }
    }
    if let Some(r) = reading {
        add(
            format!("Read at  {}", time_of_day(r.timestamp)),
            theme.plain(),
        );
    }
    if let Some((role, text)) = app.trouble(key, polled) {
        add(format!("{} {text}", glyph(role)), theme.role(role));
    }
    let plots = app.plots_with(&Binding::new(space, &e));
    if !plots.is_empty() {
        add(format!("Plot     {}", plots.join(", ")), theme.plain());
    }
    if let Some(o) = app.session.writes.get(&key) {
        let (role, text) = super::outcome(o.status);
        add(format!("Write    {text}"), theme.role(role));
        if let Some(status) = o.refusal {
            let reason = dshub_core::communicator::refusal(status);
            add(reason, theme.role(role));
        }
    }
    if let Some(m) = meta.filter(|m| !m.description.is_empty()) {
        add(String::new(), theme.plain());
        add(clean(&m.description), theme.plain());
    }
    if let Some(points) = app.session.histories.get(&key).filter(|h| h.len() > 1) {
        // A plot can keep more than 60 s.
        let now = now_ms() / 1000.;
        let points: Vec<[f64; 2]> = points
            .iter()
            .filter(|p| p[0] > now - 60.)
            .map(|p| [p[0], engineering(p[1], meta)])
            .collect();
        let (line, low, high) = sparkline(&points, now, columns);
        add(String::new(), theme.plain());
        add("Last 60 s".into(), theme.weak());
        lines.push((line, theme.role(Role::Accent)));
        let number = |v| clean(&grouped(&format_number(v)));
        lines.push((
            format!("min {}  max {}", number(low), number(high)),
            theme.plain(),
        ));
    }
    if let Some(m) = meta.filter(|m| !m.value_list.is_empty()) {
        lines.push((String::new(), theme.plain()));
        for v in &m.value_list {
            lines.push((
                format!("{:>5}  {}", clean(&v.value), clean(&v.label)),
                theme.weak(),
            ));
        }
    }
    for (row, (text, style)) in lines.iter().take(inner.height as usize).enumerate() {
        Pen::line(buf, inner, row as u16).put(text, *style);
    }
}

/// The highest value of each column of the last 60 s, and the lowest and
/// highest value of all.
fn sparkline(points: &[[f64; 2]], now: f64, columns: usize) -> (String, f64, f64) {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    // The columns move in full steps, so that old columns do not change.
    let step = 60. / columns.max(1) as f64;
    let end = (now / step).ceil();
    let mut tops: Vec<Option<f64>> = vec![None; columns];
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for [t, v] in points {
        (low, high) = (low.min(*v), high.max(*v));
        let place = columns as f64 - (end - (t / step).floor());
        if place >= 0. && (place as usize) < columns {
            let top = &mut tops[place as usize];
            *top = Some(top.map_or(*v, |old| old.max(*v)));
        }
    }
    let bar = |v: f64| {
        let part = if high > low {
            (v - low) / (high - low)
        } else {
            0.
        };
        BARS[((part * 7.).round() as usize).min(7)]
    };
    let line = tops.iter().map(|t| t.map_or(' ', bar)).collect();
    (line, low, high)
}
