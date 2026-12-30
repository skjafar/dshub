//! The messages of the application and of the connection.
use super::{frame, glyph, title, Pen, Theme};
use crate::{
    app::App,
    text::{clean, time_of_day, wrap},
};
use dshub_core::{model::Role, types::LogLevel};
use ratatui::{buffer::Buffer, layout::Rect};

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let lines = app.log_lines();
    let mut text = title("Log", lines.len(), app.session.logs.len(), &app.log);
    if !app.follow {
        text += "  End shows the newest";
    }
    let inner = frame(buf, area, &text, theme);
    // Time, glyph and spaces: 9 + 2.
    let columns = (inner.width as usize).saturating_sub(11);
    let height = inner.height as usize;
    // From the selected message up, until the screen is full.
    let mut shown = vec![];
    let last = app.log.selected.min(lines.len().saturating_sub(1));
    for l in lines.iter().take(last + 1).rev() {
        let role = match l.level {
            LogLevel::Info | LogLevel::Packet => Role::Idle,
            LogLevel::Success => Role::Ok,
            LogLevel::Warning => Role::Warn,
            LogLevel::Error => Role::Error,
        };
        let parts = wrap(&clean(&l.message), columns);
        for (i, part) in parts.into_iter().enumerate().rev() {
            let start = (i == 0).then(|| (time_of_day(l.timestamp), glyph(role)));
            shown.push((start, role, part));
        }
        if shown.len() >= height {
            break;
        }
    }
    shown.truncate(height);
    for (row, (start, role, text)) in shown.iter().rev().enumerate() {
        let (time, mark) = start.clone().unwrap_or((" ".repeat(8), " "));
        let style = match role {
            Role::Idle => theme.plain(),
            role => theme.role(*role),
        };
        Pen::line(buf, inner, row as u16)
            .put(&format!("{time} "), theme.weak())
            .put(&format!("{mark} {text}"), style);
    }
    if lines.is_empty() {
        Pen::line(buf, inner, 0).put(" No messages", theme.weak());
    }
}
