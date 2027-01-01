//! The pictures of the views. Nothing here changes the state.
mod commands;
mod connect;
pub mod dashboard;
mod dialogs;
mod inspector;
mod log;
pub mod plot;
pub mod stream;
mod table;

use crate::{
    app::{App, View, SMALLEST},
    text::{clean, cut, width, Field},
};
use dshub_core::{communicator::now_ms, model::Role, session::OutcomeStatus, types::InterfaceType};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    symbols::border,
    widgets::{Block, Widget},
};

/// The styles use only the 16 colours of the terminal, and no fixed black or
/// white, so they follow its theme.
#[derive(Clone, Copy)]
pub struct Theme {
    colour: bool,
}
impl Theme {
    pub fn from_env() -> Self {
        let no = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self { colour: !no }
    }
    pub fn plain(self) -> Style {
        Style::new()
    }
    pub fn weak(self) -> Style {
        Style::new().add_modifier(Modifier::DIM)
    }
    pub fn strong(self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }
    pub fn selected(self) -> Style {
        Style::new().add_modifier(Modifier::REVERSED)
    }
    pub fn colour(self, colour: Color) -> Style {
        if self.colour {
            Style::new().fg(colour)
        } else {
            Style::new()
        }
    }
    pub fn role(self, role: Role) -> Style {
        let colour = match role {
            Role::Ok => Color::Green,
            Role::Warn => Color::Yellow,
            Role::Error => Color::Red,
            Role::Info | Role::Accent => Color::Cyan,
            Role::Idle => return self.weak(),
        };
        self.colour(colour)
    }
}
/// A status always has a glyph also, because colour alone is not sufficient.
pub fn glyph(role: Role) -> &'static str {
    match role {
        Role::Ok => "✔",
        Role::Warn => "!",
        Role::Error => "✖",
        Role::Info | Role::Accent => "●",
        Role::Idle => "·",
    }
}
pub fn outcome(status: OutcomeStatus) -> (Role, &'static str) {
    match status {
        OutcomeStatus::Sending => (Role::Info, "… Sending"),
        OutcomeStatus::Confirmed => (Role::Ok, "✔ Confirmed"),
        OutcomeStatus::Refused => (Role::Error, "✖ Refused"),
        OutcomeStatus::Unknown => (Role::Warn, "? Unknown"),
    }
}

/// A place to draw: parts of a line, one after the other.
pub struct Pen<'a> {
    pub buf: &'a mut Buffer,
    pub x: u16,
    pub y: u16,
    /// The first column that this line cannot use.
    pub end: u16,
}
impl<'a> Pen<'a> {
    /// The line `row` of `area`.
    pub fn line(buf: &'a mut Buffer, area: Rect, row: u16) -> Self {
        let inside = row < area.height;
        Self {
            buf,
            x: area.x,
            y: area.y + row.min(area.height.saturating_sub(1)),
            end: if inside { area.right() } else { area.x },
        }
    }
    pub fn put(&mut self, text: &str, style: Style) -> &mut Self {
        let room = self.end.saturating_sub(self.x) as usize;
        let text = cut(text, room);
        if !text.is_empty() {
            self.buf.set_stringn(self.x, self.y, &text, room, style);
            self.x += width(&text) as u16;
        }
        self
    }
    /// A text field with its cursor.
    pub fn field(&mut self, field: &Field, columns: usize, active: bool, theme: Theme) {
        let (before, after) = field.parts(columns);
        let end = self.x + columns as u16;
        self.put(&before, theme.strong());
        if active {
            self.put("▏", theme.role(Role::Accent));
        }
        self.put(&after, theme.strong());
        self.x = end;
    }
}

/// A frame with a title; returns the area in it.
pub fn frame(buf: &mut Buffer, area: Rect, title: &str, theme: Theme) -> Rect {
    let block = Block::bordered()
        .border_set(border::ROUNDED)
        .border_style(theme.weak());
    let inner = block.inner(area);
    block.render(area, buf);
    if area.width > 4 {
        let line = Rect::new(area.x + 1, area.y, area.width - 2, 1);
        Pen::line(buf, line, 0).put(&format!(" {title} "), theme.plain());
    }
    inner
}
/// The title of a list: its name, the number of rows and the filter.
pub fn title(name: &str, shown: usize, all: usize, list: &crate::app::List) -> String {
    let mut text = format!("{name}  {shown} of {all}");
    if list.finding {
        let (before, after) = list.find.parts(24);
        text += &format!("  Find: {before}▏{after}");
    } else if !list.find.text().is_empty() {
        text += &format!("  Find: {}", cut(list.find.text(), 24));
    }
    text
}

pub fn draw(app: &App, theme: Theme, buf: &mut Buffer) {
    let area = buf.area;
    if !app.fits() {
        let lines = [
            "The terminal is too small.".to_string(),
            format!(
                "It has {} x {}, and {} x {} is necessary.",
                area.width, area.height, SMALLEST.0, SMALLEST.1
            ),
            "The connection continues. q quits.".to_string(),
        ];
        let lines = lines
            .iter()
            .flat_map(|l| crate::text::wrap(l, area.width.into()));
        for (row, line) in lines.take(area.height.into()).enumerate() {
            Pen::line(buf, area, row as u16).put(&line, theme.plain());
        }
        return;
    }
    let [status, tabs, body, message, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(other_lines(app) - 3),
    ])
    .areas(area);
    status_line(app, theme, buf, status);
    tab_line(app, theme, buf, tabs);
    match app.view {
        View::Connect => connect::draw(app, theme, buf, body),
        View::Commands => commands::draw(app, theme, buf, body),
        View::Log => log::draw(app, theme, buf, body),
        View::Plot => plot::draw(app, theme, buf, body),
        View::Dashboard => dashboard::draw(app, theme, buf, body),
        View::Stream => stream::draw(app, theme, buf, body),
        view => {
            if let Some(space) = view.space() {
                table::draw(app, space, theme, buf, body);
            }
        }
    }
    message_line(app, theme, buf, message);
    key_lines(app, theme, buf, keys);
    if let Some(dialog) = &app.dialog {
        dialogs::draw(app, dialog, theme, buf, body);
    }
    if app.ascii {
        for cell in &mut buf.content {
            if let Some(sign) = crate::text::plain(cell.symbol()) {
                cell.set_symbol(sign);
            }
        }
    }
}

fn status_line(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let s = &app.session;
    let (role, mark, state) = match &s.connection {
        Some(c) if c.connected && !c.reconnecting => (Role::Ok, "●", "Connected"),
        Some(c) if c.reconnecting => (Role::Warn, "↻", "Reconnecting"),
        _ if s.busy => (Role::Info, "↻", "Connecting"),
        Some(_) => (Role::Error, "✖", "Connection lost"),
        None => (Role::Idle, "○", "Not connected"),
    };
    let mut pen = Pen::line(buf, area, 0);
    pen.put(" DSHub ", theme.strong())
        .put(&format!("{mark} {state}"), theme.role(role));
    if let Some(c) = &s.connection {
        let kind = match c.interface_type {
            InterfaceType::Tcp => "TCP",
            InterfaceType::Udp => "UDP",
        };
        let address = format!("  {}:{} {kind}", clean(&c.ip), c.port);
        let owner = || {
            let name = dshub_core::session::control_interface_short(s.control_owner());
            format!("Control: {name}")
        };
        let (role, control) = if s.read_only && s.connected() {
            (Role::Idle, format!("  ◇ Read-only  {}", owner()))
        } else if s.read_only {
            (Role::Idle, "  ◇ Read-only".to_string())
        } else if s.controlled() && s.shares_control() {
            (Role::Accent, "  ◆ Control held (shared on UDP)".to_string())
        } else if s.controlled() {
            (Role::Accent, "  ◆ Control held".to_string())
        } else if !c.connected {
            (Role::Warn, "  ◇ No Control".to_string())
        } else {
            (Role::Idle, format!("  ◇ {}", owner()))
        };
        // The owner of Control is more important than the name of the device.
        let used = (width(&address) + width(&control)) as u16;
        let room = pen.end.saturating_sub(pen.x + used + 2).min(20);
        if let Some(name) = app.device_name().filter(|_| room >= 6) {
            pen.put(&format!("  {}", cut(&name, room as usize)), theme.strong());
        }
        pen.put(&address, theme.plain());
        pen.put(&control, theme.role(role));
    } else if s.read_only {
        pen.put("  ◇ Read-only", theme.weak());
    }
    if app.stream.active() && app.view != View::Stream {
        pen.put("  ● Stream", theme.role(Role::Info));
    }
    if s.recording.is_some() || app.stream.records() {
        pen.put("  ● Recording", theme.role(Role::Error));
    }
    let name = clean(&app.profile().name);
    let (text, style) = if app.wrong_board() {
        (format!("! {name}: other board"), theme.role(Role::Warn))
    } else {
        (name, theme.plain())
    };
    // The Profile is at the right side, if there is room.
    let room = pen.end.saturating_sub(pen.x + 3) as usize;
    let text = cut(&text, room);
    if room > 4 {
        pen.x = pen.end - width(&text) as u16 - 1;
        pen.put(&text, style);
    }
}

fn tab_line(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let mut pen = Pen::line(buf, area, 0);
    pen.put(" ", theme.plain());
    let mut tab = |key: char, name: &str, active: bool| {
        let style = if active {
            theme.selected()
        } else {
            theme.plain()
        };
        pen.put(&format!(" {key} {name} "), style);
    };
    for (key, view, long, short) in View::TABS {
        let name = if app.wide() { long } else { short };
        tab(key, name, view == app.view);
    }
    tab('D', "Connect", app.view == View::Connect);
}

fn message_line(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let mut pen = Pen::line(buf, area, 0);
    pen.put(" ", theme.plain());
    if let Some(lost) = app.lost {
        let seconds = ((now_ms() - lost) / 1000.).max(0.) as u64;
        let text = if app.session.client_limit {
            "! Not connected: the device closes each connection. Possibly another client has it. Writes are blocked."
                .to_string()
        } else {
            format!("! No reply from the device for {seconds} s. The values are old. Writes are blocked.")
        };
        pen.put(&text, theme.role(Role::Warn));
        return;
    }
    let toasts = &app.session.toasts;
    if let Some(t) = toasts.last() {
        let mut text = format!("{} {}", glyph(t.role), clean(&t.text));
        if t.count > 1 {
            text += &format!(" ({} times)", t.count);
        }
        // Longer text is in the Log.
        let more = match toasts.len() - 1 {
            0 => String::new(),
            n => format!("  +{n}"),
        };
        let room = (area.width as usize).saturating_sub(2 + more.len());
        pen.put(&cut(&text, room), theme.role(t.role));
        pen.put(&more, theme.weak());
    } else if let Some(r) = &app.session.recording {
        let name = r.path.file_name().unwrap_or_default().to_string_lossy();
        pen.put("● Recording", theme.role(Role::Error));
        let samples = dshub_core::model::grouped(&r.samples.to_string());
        pen.put(
            &clean(&format!("  {name}  {samples} samples")),
            theme.plain(),
        );
    }
}

/// The lines that are not the body: status, tabs, message and keys.
pub fn other_lines(app: &App) -> u16 {
    3 + legend(app).len() as u16
}
/// All keys of the present view, in as many lines as necessary. The keys with
/// a digit and `D` are in the line of the tabs.
fn legend(app: &App) -> Vec<Vec<(&'static str, &'static str)>> {
    let own: &[_] = match app.view {
        View::Connect => &[
            ("↑↓", "Select"),
            ("Enter", "Connect"),
            ("T", "TCP/UDP"),
            ("S", "Scan"),
            ("I", "Address"),
            ("O", "Ports"),
            ("X", "Disconnect"),
        ],
        View::Commands => &[("↑↓", "Select"), ("Enter", "Send"), ("/", "Find")],
        View::Log => &[("↑↓", "Move"), ("End", "Newest"), ("/", "Find")],
        View::Dashboard => &[
            ("↑↓←→", "Select"),
            ("Enter", "Use"),
            ("N", "Next dashboard"),
            ("PgUp/PgDn", "Scroll"),
        ],
        View::Stream => &[
            ("S", "Start/Stop"),
            ("Space", "Pause"),
            ("+-", "Zoom"),
            ("←→", "Move"),
            ("End", "Newest"),
            ("X", "Channels"),
            ("F", "Record stream"),
            ("↑↓", "Scroll"),
        ],
        View::Plot => &[
            ("Space", "Pause"),
            ("+-", "Zoom"),
            ("←→", "Move"),
            ("End", "Now"),
            ("M", "Cursors"),
            ("Y", "Range"),
            ("E", "Traces"),
            ("N", "Next"),
        ],
        _ => &[
            ("↑↓", "Select"),
            ("Enter", "Write"),
            ("Space", "Read"),
            ("G", "Plot"),
            ("/", "Find"),
            ("A", "Auto"),
            ("+-", "Time"),
            ("F", "Format"),
            ("I", "Inspect"),
        ],
    };
    let all_views = [
        ("C", "Control"),
        ("R", "Record"),
        ("P", "Profile"),
        ("Tab", "View"),
        ("Esc", "Clear"),
        ("F1", "Help"),
        ("Q", "Quit"),
    ];
    let room = (app.area.width as usize).saturating_sub(1);
    let (mut lines, mut used) = (vec![vec![]], 0);
    for item in own.iter().copied().chain(all_views) {
        // System registers are read-only.
        if app.view == View::System && item.0 == "Enter" {
            continue;
        }
        let columns = width(item.0) + 1 + width(item.1);
        if used + columns > room {
            lines.push(vec![]);
            used = 0;
        }
        used += columns + 2;
        if let Some(line) = lines.last_mut() {
            line.push(item);
        }
    }
    lines
}
fn key_lines(app: &App, theme: Theme, buf: &mut Buffer, area: Rect) {
    let finding = !app.view.no_filter() && {
        let list = match app.view {
            View::Commands => &app.commands,
            View::Log => &app.log,
            view => &app.tables[view.space().map_or(0, |s| s as usize)],
        };
        list.finding
    };
    let text = match &app.dialog {
        Some(dialog) => Some(dialogs::keys(dialog)),
        None if app.addressing() => {
            Some("Enter Connect  Tab ←→ Next field  Space TCP/UDP  ↓ Esc Devices  Ctrl+C Quit")
        }
        None if finding => {
            Some("Type a part of the name  Enter Keep the filter  Esc Remove the filter")
        }
        None => None,
    };
    if let Some(text) = text {
        Pen::line(buf, area, 0).put(&format!(" {text}"), theme.weak());
        return;
    }
    for (row, line) in legend(app).iter().enumerate() {
        let mut pen = Pen::line(buf, area, row as u16);
        for (i, (key, name)) in line.iter().enumerate() {
            pen.put(if i == 0 { " " } else { "  " }, theme.plain())
                .put(key, theme.strong())
                .put(&format!(" {name}"), theme.weak());
        }
    }
}
