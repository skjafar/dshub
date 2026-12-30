//! The commands of the Profile and of the library.
use super::{frame, outcome, title, Pen, Theme};
use crate::{
    app::App,
    text::{clean, left},
};
use ratatui::{buffer::Buffer, layout::Rect};

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let commands = app.command_list();
    let list = &app.commands;
    let all = app.profile().commands().len();
    let inner = frame(
        buf,
        area,
        &title("Commands", commands.len(), all, list),
        theme,
    );
    // Code, result and spaces: 7 + 13 + 2.
    let text = (inner.width as usize).saturating_sub(22);
    let name = 28.min(text / 2);
    let line = |code: &str, a: &str, b: &str| {
        format!("{code:>6} {} {} ", left(a, name), left(b, text - name))
    };
    Pen::line(buf, inner, 0)
        .put(&line("Code", "Command", "  Description"), theme.weak())
        .put("Last result", theme.weak());
    let page = (inner.height as usize).saturating_sub(1);
    for (row, c) in commands.iter().skip(list.top).take(page).enumerate() {
        let base = if list.top + row == list.selected {
            theme.selected()
        } else {
            theme.plain()
        };
        let mark = if c.critical { "! " } else { "  " };
        let text = line(
            &c.code.to_string(),
            &clean(&c.name),
            &format!("{mark}{}", clean(&c.description)),
        );
        let done = app.session.commands.get(&c.code);
        let (style, result) = match done.map(|o| outcome(o.status)) {
            Some((role, text)) => (base.patch(theme.role(role)), text),
            None => (base, ""),
        };
        Pen::line(buf, inner, row as u16 + 1)
            .put(&text, base)
            .put(&left(result, 13), style);
    }
    if commands.is_empty() {
        Pen::line(buf, inner, 1).put(" No name agrees with the filter", theme.weak());
    }
}
