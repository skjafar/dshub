//! The devices on the network and the recent devices.
use super::{frame, Pen, Theme};
use crate::{
    app::App,
    text::{clean, day, left},
};
use dshub_core::communicator::now_ms;
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
};

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let recent = &app.settings.recent;
    let below = (recent.len() as u16 + 3).clamp(4, 9);
    let [top, bottom] =
        Layout::vertical([Constraint::Min(4), Constraint::Length(below)]).areas(area);
    let devices = &app.session.devices;
    let state = if app.session.scanning {
        "  Scan in progress".into()
    } else {
        format!("  {} found", devices.len())
    };
    let kind = if app.udp { "UDP" } else { "TCP" };
    let text = format!("Devices on the network{state}  Transport: {kind}");
    let inner = frame(buf, top, &text, theme);
    let columns = |a: &str, b: &str, c: &str, d: &str, e: &str| {
        format!(
            "  {} {} {} {} {}",
            left(a, 20),
            left(b, 21),
            left(c, 14),
            left(d, 9),
            e
        )
    };
    let selected = app.connect.selected;
    let row = |buf: &mut Buffer, area: Rect, row: usize, i: usize, text: &str| {
        let (mark, style) = if i == selected {
            ("▸", theme.selected())
        } else {
            (" ", theme.plain())
        };
        let text = left(text.get(1..).unwrap_or(""), area.width as usize - 1);
        Pen::line(buf, area, row as u16)
            .put(mark, style)
            .put(&text, style);
    };
    // The selected device stays on the screen.
    let page = (inner.height as usize).saturating_sub(1).max(1);
    let first = (selected.min(devices.len().saturating_sub(1)) + 1).saturating_sub(page);
    Pen::line(buf, inner, 0).put(
        &columns("Name", "Address", "Board", "Firmware", "Ports"),
        theme.weak(),
    );
    for (i, d) in devices.iter().enumerate().skip(first).take(page) {
        let version = format!("{}.{}", d.firmware_version >> 8, d.firmware_version & 0xff);
        let text = columns(
            &clean(&d.board_name),
            &clean(&d.ip_address),
            &clean(&app.profile().board_type_name(d.board_type)),
            &version,
            &format!("TCP {} UDP {}", d.tcp_port, d.udp_port),
        );
        row(buf, inner, i - first + 1, i, &text);
    }
    if devices.is_empty() {
        let text = if app.session.scanning {
            "  The scan needs some seconds."
        } else {
            "  No device. s scans the network, i takes an address."
        };
        Pen::line(buf, inner, 1).put(text, theme.plain());
    }
    let inner = frame(buf, bottom, "Recent", theme);
    Pen::line(buf, inner, 0).put(
        &columns("Name", "Address", "Transport", "Used", "Profile"),
        theme.weak(),
    );
    for (i, r) in recent.iter().enumerate() {
        let id = r.profile.as_ref();
        let profile = app.profiles.iter().find(|p| Some(&p.id) == id);
        let text = columns(
            &clean(r.name.as_deref().unwrap_or("–")),
            &clean(&r.address),
            if r.udp { "UDP" } else { "TCP" },
            day(r.used, now_ms()).trim_start_matches("today "),
            &profile.map_or_else(String::new, |p| clean(&p.name)),
        );
        row(buf, inner, i + 1, devices.len() + i, &text);
    }
    if recent.is_empty() {
        Pen::line(buf, inner, 1).put("  No recent device", theme.weak());
    }
}
