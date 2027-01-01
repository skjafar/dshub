//! The address box, the devices on the network and the recent devices.
use super::{frame, glyph, Pen, Theme};
use crate::{
    address::Part,
    app::App,
    text::{clean, day, left},
};
use dshub_core::{communicator::now_ms, model::Role, session::SCAN_HINT};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
};

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let recent = &app.settings.recent;
    let below = (recent.len() as u16 + 3).clamp(4, 9);
    let own = 3 + u16::from(app.address.error.is_some());
    let [address, top, bottom] = Layout::vertical([
        Constraint::Length(own),
        Constraint::Min(4),
        Constraint::Length(below),
    ])
    .areas(area);
    address_box(app, theme, buf, address);
    let devices = &app.session.devices;
    let state = if app.session.scanning {
        "  Scan in progress".into()
    } else {
        format!("  {} found", devices.len())
    };
    let text = format!("Devices on the network{state}");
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
        let (mark, style) = if i == selected && !app.addressing() {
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
        let lines = if app.session.scanning {
            vec!["The scan needs some seconds."]
        } else if let Some(networks) = &app.session.unanswered {
            let mut lines = vec![SCAN_HINT, "I goes to the address box."];
            if !networks.is_empty() {
                lines.push("A queries all addresses of a network.");
            }
            lines
        } else {
            vec!["No device. S scans the network, I goes to the address."]
        };
        for (i, text) in lines.iter().enumerate() {
            if i + 1 < inner.height as usize {
                Pen::line(buf, inner, i as u16 + 1).put(&format!("  {text}"), theme.plain());
            }
        }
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

/// The IP address, the port and the transport.
fn address_box(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let form = &app.address;
    let inner = frame(buf, area, "Connect to an address", theme);
    let focus = |part| app.addressing() && form.focus == Some(part);
    let mut pen = Pen::line(buf, inner, 0);
    for (part, name, field, columns) in [
        (Part::Host, "  IP address  ", &form.host, 24),
        (Part::Port, "  Port  ", &form.port, 8),
    ] {
        pen.put(name, theme.plain());
        let end = pen.x + columns;
        // The usual port shows until the user types one.
        let usual = app.session.endpoint(form.host.text().trim(), app.udp);
        let usual = usual.map_or(app.session.ports.data(app.udp), |e| e.1);
        if field.text().is_empty() && part == Part::Port {
            if focus(part) {
                pen.put("▏", theme.role(Role::Accent));
            }
            pen.put(&usual.to_string(), theme.weak());
        } else if focus(part) && form.replace && !field.text().is_empty() {
            // The next text replaces the selected text.
            let (text, _) = field.parts(columns as usize);
            pen.put(&text, theme.selected());
            pen.put("▏", theme.role(Role::Accent));
        } else {
            pen.field(field, columns as usize, focus(part), theme);
        }
        pen.x = end;
    }
    let kind = if app.udp {
        "‹ UDP ›"
    } else {
        "‹ TCP ›"
    };
    let style = if focus(Part::Transport) {
        theme.selected()
    } else {
        theme.strong()
    };
    pen.put("  Transport  ", theme.plain()).put(kind, style);
    if let Some(e) = &form.error {
        let text = format!("  {} {}", glyph(Role::Error), clean(e));
        Pen::line(buf, inner, 1).put(&text, theme.role(Role::Error));
    }
}
