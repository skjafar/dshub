//! Draws the mocks of the TUI spec into a memory terminal. The values are
//! examples. The names come from the CNC Profile and from the SCE-CC stream.
use ratatui::{
    backend::TestBackend, buffer::Buffer, layout::Flex, prelude::*, symbols::Marker, widgets::*,
};
use std::fmt::Write as _;

const ACCENT: Color = Color::Cyan;
const DIM: Color = Color::DarkGray;
const TABS: [&str; 8] = [
    "Registers", "Parameters", "System", "Commands", "Plot", "Dashboard", "Stream", "Log",
];

const SHORT: [&str; 8] = ["Reg", "Par", "Sys", "Cmd", "Plot", "Dash", "Strm", "Log"];

struct Shell<'a> {
    tab: usize,
    link: (&'a str, Color),
    control: (&'a str, Color),
    toast: (&'a str, Color),
    keys: &'a [(&'a str, &'a str)],
}
const TCP: (&str, Color) = ("● Connected", Color::Green);
const OURS: (&str, Color) = ("◆ Control: this session", Color::Green);
const WATCH: (&str, Color) = ("◇ Monitoring only", Color::Yellow);

/// Draws the status line, the tabs, the message line and the keys.
fn shell(f: &mut Frame, s: &Shell) -> Rect {
    let [top, tabs, body, toast, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(f.area());
    let narrow = f.area().width < 100;
    let mut status = vec![" DSHub ".bold().fg(ACCENT), s.link.0.fg(s.link.1)];
    let stream = s.tab == 6;
    status.push(match (s.link.0.starts_with('○'), narrow, stream) {
        (true, ..) => "  ",
        (_, true, _) => "  CNC-01 10.0.0.21 TCP  ",
        (_, _, true) => "  SCE-CC  10.0.0.34:2009 TCP  ",
        _ => "  CNC-01  10.0.0.21:2009 TCP  ",
    }.into());
    status.push(s.control.0.fg(s.control.1));
    if !narrow {
        status.push(if stream { "   SCE-CC" } else { "   CNC Motor Controller" }.fg(DIM));
    }
    f.render_widget(Line::from(status), top);
    let mut line = vec![" ".into()];
    for (i, t) in TABS.iter().enumerate() {
        let name = if narrow { SHORT[i] } else { t };
        let text = format!(" {} {name} ", i + 1);
        line.push(if i == s.tab { text.reversed().bold() } else { text.fg(DIM) });
    }
    f.render_widget(Line::from(line), tabs);
    f.render_widget(Line::from(format!(" {}", s.toast.0)).fg(s.toast.1), toast);
    let mut line = vec![" ".into()];
    for (key, text) in s.keys {
        line.push(Span::from(*key).fg(ACCENT).bold());
        line.push(format!(" {text}  ").into());
    }
    f.render_widget(Line::from(line), keys);
    body
}
fn block(title: &str, focus: bool) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(if focus { ACCENT } else { DIM })
        .title(format!(" {title} "))
}
fn popup(f: &mut Frame, w: u16, h: u16, title: &str, colour: Color, text: Vec<Line>) {
    let [area] = Layout::vertical([Constraint::Length(h)]).flex(Flex::Center).areas(f.area());
    let [area] = Layout::horizontal([Constraint::Length(w)]).flex(Flex::Center).areas(area);
    f.render_widget(Clear, area);
    let b = Block::bordered().border_type(BorderType::Double).border_style(colour);
    let b = b.title(format!(" {title} ")).padding(Padding::horizontal(1));
    f.render_widget(Paragraph::new(text).block(b), area);
}

const REGISTERS: [(&str, &str, &str, &str); 20] = [
    ("CONTROLLER_STATE", "2  READY", "", "R"), ("MOTOR_X_ENCODER", "12 480", "counts", "R"),
    ("MOTOR_Y_ENCODER", "-3 215", "counts", "R"), ("MOTOR_Z_ENCODER", "800", "counts", "R"),
    ("SPINDLE_RPM", "5 998", "RPM", "R"), ("SPINDLE_LOAD", "41", "%", "R"),
    ("MOTOR_X_ENABLED", "1", "", "R"), ("MOTOR_Y_ENABLED", "1", "", "R"),
    ("MOTOR_Z_ENABLED", "1", "", "R"), ("SPINDLE_ENABLED", "1", "", "R"),
    ("MOTOR_X_SETPOINT", "12 500", "counts", "RW"), ("MOTOR_Y_SETPOINT", "-3 200", "counts", "RW"),
    ("MOTOR_Z_SETPOINT", "800", "counts", "RW"), ("SPINDLE_SPEED_SETPOINT", "6 000", "RPM", "RW"),
    ("JOG_DISTANCE", "100", "counts", "RW"), ("—", "", "", ""), ("—", "", "", ""),
    ("—", "", "", ""), ("—", "", "", ""), ("—", "", "", ""),
];
fn registers(f: &mut Frame, area: Rect, row: usize, state: &[(usize, &str, Color)], focus: bool) {
    let wide = area.width > 58;
    let rows = REGISTERS.iter().take(15).enumerate().map(|(i, r)| {
        let status = state.iter().find(|s| s.0 == i);
        let mut cells = vec![
            Line::from(format!("{i}")).right_aligned().fg(DIM),
            Line::from(r.0),
            Line::from(r.1).right_aligned().bold(),
            Line::from(r.2).fg(DIM),
            Line::from(r.3).fg(DIM),
        ];
        if wide {
            cells.push(status.map_or(Line::from(""), |s| Line::from(s.1).fg(s.2)));
        }
        let style = if i == row { Style::new().bg(Color::Indexed(24)) } else { Style::new() };
        Row::new(cells).style(style)
    });
    let mut widths = vec![
        Constraint::Length(4), Constraint::Min(22), Constraint::Length(12),
        Constraint::Length(6), Constraint::Length(2),
    ];
    let mut head = vec!["Addr", "Name", "       Value", "Unit", ""];
    if wide {
        widths.push(Constraint::Length(13));
        head.push("Last write");
    }
    let t = Table::new(rows, widths)
        .header(Row::new(head).fg(ACCENT))
        .block(block("Registers  15 of 15  ⟳ 500 ms", focus));
    f.render_widget(t, area);
}
fn inspector(f: &mut Frame, area: Rect) {
    let kv = |k: &'static str, v: &'static str| Line::from(vec![Span::from(format!("{k:<9}")).fg(DIM), v.into()]);
    let mut text = vec![
        Line::from("SPINDLE_SPEED_SETPOINT").bold(),
        kv("Address", "13"), kv("Type", "uint32_t"), kv("Raw", "0x00001770"),
        kv("Limits", "0 … 24 000 RPM"), kv("Read", "0.3 s ago"), Line::default(),
        Line::from("Spindle speed setpoint.").fg(DIM), Line::default(),
        Line::from("Last 60 s").fg(DIM),
    ];
    text.push(Line::from("▁▁▁▁▁▁▁▂▃▅▇██████████████").fg(ACCENT));
    text.push(Line::from("min 0       max 6 000").fg(DIM));
    f.render_widget(Paragraph::new(text).block(block("Inspector", false)).wrap(Wrap { trim: false }), area);
}

fn m1(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 0, link: TCP, control: OURS,
        toast: ("✔ SPINDLE_SPEED_SETPOINT = 6 000 RPM: the device confirmed the write", Color::Green),
        keys: &[("↑↓", "Select"), ("Enter", "Write"), ("/", "Find"), ("r", "Read"), ("a", "Auto-read"), ("p", "Plot"), ("f", "Format"), ("F1", "Help"), ("q", "Quit")],
    });
    let [l, r] = Layout::horizontal([Constraint::Min(40), Constraint::Length(29)]).areas(b);
    registers(f, l, 13, &[(13, "✔ Confirmed", Color::Green), (10, "✖ Refused", Color::Red), (12, "? Unknown", Color::Yellow), (14, "… Sending", Color::Gray)], true);
    inspector(f, r);
}
fn m2(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 0, link: TCP, control: OURS, toast: ("", DIM),
        keys: &[("Enter", "Send"), ("Esc", "Cancel"), ("Tab", "Next field")],
    });
    let [l, r] = Layout::horizontal([Constraint::Min(40), Constraint::Length(29)]).areas(b);
    registers(f, l, 13, &[], false);
    inspector(f, r);
    popup(f, 60, 10, "Write SPINDLE_SPEED_SETPOINT", ACCENT, vec![
        Line::from(vec!["Device value  ".fg(DIM), "6 000 RPM   (read 0.2 s ago)".into()]),
        Line::from(vec!["Limits        ".fg(DIM), "0 … 24 000 RPM".into()]),
        Line::default(),
        Line::from(vec!["New value     ".fg(DIM), " 7500▏        ".bg(Color::Indexed(24)).bold(), " RPM".into()]),
        Line::from(vec!["Raw           ".fg(DIM), "0x00001D4C".fg(DIM)]),
        Line::default(),
        Line::from("Enter sends the value to CNC-01. Esc cancels.").fg(DIM),
        Line::default(),
    ]);
}
fn m3(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 4, link: TCP, control: WATCH, toast: ("● Recording  recording-20261226-191500.csv  1 204 samples", Color::Red),
        keys: &[("Space", "Pause"), ("+-", "Zoom time"), ("←→", "Move"), ("c", "Cursors"), ("y", "Y range"), ("e", "Edit traces"), ("R", "Record"), ("F1", "Help")],
    });
    let [plot, legend] = Layout::vertical([Constraint::Min(8), Constraint::Length(6)]).areas(b);
    let step = |t: f64| if t < 18. { 0. } else { 6000. * (1. - (-(t - 18.) / 4.).exp()) };
    let a: Vec<_> = (0..600).map(|i| i as f64 / 10.).map(|t| (t, step(t) + (t * 7.).sin() * 45.)).collect();
    let s: Vec<_> = (0..600).map(|i| i as f64 / 10.).map(|t| (t, if t < 18. { 0. } else { 6000. })).collect();
    let l1: Vec<_> = (0..380).map(|i| i as f64 / 10.).map(|t| (t, 1200. + step(t) * 0.35 + (t * 2.1).sin() * 260.)).collect();
    let l2: Vec<_> = (430..600).map(|i| i as f64 / 10.).map(|t| (t, 1200. + step(t) * 0.35 + (t * 2.1).sin() * 260.)).collect();
    let d = |c: Color, p| Dataset::default().marker(Marker::Braille).graph_type(GraphType::Line).fg(c).data(p);
    let chart = Chart::new(vec![d(Color::Yellow, &s), d(Color::Cyan, &a), d(Color::Magenta, &l1), d(Color::Magenta, &l2)])
        .block(block("Plot 1  60 s  live  Y auto", true))
        .x_axis(Axis::default().bounds([0., 60.]).labels(["-60 s", "-45 s", "-30 s", "-15 s", "now"]).fg(DIM))
        .y_axis(Axis::default().bounds([-500., 6500.]).labels(["-500", "1 250", "3 000", "4 750", "6 500"]).fg(DIM));
    f.render_widget(chart, plot);
    let row = |c: Color, v: [&'static str; 6]| Row::new([Span::from("━━").fg(c), v[0].into(), v[1].bold(), v[2].into(), v[3].into(), v[4].into(), v[5].fg(DIM)]);
    let t = Table::new(
        [row(Color::Cyan, ["SPINDLE_RPM", "5 998", "0", "6 043", "3 912.4", "RPM"]),
         row(Color::Yellow, ["SPINDLE_SPEED_SETPOINT", "6 000", "0", "6 000", "4 200.0", "RPM"]),
         row(Color::Magenta, ["SPINDLE_LOAD ×100", "41", "9", "44", "27.8", "%  gap 5.0 s"])],
        [Constraint::Length(3), Constraint::Length(24), Constraint::Length(10), Constraint::Length(10), Constraint::Length(10), Constraint::Length(10), Constraint::Min(8)],
    ).header(Row::new(["", "Trace", "Now", "Min", "Max", "Mean", "Unit"]).fg(ACCENT)).block(block("Traces", false));
    f.render_widget(t, legend);
}
fn m4(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 0, link: ("○ Not connected", Color::Gray), control: ("", DIM), toast: ("Scan complete: 2 devices", DIM),
        keys: &[("↑↓", "Select"), ("Enter", "Connect"), ("t", "TCP/UDP"), ("s", "Scan again"), ("i", "Type an address"), ("P", "Profile"), ("q", "Quit")],
    });
    let [l, r] = Layout::vertical([Constraint::Length(9), Constraint::Min(4)]).areas(b);
    let row = |a: [&'static str; 6]| Row::new(a.map(Line::from));
    let w = [Constraint::Length(2), Constraint::Length(18), Constraint::Length(17), Constraint::Length(14), Constraint::Length(12), Constraint::Min(10)];
    let t = Table::new([
        row(["▸", "CNC-01", "10.0.0.21", "CNC", "2.0", "TCP 2009  UDP 2011"]).bg(Color::Indexed(24)),
        row(["", "SCE-CC", "10.0.0.34", "Custom 2", "4.1", "TCP 2009  UDP 2011"]),
    ], w).header(Row::new(["", "Name", "Address", "Board", "Firmware", "Ports"]).fg(ACCENT)).block(block("Devices on the network", true));
    f.render_widget(t, l);
    let t = Table::new([
        row(["", "CNC-01", "10.0.0.21", "TCP", "today 14:02", "CNC Motor Controller"]),
        row(["", "bench board", "192.168.1.50", "UDP", "22 Dec", "Default"]),
    ], w).header(Row::new(["", "Name", "Address", "Transport", "Last used", "Profile"]).fg(ACCENT)).block(block("Recent", false));
    f.render_widget(t, r);
}
fn m5(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 3, link: TCP, control: OURS, toast: ("", DIM), keys: &[("Enter", "Send"), ("Esc", "Cancel")],
    });
    let c = [("0", "ENABLE_ALL_MOTORS", "Enable all motor axes", ""), ("1", "DISABLE_ALL_MOTORS", "Disable all motor axes", ""),
        ("8", "ENABLE_SPINDLE", "Enable spindle motor", "✔ Confirmed"), ("9", "DISABLE_SPINDLE", "Disable spindle motor", ""),
        ("10", "HOME_ALL", "Home all axes", "✔ Confirmed"), ("14", "E_STOP", "Emergency stop", ""), ("15", "RESET_E_STOP", "Reset emergency stop", ""),
        ("16", "CLEAR_ERRORS", "Clear error state", ""), ("20", "JOG_X_POSITIVE", "Jog X-axis positive", ""),
        ("65000", "READ_FLASH", "Load the parameters from flash", ""), ("65001", "WRITE_FLASH", "Save the parameters to flash", ""),
        ("65002", "RESET_FIRMWARE", "Restart the device", "")];
    let rows = c.iter().map(|c| {
        let r = Row::new([Line::from(c.0).right_aligned().fg(DIM), c.1.into(), Line::from(c.2).fg(DIM), Line::from(c.3).fg(Color::Green)]);
        if c.0 == "65002" { r.bg(Color::Indexed(24)) } else { r }
    });
    let t = Table::new(rows, [Constraint::Length(6), Constraint::Length(26), Constraint::Min(30), Constraint::Length(14)])
        .header(Row::new(["  Code", "Command", "Description", "Last result"]).fg(ACCENT)).block(block("Commands  12 of 34  Find: ", false));
    f.render_widget(t, b);
    popup(f, 62, 9, "Critical command", Color::Red, vec![
        Line::from("Send RESET_FIRMWARE (65002) to CNC-01?").bold(),
        Line::from("The device restarts, and this connection ends."),
        Line::default(),
        Line::from(vec!["Type the name of the device: ".into(), " CNC▏     ".bg(Color::Indexed(24)).bold()]),
        Line::default(),
        Line::from("Enter works only when the name is correct.").fg(DIM),
        Line::default(),
    ]);
}
fn m6(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 5, link: TCP, control: OURS, toast: ("The layout of the canvas is not used here. Edit dashboards in the DSHub desktop application.", DIM),
        keys: &[("Tab", "Next control"), ("Enter", "Use"), ("[ ]", "Dashboard"), ("F1", "Help")],
    });
    let [l, r] = Layout::horizontal([Constraint::Percentage(50); 2]).areas(b);
    let [axes, plot] = Layout::vertical([Constraint::Length(12), Constraint::Min(5)]).areas(l);
    let [spindle, act, alarm] = Layout::vertical([Constraint::Length(8), Constraint::Length(9), Constraint::Min(5)]).areas(r);
    let ax = |n: &'static str, v: &'static str, s: &'static str| vec![
        Line::from(vec![format!(" {n}  ").bold(), Span::from(format!("{v:>10}")).bold().fg(ACCENT), " counts   ".fg(DIM), "● Enabled".fg(Color::Green)]),
        Line::from(vec!["    target ".fg(DIM), format!("{s:>9}").into()]), Line::default()];
    let t: Vec<Line> = [ax("X", "12 480", "12 500"), ax("Y", "-3 215", "-3 200"), ax("Z", "800", "800")].concat();
    f.render_widget(Paragraph::new(t).block(block("Axes   CNC Control 1/3", true)), axes);
    let p: Vec<_> = (0..200).map(|i| i as f64 / 10.).map(|t| (t, 6000. * (1. - (-t / 4.).exp()))).collect();
    f.render_widget(Chart::new(vec![Dataset::default().marker(Marker::Braille).graph_type(GraphType::Line).fg(ACCENT).data(&p)])
        .block(block("Spindle speed  20 s", false)).x_axis(Axis::default().bounds([0., 20.])).y_axis(Axis::default().bounds([0., 6500.]).labels(["0", "6 500"]).fg(DIM)), plot);
    f.render_widget(block("Spindle", false), spindle);
    let i = spindle.inner(Margin::new(2, 1));
    let [a, g1, bb, g2, _] = Layout::vertical([Constraint::Length(1); 5]).areas(i);
    f.render_widget(Line::from("Speed        5 998 / 24 000 RPM"), a);
    f.render_widget(LineGauge::default().ratio(0.25).filled_style(ACCENT).unfilled_style(DIM).filled_symbol("█").unfilled_symbol("░"), g1);
    f.render_widget(Line::from("Load            41 %   ● Normal"), bb);
    f.render_widget(LineGauge::default().ratio(0.41).filled_style(Color::Green).unfilled_style(DIM).filled_symbol("█").unfilled_symbol("░"), g2);
    let btn = |t: &'static str, on: bool| if on { Span::from(format!("[ {t} ]")).reversed() } else { Span::from(format!("[ {t} ]")) };
    f.render_widget(Paragraph::new(vec![
        Line::from(vec![btn("Enable all", false), " ".into(), btn("Disable all", false), " ".into(), btn("Home all", true)]), Line::default(),
        Line::from(vec!["Jog  ".fg(DIM), btn("X-", false), btn("X+", false), "  ".into(), btn("Y-", false), btn("Y+", false), "  ".into(), btn("Z-", false), btn("Z+", false)]),
        Line::from(vec!["Step ".fg(DIM), "‹ 100 counts ›".into()]), Line::default(),
        Line::from(btn("E-STOP", false).fg(Color::Red).bold()),
    ]).block(block("Actions", false).padding(Padding::horizontal(1))), act);
    f.render_widget(Paragraph::new(vec![Line::from("● No active alarms").fg(Color::Green)]).block(block("Alarms", false).padding(Padding::horizontal(1))), alarm);
}
fn m7(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 6, link: TCP, control: WATCH, toast: ("● Recording  stream-20261226-191500.dsraw  1.9 GB  free 44 GB  lost 0 packets", Color::Red),
        keys: &[("s", "Start/Stop"), ("d", "Describe"), ("Space", "Pause"), ("+-", "Time"), ("x", "Channels"), ("R", "Record raw"), ("F1", "Help")],
    });
    let [st, a, v, d, fl] = Layout::vertical([Constraint::Length(1), Constraint::Min(6), Constraint::Min(6), Constraint::Min(4), Constraint::Length(5)]).areas(b);
    f.render_widget(Line::from(vec![" ● Streaming".fg(Color::Green), "  ADC 16 ch 48 kHz  lease 2.0 s  2 182 pkt/s  lost 0  skipped ".into(), "120".fg(Color::Yellow), "  window 100 ms".into()]), st);
    let x = || Axis::default().bounds([0., 100.]);
    let wave = |amp: f64, off: f64, w: f64, noise: f64| -> Vec<(f64, f64)> { (0..2000).map(|i| i as f64 / 20.).filter(|t| !(61.0..63.0).contains(t)).map(|t| (t, off + amp * (t * w).sin() + noise * (t * 37.).sin())).collect() };
    let part = |c: Color, p: &[(f64, f64)]| -> Vec<(Color, Vec<(f64, f64)>)> { let (l, r): (Vec<_>, Vec<_>) = p.iter().partition(|p| p.0 < 62.); vec![(c, l), (c, r)] };
    let mut draw = |title: &str, sets: Vec<(Color, Vec<(f64, f64)>)>, y: [f64; 2], lab: [&'static str; 2], area: Rect| {
        let ds = sets.iter().map(|(c, p)| Dataset::default().marker(Marker::Braille).graph_type(GraphType::Line).fg(*c).data(p)).collect();
        f.render_widget(Chart::new(ds).block(block(title, false)).x_axis(x()).y_axis(Axis::default().bounds(y).labels(lab).fg(DIM)), area);
    };
    draw("I32 · V   ADC0 ADC1 … ADC7   ╎ 62 ms: the device skipped 120 frames", [part(Color::Cyan, &wave(4., 0., 0.31, 0.5)), part(Color::Yellow, &wave(2.5, 2., 0.31, 0.2))].concat(), [-6., 6.], ["-6 V", " 6 V"], a);
    draw("F32 · V   VIN VOUT VOUT_REF", [part(Color::Green, &wave(0.6, 24., 0.63, 0.2)), part(Color::Magenta, &wave(0.2, 12., 0.2, 0.05))].concat(), [8., 28.], [" 8 V", "28 V"], v);
    draw("F32   P I FF DUTY", [part(Color::Blue, &wave(0.05, 0.5, 0.2, 0.02))].concat(), [0.3, 0.7], ["0.30", "0.70"], d);
    let lane = |n: &'static str, f: &dyn Fn(usize) -> bool| Line::from(vec![Span::from(format!(" {n:<15}")).fg(DIM), Span::from((0..80).map(|i| if i == 50 { '╎' } else if f(i) { '▀' } else { '▁' }).collect::<String>()).fg(Color::Green)]);
    f.render_widget(Paragraph::new(vec![lane("Regulation", &|i| i % 4 < 2), lane("Loop on", &|_| true), lane("Duty at max", &|i| (30..34).contains(&i))]).block(block("Flags", false)), fl);
}
fn m8(f: &mut Frame) {
    let b = shell(f, &Shell {
        tab: 0, link: ("↻ Reconnecting", Color::Yellow), control: ("◇ Control lost", Color::Yellow),
        toast: ("! No reply from the device for 6 s. The values are old. Writes are blocked.", Color::Yellow),
        keys: &[("↑↓", "Select"), ("Enter", "Write"), ("i", "Inspector"), ("/", "Find"), ("F1", "Help"), ("q", "Quit")],
    });
    registers(f, b, 10, &[(10, "? Unknown", Color::Yellow)], true);
}

fn text(b: &Buffer) -> String {
    let w = b.area.width as usize;
    b.content.chunks(w).map(|r| r.iter().map(|c| c.symbol()).collect::<String>().trim_end().to_string() + "\n").collect()
}
fn colour(c: Color, bg: bool) -> &'static str {
    match c {
        Color::Cyan => "#4fd1e0", Color::Green => "#6bd08a", Color::Yellow => "#e8c35a", Color::Red => "#f0706a",
        Color::Magenta => "#d58ce0", Color::Blue => "#74a7f7", Color::DarkGray => "#8793a0", Color::Gray => "#b5bdc6",
        Color::Indexed(24) => "#17445c", _ => if bg { "#10151b" } else { "#dde3ea" },
    }
}
/// One SVG. Each character has a fixed place, and braille dots are drawn, so
/// the picture does not depend on the fonts of the browser.
fn html(b: &Buffer) -> String {
    const W: f64 = 8.4;
    const H: f64 = 18.;
    let columns = b.area.width as usize;
    let size = (columns as f64 * W, b.area.height as f64 * H);
    let mut out = format!("<svg viewBox=\"0 0 {} {}\" width=\"{}\">", size.0, size.1, size.0);
    let mut text = String::new();
    for (i, c) in b.content.iter().enumerate() {
        let (x, y) = ((i % columns) as f64 * W, (i / columns) as f64 * H);
        let (mut fg, mut bg) = (colour(c.fg, false), colour(c.bg, true));
        if c.modifier.contains(Modifier::REVERSED) { std::mem::swap(&mut fg, &mut bg); }
        if bg != "#10151b" {
            let _ = write!(out, "<rect x=\"{x:.1}\" y=\"{y}\" width=\"{:.1}\" height=\"{H}\" fill=\"{bg}\"/>", W + 0.3);
        }
        let symbol = c.symbol().chars().next().unwrap_or(' ');
        if let Some(dots) = (symbol as u32).checked_sub(0x2800).filter(|d| *d < 256) {
            let mut path = String::new();
            for (bit, (col, row)) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].iter().enumerate() {
                if dots & 1 << bit != 0 {
                    let _ = write!(path, "M{:.1} {:.1}h2v2h-2z", x + 1.1 + *col as f64 * 4.2, y + 1.2 + *row as f64 * 4.5);
                }
            }
            let _ = write!(text, "<path d=\"{path}\" fill=\"{fg}\"/>");
        } else if symbol != ' ' {
            let bold = if c.modifier.contains(Modifier::BOLD) { " font-weight=\"700\"" } else { "" };
            let symbol = match symbol { '&' => "&amp;".into(), '<' => "&lt;".into(), s => s.to_string() };
            let _ = write!(text, "<text x=\"{x:.1}\" y=\"{}\" fill=\"{fg}\"{bold}>{symbol}</text>", y + 13.5);
        }
    }
    out + &text + "</svg>"
}
type Draw = fn(&mut Frame);
fn main() {
    let mocks: [(&str, u16, u16, Draw); 8] = [
        ("M1 Registers, Inspector and the results of writes", 100, 24, m1), ("M2 Write a value", 100, 24, m2),
        ("M3 Plot with a recording", 100, 28, m3), ("M4 Connect", 100, 18, m4), ("M5 Critical command", 100, 20, m5),
        ("M6 Dashboard", 100, 27, m6), ("M7 Stream", 100, 34, m7), ("M8 Smallest terminal (80 x 24), connection lost", 80, 24, m8),
    ];
    let (mut t, mut h) = (String::new(), String::from("<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>DSHub TUI mocks</title><style>body{background:#0a0d11;color:#dde3ea;font:15px/1.5 system-ui,sans-serif;margin:32px}svg{display:block;max-width:100%;height:auto;background:#10151b;border:8px solid #10151b;outline:1px solid #2a333d;font:14px \"JetBrains Mono\",\"DejaVu Sans Mono\",monospace;box-sizing:border-box}h2{font-size:16px;margin:28px 0 8px}</style><h1>DSHub TUI mocks</h1><p>Ratatui drew these screens. All values are examples.</p>"));
    for (name, w, height, draw) in mocks {
        let mut term = Terminal::new(TestBackend::new(w, height)).unwrap();
        term.draw(draw).unwrap();
        let b = term.backend().buffer();
        let _ = write!(t, "### {name}\n\n```text\n{}```\n\n", text(b));
        let _ = write!(h, "<h2>{name}</h2>{}", html(b));
    }
    std::fs::write("mocks.txt", t).unwrap();
    std::fs::write("mocks.html", h).unwrap();
}
