//! The dialogs, in the centre of the view.
use super::{glyph, Pen, Theme};
use crate::{
    app::{value_name, value_text, App},
    dialog::{Dialog, Focus},
    stream::{Row, Start},
    text::{clean, cut, left, time_of_day, wrap, Field},
};
use dshub_core::{model::*, stream_view};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    symbols::border,
    widgets::{Block, Clear, Widget},
};

/// The part of a dialog line.
enum Part<'a> {
    Text(String, Style),
    Field(&'a Field, usize, bool),
}
use Part::Text;

const HELP: &str = "\
1 to 8         Registers, Parameters, System, Commands, Plot, Dashboard,
               Stream, Log
Tab            The next view
D              Devices and connections
P              Select a Profile
C              Take or release Control (it asks first)
Esc            Clear: remove the filter, or remove a message
R              Start or stop a recording
Q, Ctrl+C      Quit

The letter of a key can be small or capital.

Arrows, PgUp, PgDn, Home, End   Select a row
/              Find a name or an address
Enter          Write, send or connect (a dialog opens first)
Esc            Cancel in a dialog

Registers, Parameters and System:
Space          Read the selected value one time
A              Automatic read on or off
+ -            A longer or shorter time between the reads
F              Format: default, decimal, hexadecimal, binary
I              Inspector on or off
G              Add the value to the plot, or remove it

Plot:
Space          Pause, or continue
+ -            Zoom: a shorter or longer time
Left, Right    Move in time, or move the cursor. End: the present time
M              Cursor A, cursor B, no cursors
Y              Range of the Y axis
E              Traces: hide, scale, remove, time between samples
N              Next plot

Dashboard:
Arrows         Select a control
Enter          Use the control. Some buttons send at once, as in DSHub
N              Next dashboard
PgUp, PgDn     Scroll

Stream:
S              Start (a dialog opens first), or stop. It needs no Control
Space          Pause the picture, or continue. The stream does not stop
+ -            Zoom: a shorter or longer time
Left, Right    Move in time. End: the newest data
X              Channels: hide or show
F              Record the stream to a file, or stop
Up, Down       Scroll the plots
Losses         lost: on the network. skipped: in the device

Connect:
S              Scan the network
A              If no device replied: query all addresses of a network
I              Go to the address box. Up in the first line also does this
Tab            In the box: the next field. Enter connects
Down, Esc      In the box: go back to the devices
O              The default ports, for devices with other ports
T              TCP or UDP
X              Disconnect

Marks: ✔ good   ! warning or old value   ✖ refused   ? not known   … sending

CAUTION: E_STOP in this program is not a safety device. A connection can be
late or can stop.";

pub fn keys(dialog: &Dialog) -> &'static str {
    match dialog {
        Dialog::Help { .. } => "↑↓ Move  Esc Close",
        Dialog::Quit => "Enter Quit  Esc Cancel",
        Dialog::Control { own: true, .. } => "Enter Release Control  Esc Cancel",
        Dialog::Control { owner: 0, .. } => "Enter Take Control  Esc Cancel",
        Dialog::Control { .. } => "↑↓ Select  Enter Use  Esc Cancel",
        Dialog::Ports { .. } => "↑↓ Next field  Enter Use  Esc Cancel",
        Dialog::Scan { .. } => "↑↓ Select  Enter Query  Esc Cancel",
        Dialog::Profiles { .. } => "↑↓ Select  Enter Use  Esc Cancel",
        Dialog::Range { .. } => "Tab Next field  Enter Use  Esc Cancel",
        Dialog::Traces { .. } => "↑↓ Select  Space Hide  ←→ Scale  X Remove  +- Time  Enter Close",
        Dialog::Stream(_) => {
            "↑↓ Line  ←→ Change  Space On/Off  A All channels  Enter Start  Esc Cancel"
        }
        Dialog::Channels { .. } => "↑↓ Select  Space Hide/Show  A All  Enter Close",
        Dialog::RecordStream { .. } => "↑↓ Select  Enter Record  Esc Cancel",
        Dialog::Write { .. } => "Enter Send  Esc Cancel",
        Dialog::Set { .. } => "Tab, ←→ Select  Enter Use  Esc Cancel",
        Dialog::Options { .. } => "↑↓ Select  Enter Send  Esc Cancel",
        Dialog::Command { command, .. } if command.critical => {
            "Enter Send, if the name is correct  Tab Next field  Esc Cancel"
        }
        Dialog::Command { .. } => "Tab, ←→ Select  Enter Use  Esc Cancel",
    }
}

pub fn draw(app: &App, dialog: &Dialog, theme: Theme, buf: &mut Buffer, area: Rect) {
    let most = 64.min(area.width - 4) as usize;
    let inner = most - 4;
    let plain = |text: String| vec![Text(text, theme.plain())];
    let mut lines: Vec<Vec<Part>> = vec![];
    let long = |lines: &mut Vec<Vec<Part>>, text: &str, style: Style| {
        for line in wrap(text, inner) {
            lines.push(vec![Text(line, style)]);
        }
    };
    let device = app.device_name().unwrap_or_else(|| app.typed_name());
    let mut warn = false;
    let title = match dialog {
        Dialog::Help { top } => return help(*top, theme, buf, area),
        Dialog::Quit => {
            long(
                &mut lines,
                "A recording is in progress. Quit completes the file and disconnects.",
                theme.plain(),
            );
            "Quit?".to_string()
        }
        Dialog::Control { own: true, .. } => {
            long(
                &mut lines,
                &format!("Release Control of {device}?"),
                theme.strong(),
            );
            lines.push(plain(String::new()));
            let text = if app.session.shares_control() {
                "All UDP clients of the device share Control, so they all lose it."
            } else {
                "This session then cannot write values or send commands until it takes \
                 Control again."
            };
            long(&mut lines, text, theme.plain());
            "Control".into()
        }
        Dialog::Control { owner, release, .. } => {
            let own = if app.session.shares_control() {
                "With Control, this session can write values and send commands. The device \
                 gives Control to all its UDP clients together."
            } else {
                "With Control, this session can write values and send commands."
            };
            let text = if *owner == 0 {
                long(
                    &mut lines,
                    &format!("Take Control of {device}?"),
                    theme.strong(),
                );
                own.to_string()
            } else {
                warn = true;
                let name = dshub_core::session::control_interface_name(*owner);
                long(
                    &mut lines,
                    &format!("Now {name} has Control and will lose it."),
                    theme.role(Role::Warn),
                );
                lines.push(plain(String::new()));
                for (choice, text) in [
                    (false, format!("Take Control of {device}")),
                    (true, "Release Control: nobody has it then".into()),
                ] {
                    let selected = choice == *release;
                    let mark = if selected { "▸" } else { " " };
                    let style = if selected {
                        theme.selected()
                    } else {
                        theme.plain()
                    };
                    lines.push(vec![Text(format!("{mark} {text}"), style)]);
                }
                if *release {
                    format!(
                        "Then {name} cannot write or send commands until it takes Control again."
                    )
                } else {
                    own.to_string()
                }
            };
            lines.push(plain(String::new()));
            long(&mut lines, &text, theme.plain());
            "Control".into()
        }
        Dialog::Scan { networks, selected } => {
            warn = true;
            let count = networks[*selected].hosts().len();
            long(
                &mut lines,
                &format!("Query all {count} addresses of a network?"),
                theme.strong(),
            );
            lines.push(plain(String::new()));
            for (i, network) in networks.iter().enumerate() {
                let (mark, style) = if i == *selected {
                    ("▸", theme.selected())
                } else {
                    (" ", theme.plain())
                };
                let text = format!("{mark} {}", clean(&network.to_string()));
                lines.push(vec![Text(text, style)]);
            }
            lines.push(plain(String::new()));
            let risk = dshub_core::session::SCAN_RISK;
            long(&mut lines, risk, theme.role(Role::Warn));
            "Query all addresses".into()
        }
        Dialog::Ports {
            fields,
            selected,
            error,
        } => {
            for (i, (name, note)) in [
                ("TCP", " data"),
                ("UDP", " data and scan"),
                ("Stream", " samples, over UDP"),
            ]
            .into_iter()
            .enumerate()
            {
                lines.push(vec![
                    Text(left(name, 8), theme.plain()),
                    Part::Field(&fields[i], 7, i == *selected),
                    Text(note.into(), theme.weak()),
                ]);
            }
            lines.push(plain(String::new()));
            match error {
                Some(e) => long(
                    &mut lines,
                    &format!("{} {}", glyph(Role::Error), clean(e)),
                    theme.role(Role::Error),
                ),
                None => long(
                    &mut lines,
                    "For the scan and for an address with no port. An empty field gives the \
                     default port.",
                    theme.weak(),
                ),
            }
            "Default ports".into()
        }
        Dialog::Profiles { selected } => {
            let page = area.height.saturating_sub(6).max(1) as usize;
            let first = (selected + 1).saturating_sub(page);
            for (i, p) in app.profiles.iter().enumerate().skip(first).take(page) {
                let style = if i == *selected {
                    theme.selected()
                } else {
                    theme.plain()
                };
                let mark = if i == app.profile { "●" } else { " " };
                lines.push(vec![Text(
                    left(&format!("{mark} {}", clean(&p.name)), inner),
                    style,
                )]);
            }
            "Profile".into()
        }
        Dialog::Range {
            low,
            high,
            second,
            error,
        } => {
            for (name, field, active) in [("Lowest   ", low, !second), ("Highest  ", high, *second)]
            {
                lines.push(vec![
                    Text(name.into(), theme.plain()),
                    Part::Field(field, 24, active),
                ]);
            }
            lines.push(plain(String::new()));
            match error {
                Some(e) => long(
                    &mut lines,
                    &format!("{} {}", glyph(Role::Error), clean(e)),
                    theme.role(Role::Error),
                ),
                None => long(
                    &mut lines,
                    "Two empty fields give the automatic range.",
                    theme.weak(),
                ),
            }
            "Range of the Y axis".into()
        }
        Dialog::Traces { selected } => {
            let shown = app.plot();
            for (i, t) in shown.traces.iter().enumerate() {
                let style = if i == *selected {
                    theme.selected()
                } else {
                    theme.plain()
                };
                let scale = super::plot::scale_text(t.scale);
                let state = if t.hidden { "hidden" } else { "" };
                let name = left(&clean(&t.binding.name), inner - 20);
                lines.push(vec![Text(
                    format!("{} {name} {} {}", i + 1, left(&scale, 10), left(state, 6)),
                    style,
                )]);
            }
            if shown.traces.is_empty() {
                lines.push(plain("This plot has no traces.".into()));
            }
            lines.push(plain(String::new()));
            lines.push(plain(format!(
                "Time between the samples of all plots: {} ms",
                app.settings.plot_ms
            )));
            format!("Traces of Plot {}", app.plotting.plot + 1)
        }
        Dialog::Stream(start) => {
            start_lines(app, start, theme, inner, area.height, &mut lines);
            "Start a stream".into()
        }
        Dialog::Channels { selected } => {
            let channels = app.stream.channels();
            let page = (area.height as usize).saturating_sub(2).max(1);
            let top = (*selected + 1).saturating_sub(page);
            for (i, name) in channels.iter().enumerate().skip(top).take(page) {
                let mark = if app.settings.stream.hidden.contains(name) {
                    "[ ]"
                } else {
                    "[x]"
                };
                let text = left(&format!("{mark} {}", clean(name)), inner);
                lines.push(vec![Text(text, choice(theme, i == *selected))]);
            }
            "Channels of the stream".into()
        }
        Dialog::RecordStream { csv } => {
            let choices = [
                "Raw    All packets. Small: 190 MB each minute for an SCE-CC",
                "CSV    A table for other programs. Its files are larger",
            ];
            for (i, text) in choices.into_iter().enumerate() {
                let style = choice(theme, (i == 1) == *csv);
                lines.push(vec![Text(left(text, inner), style)]);
            }
            lines.push(plain(String::new()));
            let folder = app.stream.folder.as_ref();
            let folder = folder.map_or("–".into(), |f| clean(&f.to_string_lossy()));
            long(&mut lines, &format!("Folder: {folder}"), theme.weak());
            "Record the stream".into()
        }
        Dialog::Write {
            binding,
            field,
            format,
            error,
        } => {
            write(
                app,
                binding,
                field,
                *format,
                error.as_deref(),
                theme,
                inner,
                &mut lines,
            );
            format!("Write {}", clean(&binding.name))
        }
        Dialog::Set {
            binding,
            text,
            format,
            send,
            error,
        } => {
            let (now, unit) = now(app, binding, *format);
            long(&mut lines, &format!("Device value  {now}"), theme.plain());
            lines.push(vec![Text(
                format!("New value     {} {unit}", clean(text.trim())),
                theme.strong(),
            )]);
            if let Err(e) = app.encode(binding, text, *format) {
                let e = format!("{} {}", glyph(Role::Error), clean(&e));
                long(&mut lines, &e, theme.role(Role::Error));
            }
            lines.push(plain(String::new()));
            let style = |on: bool| if on { theme.selected() } else { theme.plain() };
            lines.push(vec![
                Text("[ Cancel ]".into(), style(!send)),
                Text("  ".into(), theme.plain()),
                Text("[ Send ]".into(), style(*send)),
            ]);
            if let Some(e) = error {
                let e = format!("{} {}", glyph(Role::Error), clean(e));
                long(&mut lines, &e, theme.role(Role::Error));
            }
            format!("Write {}", clean(&binding.name))
        }
        Dialog::Options {
            widget,
            binding,
            selected,
            error,
        } => {
            let meta = app.profile().metadata(binding.space, &binding.name);
            let format = super::dashboard::format_of(widget.format, meta);
            let (now, _) = now(app, binding, format);
            long(&mut lines, &format!("Device value  {now}"), theme.plain());
            lines.push(plain(String::new()));
            let present = app.present_option(widget, binding);
            let page = area.height.saturating_sub(8).max(1) as usize;
            let first = (selected.unwrap_or(0) + 1).saturating_sub(page);
            for (i, o) in widget.options.iter().enumerate().skip(first).take(page) {
                let mark = if present == Some(i) { "●" } else { " " };
                // The label is free text, so the value also shows.
                let value = clean(o.value.trim());
                let name = left(&clean(&o.label), inner.saturating_sub(16));
                let style = if *selected == Some(i) {
                    theme.selected()
                } else {
                    theme.plain()
                };
                lines.push(vec![Text(
                    format!("{mark} {name} {}", crate::text::right(&value, 12)),
                    style,
                )]);
            }
            if widget.options.is_empty() {
                lines.push(plain("This list has no options.".into()));
            }
            if let Some(e) = error {
                let e = format!("{} {}", glyph(Role::Error), clean(e));
                long(&mut lines, &e, theme.role(Role::Error));
            }
            format!("Write {}", clean(&binding.name))
        }
        Dialog::Command {
            command,
            value,
            name,
            focus,
            error,
        } => {
            warn = command.critical;
            long(
                &mut lines,
                &format!(
                    "Send {} ({}) to {device}?",
                    clean(&command.name),
                    command.code
                ),
                theme.strong(),
            );
            if !command.description.is_empty() {
                long(&mut lines, &clean(&command.description), theme.plain());
            }
            lines.push(plain(String::new()));
            lines.push(vec![
                Text("Value  ".into(), theme.plain()),
                Part::Field(value, 16, *focus == Focus::Value),
            ]);
            lines.push(plain(String::new()));
            let button = |text: &str, wanted: Focus| {
                let style = if *focus == wanted {
                    theme.selected()
                } else {
                    theme.plain()
                };
                Text(format!("[ {text} ]"), style)
            };
            if command.critical {
                let typed = app.typed_name();
                let what = if app.device_name().as_ref() == Some(&typed) {
                    "name"
                } else {
                    "address"
                };
                long(
                    &mut lines,
                    &format!("Type the {what} of the device: {typed}"),
                    theme.plain(),
                );
                lines.push(vec![
                    Text("> ".into(), theme.plain()),
                    Part::Field(name, inner - 2, *focus == Focus::Name),
                ]);
                long(
                    &mut lines,
                    &format!("Enter works only when the {what} is correct."),
                    theme.weak(),
                );
                lines.push(vec![button("Cancel", Focus::Cancel)]);
            } else {
                lines.push(vec![
                    button("Cancel", Focus::Cancel),
                    Text("  ".into(), theme.plain()),
                    button("Send", Focus::Send),
                ]);
            }
            if let Some(e) = error {
                long(
                    &mut lines,
                    &format!("{} {}", glyph(Role::Error), clean(e)),
                    theme.role(Role::Error),
                );
            }
            if command.critical {
                "Critical command".into()
            } else {
                "Command".into()
            }
        }
    };
    let area = centre(area, most as u16, lines.len() as u16 + 2);
    let style = theme.role(if warn { Role::Warn } else { Role::Accent });
    let inner = open(buf, area, &title, style, theme);
    for (row, parts) in lines.iter().enumerate() {
        let mut pen = Pen::line(buf, inner, row as u16);
        for part in parts {
            match part {
                Text(text, style) => {
                    pen.put(text, *style);
                }
                Part::Field(field, columns, active) => pen.field(field, *columns, *active, theme),
            }
        }
    }
}

fn choice(theme: Theme, selected: bool) -> Style {
    if selected {
        theme.selected()
    } else {
        theme.plain()
    }
}
/// The lines of the start dialog. The channels use the rows that are left.
fn start_lines<'a>(
    app: &App,
    start: &'a Start,
    theme: Theme,
    inner: usize,
    height: u16,
    lines: &mut Vec<Vec<Part<'a>>>,
) {
    let view = &app.stream.view;
    let descriptor = start.descriptor(view);
    let head = |row: Row, name: &str| {
        let mark = if row == start.row { "›" } else { " " };
        Text(format!("{mark} {}", left(name, 12)), theme.plain())
    };
    let weak = |text: &str| Text(text.into(), theme.weak());
    let field = |row: Row, name: &str, field: &'a Field, columns: usize, note: &str| {
        vec![
            head(row, name),
            Part::Field(field, columns, row == start.row),
            weak(note),
        ]
    };
    // With no text, this is the address and the stream port of the session.
    let device = app.stream_address(start).ok();
    let note = match device.filter(|_| start.address.text().trim().is_empty()) {
        Some(address) => format!(" {address}, the connected device"),
        None if start.address.text().is_empty() => {
            format!(" for example 192.168.1.10:{}", app.session.ports.stream)
        }
        None => String::new(),
    };
    let columns = if start.address.text().is_empty() {
        2
    } else {
        24
    };
    lines.push(field(
        Row::Address,
        "Address",
        &start.address,
        columns,
        &note,
    ));
    let source = match descriptor {
        Some(d) => format!(
            "‹ {} › {} kHz, {} channels",
            clean(&d.source.name),
            format_number(f64::from(d.source.rate_hz) / 1000.),
            d.channels.len()
        ),
        None => "–".into(),
    };
    lines.push(vec![
        head(Row::Source, "Source"),
        Text(source, choice(theme, start.row == Row::Source)),
    ]);
    let samples = if start.mean {
        "‹ Mean ›"
    } else {
        "‹ Pick ›"
    };
    let samples_note = if start.mean {
        "  the mean of N samples"
    } else {
        "  one sample of N"
    };
    lines.push(vec![
        head(Row::Samples, "Samples"),
        Text(samples.into(), choice(theme, start.row == Row::Samples)),
        weak(samples_note),
    ]);
    let rate = descriptor.and_then(|d| {
        let n = start.decimation.text().trim().parse::<f64>().ok()?;
        let count = (stream_view::all_channels(d) & !start.skip).count_ones();
        let bits = f64::from(d.source.rate_hz) / n.max(1.) * f64::from(count) * 32.;
        Some(format!("about {:.1} Mbit/s from the device", bits / 1e6))
    });
    let rate = rate.unwrap_or_default();
    lines.push(field(Row::Decimation, "N", &start.decimation, 8, &rate));
    let note = "ms: the device stops with no renewal";
    lines.push(field(Row::Lease, "Lease", &start.lease, 8, note));
    let note = "s of samples. Older data: high and low";
    lines.push(field(Row::Memory, "Memory", &start.memory, 8, note));

    let (role, text) = if let Some(e) = &start.error {
        (Role::Error, clean(e))
    } else if descriptor.is_some() {
        (Role::Info, "Enter starts the stream".into())
    } else if start.asked.is_none() {
        (Role::Info, "Enter asks the device for its channels".into())
    } else if let Some(problem) = &view.problem {
        (Role::Error, crate::stream::problem_text(problem))
    } else {
        (Role::Info, "The device sends its channels…".into())
    };
    if let Some(d) = descriptor {
        let own = if start.row == Row::Channels {
            "›"
        } else {
            " "
        };
        let count = (stream_view::all_channels(d) & !start.skip).count_ones();
        let title = format!("{own} Channels    {count} of {}", d.channels.len());
        lines.push(vec![Text(title, theme.plain())]);
        const COLUMNS: usize = 4;
        let wide = inner / COLUMNS;
        let page = (height as usize).saturating_sub(lines.len() + 3).max(1);
        let top = (start.channel / COLUMNS + 1).saturating_sub(page);
        let all: Vec<_> = d.channels.iter().enumerate().collect();
        for row in all.chunks(COLUMNS).skip(top).take(page) {
            let mut line = vec![];
            for (i, c) in row {
                let mark = if start.skip >> i & 1 == 0 { "x" } else { " " };
                let here = start.row == Row::Channels && start.channel == *i;
                let text = format!("[{mark}] {}", clean(&c.name));
                line.push(Text(left(&text, wide - 1), choice(theme, here)));
                line.push(Text(" ".into(), theme.plain()));
            }
            lines.push(line);
        }
    }
    let text = cut(&format!("{} {text}", glyph(role)), inner);
    lines.push(vec![Text(text, theme.role(role))]);
}

/// The present value of an entry and its time, and the unit.
fn now(app: &App, binding: &Binding, format: DisplayFormat) -> (String, String) {
    let meta = app.profile().metadata(binding.space, &binding.name);
    let unit = meta.map_or_else(String::new, |m| clean(&m.unit));
    let entry = app.profile().entry_at(binding.space, binding.address);
    let reading = app.seen.get(&(binding.space, binding.address));
    let text = match (&entry, reading.filter(|r| r.valid)) {
        (Some(e), Some(r)) => {
            let value = value_text(e, r.value, format, meta);
            let name = value_name(e, r.value, meta).unwrap_or_default();
            format!(
                "{value} {unit} {name}  (read at {})",
                time_of_day(r.timestamp)
            )
        }
        _ => "not read yet".into(),
    };
    (text, unit)
}

#[allow(clippy::too_many_arguments)]
fn write<'a>(
    app: &App,
    binding: &Binding,
    field: &'a Field,
    format: DisplayFormat,
    error: Option<&str>,
    theme: Theme,
    columns: usize,
    lines: &mut Vec<Vec<Part<'a>>>,
) {
    let text = |t: String| vec![Text(t, theme.plain())];
    let meta = app.profile().metadata(binding.space, &binding.name);
    let (now, unit) = now(app, binding, format);
    lines.push(text(format!("Device value  {now}")));
    if let Some(m) = meta.filter(|m| m.min.is_some() || m.max.is_some()) {
        let number =
            |v: Option<f64>| v.map_or_else(|| "–".into(), |v| clean(&grouped(&format_number(v))));
        lines.push(text(format!(
            "Limits        {} … {} {unit}",
            number(m.min),
            number(m.max)
        )));
    }
    if let Some(m) = meta.filter(|m| !m.value_list.is_empty()) {
        let names: Vec<_> = m
            .value_list
            .iter()
            .map(|v| format!("{} {}", clean(&v.value), clean(&v.label)))
            .collect();
        for (i, line) in wrap(&names.join(", "), columns - 14)
            .into_iter()
            .take(4)
            .enumerate()
        {
            lines.push(text(format!(
                "{}{line}",
                if i == 0 {
                    "Values        "
                } else {
                    "              "
                }
            )));
        }
    }
    lines.push(text(String::new()));
    lines.push(vec![
        Text("New value     ".into(), theme.plain()),
        Part::Field(field, 24, true),
        Text(format!(" {unit}"), theme.plain()),
    ]);
    // The raw value, or the reason why it is not possible.
    let result = app.encode(binding, field.text(), format);
    let problem = match (&result, error) {
        (_, Some(e)) => Some(e.to_string()),
        (Err(e), None) if !field.text().trim().is_empty() => Some(e.clone()),
        _ => None,
    };
    let raw = result.map_or_else(
        |_| "–".into(),
        |(e, raw)| {
            let name = value_name(&e, raw, meta).map_or_else(String::new, |n| format!("  {n}"));
            format!("0x{:08X}{name}", raw as u32)
        },
    );
    lines.push(text(format!("Raw           {raw}")));
    lines.push(text(String::new()));
    match problem {
        Some(e) => {
            for line in wrap(&format!("{} {}", glyph(Role::Error), clean(&e)), columns) {
                lines.push(vec![Text(line, theme.role(Role::Error))]);
            }
        }
        None => {
            let device = app.device_name().unwrap_or_else(|| app.typed_name());
            for line in wrap(
                &format!("Enter sends the value to {device}. Esc cancels."),
                columns,
            ) {
                lines.push(text(line));
            }
        }
    }
}

fn centre(area: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(area.width), height.min(area.height));
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}
/// An empty area with a double frame.
fn open(buf: &mut Buffer, area: Rect, title: &str, style: Style, theme: Theme) -> Rect {
    Clear.render(area, buf);
    let block = Block::bordered()
        .border_set(border::DOUBLE)
        .border_style(style);
    let mut inner = block.inner(area);
    block.render(area, buf);
    let line = Rect::new(area.x + 1, area.y, area.width - 2, 1);
    Pen::line(buf, line, 0).put(&format!(" {title} "), theme.strong());
    inner.x += 1;
    inner.width -= 2;
    inner
}

fn help(top: usize, theme: Theme, buf: &mut Buffer, area: Rect) {
    let all: Vec<&str> = HELP.lines().collect();
    let area = centre(area, 78, all.len() as u16 + 2);
    let inner = open(buf, area, "Help", theme.role(Role::Accent), theme);
    let page = inner.height as usize;
    let top = top.min(all.len().saturating_sub(page));
    for (row, line) in all.iter().skip(top).take(page).enumerate() {
        Pen::line(buf, inner, row as u16).put(line, theme.plain());
    }
}
