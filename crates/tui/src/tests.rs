//! Tests of the views and of the safety rules, with no device and no network.
//!
//! The approved screens are in `src/screens/`. `UPDATE_SCREENS=1` writes them
//! again: then look at each change.
use crate::{
    address::Part,
    app::{App, End, View},
    args::Options,
    dialog::{Dialog, Focus},
    settings::{Recent, Settings},
    stream::{Mark, Start},
    text::{unsafe_char, Field},
    views::{self, Theme},
};
use dshub_core::{
    backend::stream::{
        protocol::{
            decode, Channel, Descriptor, Message, Mode, Refusal, SampleType, Source, SourceState,
            Subscribe, Subscription,
        },
        receiver::{self, Problem, State},
        record::{Disk, Outcome, Progress},
        store::{Cause, Layout, Store},
    },
    communicator::now_ms,
    model::*,
    scanner::Network,
    session::{Action, OutcomeStatus, WriteOutcome},
    types::*,
};
use ratatui::{
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    style::Modifier,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

/// Text that would control the terminal.
const BAD: &str = "A\x1b[2J\x1b]52;c;aGk=\x07\u{9b}31m\u{202e}\nB";
const VIEWS: [View; 9] = [
    View::Connect,
    View::Registers,
    View::Parameters,
    View::System,
    View::Commands,
    View::Plot,
    View::Dashboard,
    View::Stream,
    View::Log,
];

/// An application with the CNC Profile, and the actions that it submits.
fn offline(read_only: bool) -> (App, UnboundedReceiver<Action>) {
    let options = Options {
        profile: Some("cnc motor controller".into()),
        read_only,
        ..Default::default()
    };
    let mut app = App::new(&options, vec![], Settings::default(), None).unwrap();
    let (tx, rx) = unbounded_channel();
    // The actor ends when its channel closes, and then refuses a Disconnect.
    std::mem::forget(std::mem::replace(&mut app.session.tx, tx));
    // The control state of `connection` decides.
    app.session.took_control = true;
    (app, rx)
}
/// For a picture only: nobody reads the actions.
fn still((app, rx): (App, UnboundedReceiver<Action>)) -> App {
    std::mem::forget(rx);
    app
}
fn device(name: &str) -> DiscoveredDevice {
    DiscoveredDevice {
        ip_address: "10.0.0.21".into(),
        board_name: name.into(),
        mac_address: "02:00:00:00:00:01".into(),
        device_id: 1,
        board_type: 1,
        firmware_version: 0x0200,
        tcp_port: 22009,
        udp_port: 22011,
        claimed_ip: None,
    }
}
fn connection(control: bool) -> DeviceConnection {
    DeviceConnection {
        ip: "10.0.0.21".into(),
        port: 22009,
        interface_type: InterfaceType::Tcp,
        connected: true,
        reconnecting: false,
        control_state: u32::from(control),
        device_name: None,
    }
}
fn read(app: &mut App, space: Space, values: &[i32]) {
    for (i, value) in values.iter().enumerate() {
        let reading = RegisterData {
            address: i as u16,
            name: String::new(),
            value: *value,
            valid: true,
            timestamp: now_ms(),
        };
        app.session.readings.insert((space, i as u16), reading);
    }
}
/// Connected, with Control and values.
fn online(control: bool) -> (App, UnboundedReceiver<Action>) {
    let (mut app, rx) = offline(false);
    app.session.devices = vec![device("CNC-01")];
    app.session.connection = Some(connection(control));
    read(
        &mut app,
        Space::Register,
        &[
            2, 12480, -3215, 800, 5998, 41, 1, 1, 1, 1, 12500, -3200, 800, 6000, 100,
        ],
    );
    read(
        &mut app,
        Space::Parameter,
        &[10000, 10000, 8000, 5000, 5000, 4000],
    );
    app.view = View::Registers;
    app.address.go(None);
    app.drain();
    app.session.toasts.clear();
    (app, rx)
}
fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}
fn type_text(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}
fn select(app: &mut App, name: &str) {
    let (space, view) = (app.view.space(), app.view);
    let i = match space {
        Some(s) => app.entries(s).iter().position(|e| e.name == name),
        None => app.command_list().iter().position(|c| c.name == name),
    };
    app.view = view;
    app.list().selected = i.unwrap_or_else(|| panic!("no {name}"));
    app.update();
}
/// The writes, commands and Control requests; reads and subscriptions are free.
fn sent(rx: &mut UnboundedReceiver<Action>) -> Vec<Action> {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|a| {
            matches!(
                a,
                Action::Write(..) | Action::Command(..) | Action::Control | Action::Release(_)
            )
        })
        .collect()
}
fn picture(app: &App) -> Buffer {
    let mut buffer = Buffer::empty(app.area);
    views::draw(app, Theme::from_env(), &mut buffer);
    buffer
}
/// The time at the right side of the plots in the scenes, in seconds.
const PLOT_END: f64 = 1_000_000.;
/// Puts values in Plot 1, with samples at 5 Hz before `PLOT_END`.
fn plotted(app: &mut App) {
    type Curve = fn(f64) -> f64;
    let traces: [(&str, Curve); 3] = [
        ("SPINDLE_RPM", |t| {
            6000. * (1. - (-(t - 15.).max(0.) / 6.).exp())
        }),
        (
            "SPINDLE_SPEED_SETPOINT",
            |t| {
                if t < 15. {
                    0.
                } else {
                    6000.
                }
            },
        ),
        ("SPINDLE_LOAD", |t| (25. + 16. * (t / 2.).sin()).round()),
    ];
    for (name, _) in traces {
        select(app, name);
        press(app, KeyCode::Char('g'));
    }
    app.session.toasts.clear();
    app.view = View::Plot;
    app.plotting.paused = Some(PLOT_END);
    for (name, value) in traces {
        let parsed = app.profile().parsed(Space::Register);
        let address = parsed
            .entries
            .iter()
            .find(|e| e.name == name)
            .unwrap()
            .address;
        let times = (0..325).map(|i| i as f64 * 0.2);
        // The load has a gap of 5 s.
        let times = times.filter(|t| name != "SPINDLE_LOAD" || !(40. ..45.).contains(t));
        let points = times.map(|t| [PLOT_END - 65. + t, value(t)]).collect();
        app.session
            .histories
            .insert((Space::Register, address), points);
    }
    press(app, KeyCode::Char('e'));
    press(app, KeyCode::Down);
    press(app, KeyCode::Down);
    press(app, KeyCode::Right);
    press(app, KeyCode::Right);
    press(app, KeyCode::Enter);
}
/// The description of a source as on an SCE-CC, with fewer channels.
fn source() -> Descriptor {
    let channel = |name: &str, unit: &str, kind, scale| Channel {
        name: name.into(),
        unit: unit.into(),
        kind,
        scale,
        offset: 0.,
    };
    Descriptor {
        source: Source {
            id: 1,
            name: "ADC".into(),
            channels: 6,
            descriptor_version: 0,
            state: SourceState::Running,
            rate_hz: 48_000.,
        },
        channels: vec![
            channel("ADC0", "V", SampleType::I32, 0.001),
            channel("ADC1", "V", SampleType::I32, 0.001),
            channel("VIN", "V", SampleType::F32, 1.),
            channel("VOUT", "V", SampleType::F32, 1.),
            channel("DUTY", "", SampleType::F32, 1.),
            channel("FLAGS", "", SampleType::U32, 1.),
        ],
    }
}
/// A data packet of the protocol with 20 frames.
fn packet(sequence: u32, first: u64, skipped: u32) -> Vec<u8> {
    let mut out = b"DSST\x01\x10\0\0\x01\0\0\0".to_vec();
    out.extend(0x3f_u32.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(20_u16.to_le_bytes());
    out.extend(sequence.to_le_bytes());
    out.extend(first.to_le_bytes());
    out.extend(skipped.to_le_bytes());
    for i in first..first + 20 {
        let turn = i as f64 / 48_000. * 40. * std::f64::consts::TAU;
        let state = u32::from(i > 3_000) + u32::from(i > 7_000);
        let flags = u32::from(turn.sin() > 0.) | 1 << 1 | state << 4 | u32::from(i > 8_000) << 9;
        let words = [
            ((turn.sin() * 5000.) as i32) as u32,
            ((turn.cos() * 3000. + 1000.) as i32) as u32,
            (24. + 0.2 * (turn * 3.).sin() as f32).to_bits(),
            (12. - 0.5 * turn.sin() as f32).to_bits(),
            (0.5 + 0.1 * turn.cos() as f32).to_bits(),
            flags,
        ];
        words.iter().for_each(|w| out.extend(w.to_le_bytes()));
    }
    out
}
/// Shows 200 ms of a stream. With `losses`, the device skips 480 frames, and
/// the network loses 60 packets.
fn streamed(app: &mut App, losses: bool) {
    let descriptor = Arc::new(source());
    let mut store = Store::default();
    let layout = Layout::new(&descriptor, 0x3f, 1, Mode::Pick);
    store.reset(layout, descriptor.clone(), 10.);
    let mut sequence = 0;
    let mut first = 0;
    while first < 9_600 {
        let mut cause = None;
        if losses && first == 5_600 {
            (first, cause) = (
                first + 480,
                Some(Cause::Lost {
                    packets: 0,
                    frames: 480,
                    skipped: 480,
                }),
            );
        }
        if losses && first == 7_200 {
            (first, cause) = (
                first + 1_200,
                Some(Cause::Lost {
                    packets: 60,
                    frames: 1_200,
                    skipped: 0,
                }),
            );
        }
        let bytes = packet(sequence, first, 0);
        let Ok(Message::Data(data)) = decode(&bytes) else {
            panic!("the packet is not correct");
        };
        store.push(&data, cause, 0.);
        (sequence, first) = (sequence + 1, first + 20);
    }
    app.stream.data = Some(store.snapshot());
    let address = "10.0.0.34:22012".parse().unwrap();
    let v = &mut app.stream.view;
    v.state = State::Streaming;
    v.address = Some(address);
    v.sources = vec![descriptor.source.clone()];
    v.descriptors.insert(1, descriptor);
    v.settings = Some(receiver::Settings {
        address,
        subscribe: Subscribe {
            source: 1,
            mode: Mode::Pick,
            decimation: 1,
            mask: 0x3f,
            lease_ms: 2000,
        },
        raw_seconds: 10.,
        wait_until_free: false,
    });
    v.subscription = Some(Subscription {
        lease_ms: 2000,
        mask: 0x3f,
        decimation: 1,
        mode: Mode::Pick,
        max_frames: 20,
    });
    v.packets_per_s = 2400.;
    if losses {
        v.counters.lost_frames = 1_680;
        v.counters.skipped_frames = 480;
    }
    let bit = |bit, label: &str| FlagLabel {
        bit,
        width: 1,
        label: label.into(),
        values: vec![],
    };
    let mut state = bit(4, "State");
    state.width = 2;
    state.values = ["Off", "Ramp", "Run"]
        .iter()
        .enumerate()
        .map(|(i, name)| ValueLabel {
            value: i.to_string(),
            label: name.to_string(),
        })
        .collect();
    let labels = vec![bit(0, "Regulation"), bit(1, "Loop on"), state];
    let channels = std::iter::once(("FLAGS".to_string(), labels)).collect();
    let i = app.profile;
    app.profiles[i].stream_flags.insert("ADC".into(), channels);
    app.settings.stream.span = 0.1;
    app.view = View::Stream;
    app.update();
}
/// The start dialog, after the reply of the device.
fn start_dialog(app: &mut App) {
    app.view = View::Stream;
    app.update();
    press(app, KeyCode::Char('s'));
    let v = &mut app.stream.view;
    v.address = Some("10.0.0.21:22012".parse().unwrap());
    v.descriptors.insert(1, Arc::new(source()));
}
/// Shows a dashboard, with samples for its trends.
fn dashboard(app: &mut App, index: usize) {
    app.view = View::Dashboard;
    app.dash.dashboard = index;
    app.update();
    for (n, item) in app.dash.sheet.items.iter().enumerate() {
        if item.widget.kind == WidgetKind::MiniPlot {
            let Some(b) = &item.widget.binding else {
                continue;
            };
            let value = |t: f64| 5000. * (t / (4. + n as f64)).sin();
            let times = (0..280).map(|i| i as f64 * 0.25);
            let points = times.map(|t| [PLOT_END - 70. + t, value(t)]).collect();
            app.session.histories.insert((b.space, b.address), points);
        }
    }
    app.drain();
}
/// Selects the control with this label (or the label of its row or direction)
/// and presses Enter.
fn use_control(app: &mut App, label: &str) {
    let sheet = &app.dash.sheet;
    let found = sheet.controls.iter().position(|c| {
        let w = &sheet.items[c.item].widget;
        w.label == label
            || w.directions.get(c.part).is_some_and(|d| d.label == label)
            || w.rows.get(c.part).is_some_and(|b| b.name == label)
    });
    app.dash.selected = Some(found.unwrap_or_else(|| panic!("no {label}")));
    app.dash.top = sheet.controls[found.unwrap()].place.y.saturating_sub(1);
    app.update();
    assert!(app.dash.selected.is_some(), "{label} is not on the screen");
    press(app, KeyCode::Enter);
}
/// The text of the picture. `text::time_of_day` gives a fixed text in tests.
fn text(app: &App) -> String {
    let b = picture(app);
    let mut out = String::new();
    for y in 0..b.area.height {
        let line: String = (0..b.area.width).map(|x| b[(x, y)].symbol()).collect();
        out += line.trim_end();
        out.push('\n');
    }
    out
}
fn resize(app: &mut App, width: u16, height: u16) {
    app.area = Rect::new(0, 0, width, height);
    app.update();
}
fn outcome(status: OutcomeStatus) -> WriteOutcome {
    WriteOutcome {
        sent_at: now_ms(),
        status,
        acked_at: None,
        refusal: None,
    }
}

// ── T2: the screens ──────────────────────────────────────────────────────────

fn scenes() -> Vec<(&'static str, App)> {
    let mut out = vec![];
    let mut app = still(offline(false));
    app.session.devices = vec![device("CNC-01"), {
        let mut d = device("SCE-CC");
        d.ip_address = "10.0.0.34".into();
        d.board_type = 2;
        d.firmware_version = 0x0401;
        d
    }];
    for (address, udp, name) in [
        ("10.0.0.21:22009", false, Some("CNC-01")),
        ("192.168.1.50:22011", true, None),
    ] {
        app.settings.recent.push(Recent {
            address: address.into(),
            udp,
            name: name.map(String::from),
            profile: Some("cnc_motor_controller".into()),
            // A day with the same text in each time zone and each year.
            used: 1_766_318_400_000.,
        });
    }
    app.address.set("10.0.0.21", None);
    app.address.go(None);
    out.push(("connect", app));

    let mut app = still(offline(false));
    type_text(&mut app, "10.0.0.300");
    press(&mut app, KeyCode::Enter);
    out.push(("address", app));

    let mut app = still(offline(false));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('o'));
    out.push(("ports", app));

    let mut app = still(offline(false));
    app.session.unanswered = Some(two_networks());
    press(&mut app, KeyCode::Esc);
    out.push(("no-reply", app));

    let mut app = still(offline(false));
    app.session.unanswered = Some(two_networks());
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('a'));
    out.push(("scan", app));

    let results = |app: &mut App| {
        for (address, status) in [
            (10, OutcomeStatus::Refused),
            (12, OutcomeStatus::Unknown),
            (13, OutcomeStatus::Confirmed),
            (14, OutcomeStatus::Sending),
        ] {
            let key = (Space::Register, address);
            app.session.writes.insert(key, outcome(status));
        }
    };
    let mut app = still(online(true));
    results(&mut app);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    let text = "SPINDLE_SPEED_SETPOINT = 6000 RPM: the device confirmed the write";
    app.session.toast(Role::Ok, text);
    out.push(("registers", app));

    let mut app = still(online(true));
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "7500");
    out.push(("write", app));

    let mut app = still(online(true));
    app.view = View::Commands;
    app.session
        .commands
        .insert(0, outcome(OutcomeStatus::Confirmed));
    app.update();
    out.push(("commands", app));

    let mut app = still(online(true));
    app.view = View::Commands;
    select(&mut app, "Reset Firmware");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "CNC");
    out.push(("critical", app));

    let mut app = still(online(true));
    results(&mut app);
    let c = app.session.connection.as_mut().unwrap();
    (c.connected, c.reconnecting, c.control_state) = (false, true, 0);
    app.session.readings.clear();
    app.lost = Some(now_ms() - 6100.);
    out.push(("lost", app));

    let mut app = still(online(false));
    app.session.logs.clear();
    app.view = View::Log;
    app.session
        .toast(Role::Info, "Connected via TCP to 10.0.0.21:22009");
    app.session.toast(Role::Warn, "UDP replies are not authenticated and are easy to spoof on a shared network. Prefer TCP where possible.");
    app.session.toast(Role::Error, "Connection timed out");
    app.update();
    out.push(("log", app));

    let mut app = still(online(false));
    app.dialog = Some(Dialog::Help { top: 0 });
    out.push(("help", app));

    let mut app = still(online(false));
    app.session.connection.as_mut().unwrap().control_state = 2;
    press(&mut app, KeyCode::Char('C'));
    out.push(("control", app));

    let mut app = still(online(true));
    press(&mut app, KeyCode::Char('C'));
    out.push(("release", app));

    let mut app = still(online(false));
    plotted(&mut app);
    out.push(("plot", app));

    let mut app = still(online(false));
    app.ascii = true;
    plotted(&mut app);
    press(&mut app, KeyCode::Char('m'));
    press(&mut app, KeyCode::Char('m'));
    (0..8).for_each(|_| press(&mut app, KeyCode::Right));
    out.push(("cursors", app));

    let mut app = still(online(false));
    plotted(&mut app);
    press(&mut app, KeyCode::Char('e'));
    out.push(("traces", app));

    for (i, name) in ["operator", "trends", "tuning"].into_iter().enumerate() {
        let mut app = still(online(true));
        results(&mut app);
        dashboard(&mut app, i);
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
        }
        out.push((name, app));
    }
    let mut app = still(online(true));
    dashboard(&mut app, 0);
    use_control(&mut app, "Jog step");
    out.push(("options", app));

    let mut app = still(online(false));
    app.profile = 0;
    read(&mut app, Space::SysRegister, &[0x1234; 20]);
    app.drain();
    dashboard(&mut app, 0);
    out.push(("showcase", app));

    let mut app = still(online(false));
    app.view = View::Stream;
    out.push(("stream_none", app));

    let mut app = still(online(false));
    streamed(&mut app, true);
    let recording = Progress {
        files: vec!["/data/stream-20261229-101500.dsraw".into()],
        bytes: 1_900_000_000,
        packets: 1,
        free: Some(44_000_000_000),
        ..Default::default()
    };
    app.stream.recording = Some((recording, Duration::from_secs(605)));
    out.push(("stream", app));

    let mut app = still(online(false));
    streamed(&mut app, false);
    press(&mut app, KeyCode::Char(' '));
    app.stream.view.state = State::Refused(Refusal::Full);
    out.push(("stream_busy", app));

    let mut app = still(online(false));
    start_dialog(&mut app);
    for _ in 0..6 {
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Char(' '));
    out.push(("stream_start", app));

    let mut app = still(online(false));
    streamed(&mut app, true);
    app.settings.stream.hidden.insert("ADC1".into());
    press(&mut app, KeyCode::Char('x'));
    out.push(("stream_channels", app));

    let mut app = still(online(false));
    streamed(&mut app, true);
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Down);
    out.push(("stream_record", app));
    out
}

#[test]
fn the_screens_agree_with_the_approved_screens() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/screens");
    let update = std::env::var_os("UPDATE_SCREENS").is_some();
    let mut different = vec![];
    for (name, mut app) in scenes() {
        for (width, height) in [(80, 24), (100, 30), (200, 60)] {
            resize(&mut app, width, height);
            // The other scenes can need some seconds on a busy computer.
            if app.lost.is_some() {
                app.lost = Some(now_ms() - 6100.);
            }
            let seen = text(&app);
            let file = folder.join(format!("{name}-{width}x{height}.txt"));
            if update {
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(&file, &seen).unwrap();
            } else if std::fs::read_to_string(&file)
                .unwrap_or_default()
                .replace('\r', "")
                != seen
            {
                different.push(format!("{}\n{seen}", file.display()));
            }
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

#[test]
fn no_size_and_no_view_stops_the_program() {
    let (mut app, _rx) = online(true);
    let command = app.command_list()[0].clone();
    let mut critical = command.clone();
    critical.critical = true;
    let (space, entry) = (Space::Register, app.entries(Space::Register)[13].clone());
    plotted(&mut app);
    press(&mut app, KeyCode::Char('m'));
    streamed(&mut app, true);
    let dialogs = [
        None,
        Some(Dialog::Help { top: 500 }),
        Some(Dialog::Quit),
        Some(Dialog::Control {
            owner: 102,
            own: false,
            release: true,
        }),
        Some(Dialog::Profiles { selected: 1 }),
        Some(Dialog::Traces { selected: 2 }),
        Some(Dialog::Range {
            low: Default::default(),
            high: Default::default(),
            second: true,
            error: Some("error".into()),
        }),
        Some(Dialog::Channels { selected: 40 }),
        Some(Dialog::RecordStream { csv: true }),
        Some(Dialog::Stream(Box::new(Start {
            asked: Some("10.0.0.34:22012".parse().unwrap()),
            channel: 5,
            ..Start::new(&app.settings.stream)
        }))),
        Some(Dialog::Write {
            binding: Binding::new(space, &entry),
            field: Default::default(),
            format: DisplayFormat::Native,
            error: None,
        }),
        Some(Dialog::command(command)),
        Some(Dialog::command(critical)),
    ];
    let sizes = (1..=30)
        .flat_map(|w| (1..=30).map(move |h| (w, h)))
        .chain((78..=102).flat_map(|w| (22..=26).map(move |h| (w, h))))
        .chain([(1, 300), (500, 1), (500, 24), (80, 200)]);
    for (width, height) in sizes {
        for view in VIEWS {
            app.view = view;
            for dialog in &dialogs {
                app.dialog = dialog.clone();
                resize(&mut app, width, height);
                picture(&app);
            }
        }
    }
}

#[test]
fn a_small_terminal_takes_no_key_but_quit() {
    let (mut app, mut rx) = online(true);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "7500");
    resize(&mut app, 79, 24);
    assert!(text(&app).contains("too small"));
    press(&mut app, KeyCode::Enter);
    assert!(sent(&mut rx).is_empty());
    resize(&mut app, 80, 24);
    press(&mut app, KeyCode::Enter);
    assert_eq!(sent(&mut rx).len(), 1);
    resize(&mut app, 10, 5);
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(app.end, Some(End::User));
}

// ── T3: the safety rules ─────────────────────────────────────────────────────

/// R2: each key alone, in each view, and also each key held.
#[test]
fn no_single_key_writes_or_sends_a_command() {
    let mut keys: Vec<KeyCode> = (' '..='~').map(KeyCode::Char).collect();
    keys.extend([
        KeyCode::Enter,
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Esc,
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::F(1),
    ]);
    let (mut app, mut rx) = online(true);
    for view in VIEWS.into_iter().filter(|v| *v != View::Connect) {
        for key in &keys {
            for row in [0, 13] {
                app.dialog = None;
                app.view = view;
                app.list().finding = false;
                app.list().find.clear();
                app.list().selected = row;
                app.update();
                for _ in 0..12 {
                    press(&mut app, *key);
                }
                assert_eq!(format!("{:?}", sent(&mut rx)), "[]", "{view:?} {key:?}");
                app.end = None;
            }
        }
    }
    assert!(app.session.recording.is_none());
}

/// R1: a write needs Control, and a system register is read-only.
#[test]
fn a_write_needs_control_and_a_writable_entry() {
    let (mut app, mut rx) = online(false);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    assert!(text(&app).contains("Take Control first"));
    app.view = View::Commands;
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());

    let (mut app, mut other) = online(true);
    select(&mut app, "MOTOR_X_ENCODER");
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none() && text(&app).contains("read-only"));
    app.view = View::System;
    app.update();
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    assert!(sent(&mut rx).is_empty() && sent(&mut other).is_empty());
}

#[test]
fn a_write_goes_out_one_time_with_its_result() {
    let (mut app, mut rx) = online(true);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "7 500");
    press(&mut app, KeyCode::Enter);
    let actions = sent(&mut rx);
    assert!(
        matches!(actions[..], [Action::Write(Space::Register, 13, 7500)]),
        "{actions:?}"
    );
    assert!(app.dialog.is_none());
    // Submitted is not confirmed.
    app.drain();
    assert!(text(&app).contains("… Sending") && !text(&app).contains("Confirmed"));
    for (status, table, message) in [
        (OutcomeStatus::Unknown, "? Unknown", "no reply"),
        (
            OutcomeStatus::Refused,
            "✖ Refused",
            "Refused: the device does not permit this value. SPINDLE_SPEED_SETPOINT",
        ),
        (
            OutcomeStatus::Confirmed,
            "✔ Confirmed",
            "confirmed the write",
        ),
    ] {
        let key = (Space::Register, 13);
        let o = app.session.writes.get_mut(&key).unwrap();
        o.status = status;
        o.refusal = (status == OutcomeStatus::Refused).then_some(-10);
        assert!(app.drain());
        let shown = text(&app);
        assert!(shown.contains(table) && shown.contains(message), "{shown}");
        resize(&mut app, 100, 24);
        let shown = text(&app);
        assert!(
            shown.contains("SPINDLE_SPEED_SETPOINT = 7500 RPM"),
            "{shown}"
        );
        resize(&mut app, 80, 24);
    }
}

#[test]
fn a_wrong_value_stays_in_the_dialog() {
    let (mut app, mut rx) = online(true);
    let p = &mut app.profiles[app.profile];
    let meta = p
        .registers_metadata
        .entry("SPINDLE_SPEED_SETPOINT".into())
        .or_default();
    (meta.min, meta.max) = (Some(0.), Some(24000.));
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    for (value, message) in [
        ("", "Type a value"),
        ("fast", "Expected an unsigned"),
        ("-1", "Expected an unsigned"),
        ("24001", "above the maximum 24000"),
    ] {
        press(&mut app, KeyCode::Enter);
        type_text(&mut app, value);
        press(&mut app, KeyCode::Enter);
        assert!(text(&app).contains(message), "{value}: {}", text(&app));
        press(&mut app, KeyCode::Esc);
        assert!(app.dialog.is_none());
    }
    assert!(sent(&mut rx).is_empty());
}

/// R4: a critical command needs the name of the device.
#[test]
fn a_critical_command_needs_the_typed_name() {
    let (mut app, mut rx) = online(true);
    app.view = View::Commands;
    select(&mut app, "Reset Firmware");
    press(&mut app, KeyCode::Enter);
    for wrong in ["", "CNC", "CNC-02"] {
        for _ in 0..12 {
            press(&mut app, KeyCode::Backspace);
        }
        type_text(&mut app, wrong);
        press(&mut app, KeyCode::Enter);
        assert!(app.dialog.is_some(), "{wrong}");
    }
    assert!(sent(&mut rx).is_empty());
    for _ in 0..12 {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "CNC-01");
    // The name alone is not sufficient: the name field must have the keys.
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Enter);
    assert!(sent(&mut rx).is_empty());
    // Enter in the value field went to the name field.
    press(&mut app, KeyCode::Enter);
    let actions = sent(&mut rx);
    assert!(
        matches!(actions[..], [Action::Command(65002, 0)]),
        "{actions:?}"
    );
}

#[test]
fn a_device_with_no_name_needs_its_address() {
    let (mut app, _rx) = online(true);
    for name in ["", "速度", "\x1b[31m"] {
        app.session.devices = vec![device(name)];
        assert_eq!(app.typed_name(), "10.0.0.21", "{name:?}");
    }
    app.session.devices.clear();
    assert_eq!(app.typed_name(), "10.0.0.21");
}

#[test]
fn a_command_starts_with_cancel() {
    let (mut app, mut rx) = online(true);
    app.view = View::Commands;
    app.update();
    press(&mut app, KeyCode::Enter);
    assert!(matches!(&app.dialog, Some(Dialog::Command { focus, .. }) if *focus == Focus::Cancel));
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Enter);
    let code = app.command_list()[0].code;
    let actions = sent(&mut rx);
    assert!(
        matches!(actions[..], [Action::Command(c, 0)] if c == code),
        "{actions:?}"
    );
}

#[test]
fn control_needs_enter() {
    let (mut app, mut rx) = online(false);
    press(&mut app, KeyCode::Char('C'));
    assert!(sent(&mut rx).is_empty());
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('C'));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(sent(&mut rx)[..], [Action::Control]));
}

/// The first line names the interface that has Control, at each size.
#[test]
fn the_first_line_names_the_owner_of_control() {
    for (udp, owner, took, name) in [
        (false, 0, false, "◇ Control: nobody"),
        (false, 1, true, "◆ Control held"),
        (true, 2, true, "◆ Control held (shared on UDP)"),
        (true, 2, false, "◇ Control: a UDP client"),
        (false, 101, false, "◇ Control: TCP command line"),
        (false, 103, false, "◇ Control: control panel"),
    ] {
        for width in [80, 100, 200] {
            let (mut app, _rx) = online(false);
            let mut c = connection(false);
            c.ip = "192.168.100.100".into();
            c.control_state = owner;
            if udp {
                c.interface_type = InterfaceType::Udp;
            }
            app.session.connection = Some(c);
            app.session.took_control = took;
            app.session.devices[0].ip_address = "192.168.100.100".into();
            app.session.devices[0].board_name = "A device with a long name".into();
            resize(&mut app, width, 24);
            let first = text(&app).lines().next().unwrap().to_string();
            assert!(first.contains(name), "{width}: {first}");
        }
    }
    let (mut app, _rx) = online(false);
    app.session.read_only = true;
    app.session.connection.as_mut().unwrap().control_state = 102;
    let first = text(&app).lines().next().unwrap().to_string();
    assert!(first.contains("◇ Read-only  Control: USB"), "{first}");
}

/// T5 and T8 in the terminal: a release needs the dialog and Enter.
#[test]
fn control_can_be_released() {
    // The own Control.
    let (mut app, mut rx) = online(true);
    press(&mut app, KeyCode::Char('C'));
    assert!(text(&app).contains("Release Control of CNC-01?"));
    press(&mut app, KeyCode::Esc);
    assert!(sent(&mut rx).is_empty());
    press(&mut app, KeyCode::Char('C'));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(sent(&mut rx)[..], [Action::Release(1)]));
    assert!(!app.session.controlled() && app.dialog.is_none());

    // The Control of USB: Take Control is the first choice.
    for (down, release) in [(0, false), (1, true), (2, false)] {
        let (mut app, mut rx) = online(false);
        app.session.connection.as_mut().unwrap().control_state = 102;
        press(&mut app, KeyCode::Char('C'));
        assert!(text(&app).contains("USB"), "{}", text(&app));
        for _ in 0..down {
            press(&mut app, KeyCode::Down);
        }
        assert!(sent(&mut rx).is_empty());
        // The release is for the owner that the user saw.
        app.session.connection.as_mut().unwrap().control_state = 103;
        press(&mut app, KeyCode::Enter);
        match sent(&mut rx)[..] {
            [Action::Release(102)] => assert!(release),
            [Action::Control] => assert!(!release),
            ref other => panic!("{other:?}"),
        }
    }

    // Nobody has it: there is nothing to release.
    let (mut app, mut rx) = online(false);
    press(&mut app, KeyCode::Char('C'));
    assert!(!text(&app).contains("Release"));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(sent(&mut rx)[..], [Action::Control]));
}

/// R7: old values, and no write.
/// Windows ends the program some seconds after its window closes. So a slow
/// disk must not delay the device of the stream and the release of Control.
#[test]
fn the_end_does_not_wait_for_the_file_of_a_stream_first() {
    use std::time::{Duration, Instant};
    let (mut app, _rx) = online(true);
    let device = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    device
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let address = device.local_addr().unwrap();
    app.stream
        .describe(address, app.session._runtime.handle(), || {});
    app.stream.start(receiver::Settings {
        address,
        subscribe: Subscribe {
            source: 1,
            mode: Mode::Pick,
            decimation: 1,
            mask: 1,
            lease_ms: 2000,
        },
        raw_seconds: 10.,
        wait_until_free: false,
    });
    app.stream.record_to(Disk {
        create: Box::new(|_| Ok(Box::new(Vec::new()))),
        free: Box::new(|_| {
            std::thread::sleep(Duration::from_millis(1500));
            Ok(u64::MAX)
        }),
        ..Default::default()
    });
    let begin = Instant::now();
    let stopped = std::thread::spawn(move || {
        let mut data = [0; 64];
        // Byte 5 is the kind of the request: 4 is UNSUBSCRIBE.
        while device.recv(&mut data).is_ok() {
            if data[5] == 4 {
                return begin.elapsed();
            }
        }
        Duration::MAX
    });
    // The session tells when it is disconnected.
    let (tell, told) = std::sync::mpsc::channel();
    app.set_notifier(move || {
        let _ = tell.send(begin.elapsed());
    });
    app.close();
    let all = begin.elapsed();
    let (stopped, left) = (stopped.join().unwrap(), told.try_recv().unwrap());
    let seen = format!("stop {stopped:?}, disconnect {left:?}, end {all:?}");
    assert!(all > Duration::from_millis(1000), "no slow disk: {seen}");
    assert!(stopped < Duration::from_millis(500), "{seen}");
    assert!(left < Duration::from_millis(500), "{seen}");
}

#[test]
fn a_lost_connection_closes_the_dialog_and_marks_the_values() {
    let (mut app, mut rx) = online(true);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "7500");
    let mut lost = connection(false);
    (lost.connected, lost.reconnecting) = (false, true);
    app.session
        .app
        .emit(dshub_core::runtime::Event::ConnectionStatus(lost));
    assert!(app.drain());
    assert!(app.dialog.is_none());
    let shown = text(&app);
    // The value stays on the screen, with a mark that is not only a colour.
    assert!(shown.contains("!         6000 RPM"), "{shown}");
    assert!(shown.contains("Writes are blocked"), "{shown}");
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    assert!(sent(&mut rx).is_empty());
}

#[test]
fn a_device_that_ends_each_connection_can_have_another_client() {
    let (mut app, _rx) = online(false);
    app.lost = Some(now_ms());
    assert!(text(&app).contains("The values are old"));
    app.session
        .app
        .emit(dshub_core::runtime::Event::ClientLimit);
    app.drain();
    resize(&mut app, 80, 24);
    assert!(text(&app).contains("another client has it"));
    // A new connection removes the message.
    let status = dshub_core::runtime::Event::ConnectionStatus(connection(false));
    app.session.app.emit(status);
    app.drain();
    assert!(!app.session.client_limit);
}

#[test]
fn a_value_with_no_new_reading_is_old() {
    let (mut app, _rx) = online(true);
    let key = (Space::Register, 0);
    assert!(app.trouble(key, true).is_none());
    app.seen.get_mut(&key).unwrap().timestamp -= 10_000.;
    assert_eq!(app.trouble(key, true).unwrap().0, Role::Warn);
    app.seen.get_mut(&key).unwrap().valid = false;
    assert_eq!(app.trouble(key, true).unwrap().0, Role::Error);
}

/// R8: the map changed since the dialog opened.
#[test]
fn a_changed_map_blocks_the_write() {
    let (mut app, mut rx) = online(true);
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "7500");
    let p = &mut app.profiles[app.profile];
    p.registers_map = p
        .registers_map
        .replace("SPINDLE_SPEED_SETPOINT", "COOLANT_SETPOINT");
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("Needs review"));
    assert!(sent(&mut rx).is_empty());
}

#[test]
fn read_only_mode_opens_no_dialog() {
    let (mut app, mut rx) = offline(true);
    app.session.connection = Some(connection(true));
    app.view = View::Registers;
    app.drain();
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    app.view = View::Commands;
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    app.session.connection = Some(connection(false));
    press(&mut app, KeyCode::Char('C'));
    assert!(app.dialog.is_none());
    assert!(sent(&mut rx).is_empty());
}

// ── T4: paste and hostile text ───────────────────────────────────────────────

/// R5: pasted text operates no key.
#[test]
fn pasted_text_operates_nothing() {
    let (mut app, mut rx) = online(true);
    for view in VIEWS {
        app.view = view;
        app.update();
        app.paste("q\r\n4\rC\r7500\r\x1b[B\r");
        assert!(app.dialog.is_none() && app.end.is_none());
        assert_eq!(app.view, view);
    }
    app.view = View::Registers;
    select(&mut app, "SPINDLE_SPEED_SETPOINT");
    press(&mut app, KeyCode::Enter);
    app.paste("75\r00\r");
    assert!(sent(&mut rx).is_empty());
    assert!(app.dialog.is_some());
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        sent(&mut rx)[..],
        [Action::Write(Space::Register, 13, 7500)]
    ));
}

/// R6: text from a device or a file.
#[test]
fn hostile_text_stays_text() {
    let (mut app, _rx) = online(true);
    app.session.devices = vec![device(BAD)];
    app.settings.recent = vec![Recent {
        address: BAD.into(),
        udp: false,
        name: Some(BAD.into()),
        profile: None,
        used: 0.,
    }];
    let p = &mut app.profiles[app.profile];
    p.name = BAD.into();
    p.sys_commands.push(SysCommand {
        code: 1,
        name: BAD.into(),
        description: BAD.into(),
        critical: true,
    });
    let meta = p
        .registers_metadata
        .entry("SPINDLE_SPEED_SETPOINT".into())
        .or_default();
    (meta.unit, meta.description) = (BAD.into(), BAD.into());
    meta.value_list = vec![ValueLabel {
        value: "6000".into(),
        label: BAD.into(),
    }];
    streamed(&mut app, true);
    let mut descriptor = source();
    descriptor.source.name = BAD.into();
    for c in &mut descriptor.channels {
        (c.name, c.unit) = (BAD.into(), BAD.into());
    }
    let descriptor = Arc::new(descriptor);
    let mut store = Store::default();
    let layout = Layout::new(&descriptor, 0x3f, 1, Mode::Pick);
    store.reset(layout, descriptor.clone(), 10.);
    let bytes = packet(0, 0, 0);
    let Ok(Message::Data(data)) = decode(&bytes) else {
        panic!("the packet is not correct");
    };
    store.push(&data, None, 0.);
    app.stream.data = Some(store.snapshot());
    let v = &mut app.stream.view;
    v.sources = vec![descriptor.source.clone()];
    v.descriptors.insert(1, descriptor);
    v.problem = Some(Problem::Socket(BAD.into()));
    let recording = Progress {
        files: vec![BAD.into()],
        ..Default::default()
    };
    app.stream.recording = Some((recording, Duration::ZERO));
    let mut start = Start::new(&app.settings.stream);
    start.address = Field::new(BAD);
    start.asked = app.stream.view.address;
    app.session.toast(Role::Error, BAD);
    let bad = p_command(&app);
    let entry = app.entries(Space::Register)[13].clone();
    let dialogs = [
        None,
        Some(Dialog::Stream(Box::new(start))),
        Some(Dialog::Channels { selected: 0 }),
        Some(Dialog::command(bad)),
        Some(Dialog::Control {
            owner: 102,
            own: false,
            release: true,
        }),
        Some(Dialog::Profiles { selected: 0 }),
        Some(Dialog::Write {
            binding: Binding::new(Space::Register, &entry),
            field: Default::default(),
            format: DisplayFormat::Native,
            error: Some(BAD.into()),
        }),
    ];
    for view in VIEWS {
        for dialog in &dialogs {
            app.view = view;
            app.list().selected = 13;
            app.dialog = dialog.clone();
            resize(&mut app, 200, 60);
            let shown = picture(&app);
            let bad = shown
                .content
                .iter()
                .find(|c| c.symbol().chars().any(unsafe_char));
            assert!(bad.is_none(), "{view:?} {dialog:?} {bad:?}");
        }
    }
    // The text is there, without its control characters.
    app.dialog = None;
    app.view = View::Log;
    assert!(
        text(&app).contains("A·[2J·]52;c;aGk=··31m· B"),
        "{}",
        text(&app)
    );
}
fn p_command(app: &App) -> SysCommand {
    let mut commands = app.command_list().into_iter();
    commands.find(|c| c.code == 1 && c.critical).unwrap()
}

// ── Other rules ──────────────────────────────────────────────────────────────

#[test]
fn only_the_shown_values_are_polled() {
    let (mut app, mut rx) = online(false);
    let mut last = || {
        let mut wanted = None;
        while let Ok(action) = rx.try_recv() {
            if let Action::Subscriptions(set) = action {
                wanted = Some(set);
            }
        }
        wanted
    };
    let set = last().unwrap();
    assert_eq!(set.len(), 15);
    assert!(set.iter().all(|s| s.0 == Space::Register && s.3 == 500));
    app.view = View::Parameters;
    app.update();
    let set = last().unwrap();
    // 25 entries, and 16 rows on the screen.
    assert_eq!(set.len(), 16);
    assert!(set.iter().all(|s| s.0 == Space::Parameter));
    press(&mut app, KeyCode::Char('a'));
    assert!(last().unwrap().is_empty());
    app.view = View::Log;
    app.update();
    assert!(last().is_none());
}

/// The recording key makes a file, so the script `tui_check.py` tests it.
#[test]
fn a_small_and_a_capital_letter_are_the_same_key() {
    let after = |view, letter| {
        let (mut app, mut rx) = online(false);
        if view == View::Plot {
            plotted(&mut app);
        }
        if view == View::Stream {
            streamed(&mut app, false);
            app.stream.view.state = State::Stopped;
        }
        app.view = view;
        app.update();
        let before = text(&app);
        while rx.try_recv().is_ok() {}
        press(&mut app, KeyCode::Char(letter));
        let actions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
            .map(|a| format!("{a:?}"))
            .collect();
        let screen = text(&app);
        let news = screen != before || !actions.is_empty() || app.end.is_some();
        (news, screen, actions, app.end.is_some())
    };
    let everywhere = "cdpq";
    for (view, own) in [
        (View::Registers, "aifg"),
        (View::Parameters, "aifg"),
        (View::System, "aifg"),
        (View::Plot, "myen"),
        (View::Commands, ""),
        (View::Dashboard, "n"),
        (View::Stream, "sxf"),
        (View::Log, ""),
        (View::Connect, "tsixo"),
    ] {
        for letter in everywhere.chars().chain(own.chars()) {
            if (view, letter) == (View::Connect, 'd') {
                continue;
            }
            let small = after(view, letter);
            assert!(small.0, "{letter} does nothing in {view:?}");
            assert_eq!(small, after(view, letter.to_ascii_uppercase()), "{letter}");
        }
    }
}

/// The address, the port and the transport that a connection starts with.
fn connects(rx: &mut UnboundedReceiver<Action>) -> Vec<(String, u16, bool)> {
    let of = |a| match a {
        Action::Connect(host, port, udp) => Some((host, port, udp)),
        _ => None,
    };
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(of)
        .collect()
}

#[test]
fn the_connect_view_takes_an_address_and_a_port() {
    // With no device to select, the box has the keys. Letters are text.
    let (mut app, mut rx) = offline(false);
    assert!(app.addressing());
    assert!(text(&app).contains("22009"));
    type_text(&mut app, "bench-1q");
    assert!(app.end.is_none() && app.dialog.is_none());
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "3000");
    press(&mut app, KeyCode::Enter);
    assert_eq!(connects(&mut rx), [("bench-1".into(), 3000, false)]);
    // A held Enter key does not start it again.
    press(&mut app, KeyCode::Enter);
    assert_eq!(connects(&mut rx), []);

    // Each transport has its usual port.
    let (mut app, mut rx) = offline(false);
    type_text(&mut app, "10.0.0.7");
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Char(' '));
    assert!(text(&app).contains("UDP") && text(&app).contains("22011"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(connects(&mut rx), [("10.0.0.7".into(), 22011, true)]);

    // A paste with a port, and new text in place of the last address.
    let (mut app, mut rx) = offline(false);
    app.paste("192.168.1.20:4000\n");
    assert_eq!(app.address.host.text(), "192.168.1.20");
    assert_eq!(app.address.port.text(), "4000");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('i'));
    type_text(&mut app, "10.0.0.8:5000");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        connects(&mut rx),
        [
            ("192.168.1.20".into(), 4000, false),
            ("10.0.0.8".into(), 5000, false)
        ]
    );
}

#[test]
fn an_incorrect_address_sends_nothing() {
    for (host, port, wanted) in [
        ("", "", "Enter an IP address"),
        ("10.0.0.300", "", "The address is not correct"),
        ("10.0.0", "", "The address is not correct"),
        ("10.0.0.1 x", "", "The address is not correct"),
        ("10.0.0.1", "0", "The port must be a number from 1 to 65535"),
        (
            "10.0.0.1",
            "65536",
            "The port must be a number from 1 to 65535",
        ),
        (
            "10.0.0.1",
            "20a",
            "The port must be a number from 1 to 65535",
        ),
    ] {
        let (mut app, mut rx) = offline(false);
        type_text(&mut app, host);
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, port);
        press(&mut app, KeyCode::Enter);
        assert_eq!(connects(&mut rx), [], "{host}:{port}");
        assert!(text(&app).contains(wanted), "{}", text(&app));
    }
}

#[test]
fn the_address_box_and_the_list_give_the_keys_to_each_other() {
    let (mut app, mut rx) = online(false);
    // A start with an address: `D` goes to the list, because it has a device.
    app.address.go(Some(Part::Host));
    press(&mut app, KeyCode::Char('d'));
    assert!(app.view == View::Connect && !app.addressing());
    // Up on the first device, and Down back to it.
    press(&mut app, KeyCode::Up);
    assert!(app.addressing());
    press(&mut app, KeyCode::Down);
    assert!(!app.addressing());
    // Enter on a device puts its address in the box.
    press(&mut app, KeyCode::Enter);
    assert_eq!(connects(&mut rx), [("10.0.0.21".into(), 22009, false)]);
    assert_eq!(app.address.host.text(), "10.0.0.21");
    assert!(app.address.port.text().is_empty());

    // The box starts with the last address and its own port.
    let mut settings = Settings::default();
    settings.recent.push(Recent {
        address: "10.0.0.9:3000".into(),
        udp: true,
        name: None,
        profile: None,
        used: 0.,
    });
    let app = App::new(&Options::default(), vec![], settings, None).unwrap();
    assert!(!app.addressing() && app.udp);
    assert_eq!(app.address.host.text(), "10.0.0.9");
    assert_eq!(app.address.port.text(), "3000");
}

/// The user must see each key that does something, at each size.
#[test]
fn each_key_of_a_view_is_on_the_screen() {
    let mut missing = vec![];
    for view in [
        View::Registers,
        View::Parameters,
        View::System,
        View::Commands,
        View::Plot,
        View::Dashboard,
        View::Stream,
        View::Log,
        View::Connect,
    ] {
        let start = || {
            let (mut app, mut rx) = online(true);
            if view == View::Plot {
                plotted(&mut app);
            }
            if view == View::Stream {
                streamed(&mut app, true);
            }
            app.view = view;
            app.update();
            while rx.try_recv().is_ok() {}
            (app, rx)
        };
        let mut wanted = vec!["R".to_string(), "Tab".into(), "Esc".into(), "F1".into()];
        for c in (' '..='z').filter(|c| !c.is_ascii_uppercase() && *c != '?') {
            let (mut app, mut rx) = start();
            let before = text(&app);
            press(&mut app, KeyCode::Char(c));
            if text(&app) != before || rx.try_recv().is_ok() || app.end.is_some() {
                wanted.push(match c {
                    ' ' => "Space".into(),
                    '+' | '-' => "+-".into(),
                    _ => c.to_ascii_uppercase().to_string(),
                });
            }
        }
        for (width, height) in [(80, 24), (100, 30), (200, 60)] {
            let mut app = start().0;
            resize(&mut app, width, height);
            let screen = text(&app);
            // The tabs, and the lines below the last frame.
            let tabs = screen.lines().nth(1).unwrap();
            let below = screen.rsplit('╯').next().unwrap();
            let shown = format!("{tabs}  {below}").replace('\n', "  ") + " ";
            let absent = wanted.iter().filter(|k| !shown.contains(&format!(" {k} ")));
            let absent: Vec<_> = absent.cloned().collect();
            if !absent.is_empty() {
                missing.push(format!("{view:?} {width}x{height}: {}", absent.join(" ")));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn a_plot_keeps_its_traces_and_asks_for_them_in_each_view() {
    let (mut app, mut rx) = online(false);
    plotted(&mut app);
    let mut wanted = || {
        let sets = std::iter::from_fn(|| rx.try_recv().ok());
        let sets = sets.filter_map(|a| match a {
            Action::Subscriptions(set) => Some(set),
            _ => None,
        });
        sets.last()
    };
    let set = wanted().unwrap();
    assert_eq!(set.len(), 3);
    assert!(set.iter().all(|s| s.3 == 200));
    app.view = View::Commands;
    app.update();
    assert!(wanted().is_none(), "the other view changed the reads");
    // The settings keep them for this Profile only.
    let settings = app.settings.clone();
    let id = app.profile().id.clone();
    assert_eq!(settings.plots[&id][0].traces.len(), 3);
    let options = Options {
        profile: Some("cnc motor controller".into()),
        ..Default::default()
    };
    let again = App::new(&options, vec![], settings, None).unwrap();
    assert_eq!(again.plot(), app.plot());
    // A pause and a different view do not remove the samples.
    let key = (Space::Register, 4);
    assert_eq!(app.session.histories[&key].len(), 325);
    // The ninth trace is refused.
    app.view = View::Parameters;
    for row in 0..6 {
        app.list().selected = row;
        press(&mut app, KeyCode::Char('g'));
    }
    assert_eq!(app.plot().traces.len(), 8);
    assert!(text(&app).contains("more are not possible"));
}

/// R8: a trace that does not agree with the map stops.
#[test]
fn a_trace_of_a_changed_map_needs_a_review() {
    let (mut app, mut rx) = online(false);
    plotted(&mut app);
    app.settings.plots.values_mut().next().unwrap()[0].traces[0]
        .binding
        .name = "OLD_NAME".into();
    let options = Options {
        profile: Some("cnc motor controller".into()),
        ..Default::default()
    };
    while rx.try_recv().is_ok() {}
    let mut app = App::new(&options, vec![], app.settings, None).unwrap();
    let (tx, mut rx) = unbounded_channel();
    app.session.tx = tx;
    app.session.connection = Some(connection(false));
    app.view = View::Plot;
    app.update();
    let Ok(Action::Subscriptions(set)) = rx.try_recv() else {
        panic!("no subscriptions");
    };
    assert_eq!(set.len(), 2);
    assert!(set.iter().all(|s| s.2 != "OLD_NAME"));
    let text = text(&app);
    assert!(
        text.contains("OLD_NAME") && text.contains("Needs review"),
        "{text}"
    );
}

#[test]
fn a_live_plot_changes_only_with_a_new_column_or_value() {
    let (mut app, _rx) = online(false);
    plotted(&mut app);
    press(&mut app, KeyCode::Char(' '));
    assert!(app.plotting.paused.is_none() && text(&app).contains("live"));
    app.drain();
    let start = std::time::Instant::now();
    let (mut pictures, mut turns) = (0, 0);
    while start.elapsed().as_millis() < 1500 {
        pictures += usize::from(app.drain());
        turns += 1;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // 78 columns of 2 dots in 60 s, and one more picture each second.
    assert!(
        // A busy computer has a longer sleep.
        (1..=7).contains(&pictures) && turns > 20,
        "{pictures} of {turns}"
    );
}

#[test]
fn the_range_of_a_plot_needs_two_correct_values() {
    let (mut app, _rx) = online(false);
    plotted(&mut app);
    press(&mut app, KeyCode::Char('y'));
    type_text(&mut app, "100");
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("Type the two values"));
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "50");
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("must be more"));
    type_text(&mut app, "0");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.plot().range, Some([100., 500.]));
    assert!(app.dialog.is_none() && text(&app).contains("Y typed"));
}

#[test]
fn space_reads_the_selected_value() {
    let (mut app, mut rx) = online(false);
    app.update();
    while rx.try_recv().is_ok() {}
    press(&mut app, KeyCode::Char(' '));
    let action = rx.try_recv().map(|a| format!("{a:?}"));
    assert!(
        action.as_ref().is_ok_and(|a| a.contains("Read")),
        "{action:?}"
    );
}

#[test]
fn the_picture_changes_only_for_news() {
    let (mut app, _rx) = online(false);
    app.drain();
    assert!(!app.drain());
    // The heartbeat reads a system register that this view does not show.
    let mut reading = app.seen[&(Space::Register, 0)].clone();
    reading.address = 2;
    reading.value = 0;
    let heartbeat = dshub_core::runtime::Event::SysRegister(reading.clone());
    app.session.app.emit(heartbeat);
    assert!(!app.drain());
    reading.value = 77;
    let news = dshub_core::runtime::Event::Register(reading);
    app.session.app.emit(news);
    assert!(app.drain());
}

#[test]
fn a_profile_file_is_accepted_and_a_wrong_name_is_an_error() {
    let path = std::env::temp_dir().join(format!("dshub-tui-{}.dshub-profile", std::process::id()));
    let mut profile = default_profiles().remove(1);
    profile.name = "From a file".into();
    std::fs::write(&path, profile.export().to_string()).unwrap();
    let start = |name: &str| {
        let options = Options {
            profile: Some(name.into()),
            ..Default::default()
        };
        App::new(&options, vec![], Settings::default(), None)
    };
    let app = start(path.to_str().unwrap()).unwrap();
    assert_eq!(app.profile().name, "From a file");
    let error = start("no such Profile").err().unwrap();
    assert!(error.contains("CNC Motor Controller"), "{error}");
    let _ = std::fs::remove_file(path);
}

// ── The Dashboard view ───────────────────────────────────────────────────────

/// The label of a control, whether it sends with one Enter in DSHub, and
/// whether its command is critical.
fn facts(app: &App, control: usize) -> (String, bool, bool) {
    let sheet = &app.dash.sheet;
    let c = sheet.controls[control];
    let w = &sheet.items[c.item].widget;
    let code = match w.kind {
        WidgetKind::DirectionalControl => Some(w.directions[c.part].command),
        _ => w.command,
    };
    let button = matches!(w.kind, WidgetKind::Button | WidgetKind::DirectionalControl);
    let critical = code.and_then(|c| app.profile().command(c));
    let critical = critical.is_some_and(|c| c.critical);
    let name = format!("{} {}", w.label, c.part);
    (name, button && !w.confirm && !critical, critical)
}
/// Selects a control and scrolls to it.
fn go_to(app: &mut App, control: usize) {
    app.dash.selected = Some(control);
    app.dash.top = app.dash.sheet.controls[control].place.y.saturating_sub(1);
    app.update();
    assert_eq!(app.dash.selected, Some(control));
}
fn reply(app: &mut App) {
    for o in app.session.commands.values_mut() {
        o.status = OutcomeStatus::Confirmed;
    }
}
/// The dashboards of both Profiles, with the number of their controls.
fn all_dashboards() -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let mut app = still(online(true));
    for profile in [0, 1] {
        for d in 0..app.profiles[profile].dashboards.len() {
            app.profile = profile;
            app.dash = Default::default();
            dashboard(&mut app, d);
            out.push((profile, d, app.dash.sheet.controls.len()));
        }
    }
    assert!(out.iter().map(|d| d.2).sum::<usize>() > 50, "{out:?}");
    out
}

#[test]
fn a_dashboard_opens_with_no_selected_control() {
    let (mut app, mut rx) = online(true);
    for _ in 0..2 {
        press(&mut app, KeyCode::Char('6'));
        for _ in 0..3 {
            press(&mut app, KeyCode::Enter);
        }
        assert!(sent(&mut rx).is_empty() && app.dialog.is_none());
        // The selection does not stay for the next visit.
        press(&mut app, KeyCode::Down);
        assert!(app.dash.selected.is_some());
        press(&mut app, KeyCode::Char('1'));
    }
    press(&mut app, KeyCode::Char('6'));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Enter);
    assert!(sent(&mut rx).is_empty() && app.dialog.is_none());
    // A control that is not on the screen is not selected.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.dash.selected, None);
    // The next dashboard starts with no selected control.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('n'));
    assert_eq!((app.dash.dashboard, app.dash.selected), (1, None));
}

/// R1 and `--read-only`, for each control of each dashboard.
#[test]
fn a_dashboard_sends_nothing_without_control() {
    for (profile, d, controls) in all_dashboards() {
        for state in 0..3 {
            let (mut app, mut rx) = online(state == 1);
            match state {
                1 => app.session.read_only = true,
                2 => app.session.connection = None,
                _ => {}
            }
            app.profile = profile;
            dashboard(&mut app, d);
            for i in 0..controls {
                go_to(&mut app, i);
                press(&mut app, KeyCode::Enter);
                press(&mut app, KeyCode::Enter);
                let name = facts(&app, i).0;
                assert!(sent(&mut rx).is_empty() && app.dialog.is_none(), "{name}");
                assert!(!app.session.toasts.is_empty(), "{name}");
            }
        }
    }
}

/// R2 and R4: a held Enter key sends only what DSHub sends with one click,
/// and only one time before the reply.
#[test]
fn a_held_enter_key_sends_only_a_direct_button_one_time() {
    let mut direct = vec![];
    for (profile, d, controls) in all_dashboards() {
        let (mut app, mut rx) = online(true);
        app.profile = profile;
        dashboard(&mut app, d);
        for i in 0..controls {
            app.dialog = None;
            app.session.commands.clear();
            go_to(&mut app, i);
            let (name, one, critical) = facts(&app, i);
            for _ in 0..6 {
                press(&mut app, KeyCode::Enter);
                // A dialog can close with Cancel and open again.
                assert!(!one || app.dialog.is_none(), "{name}");
            }
            let actions = sent(&mut rx);
            assert_eq!(actions.len(), usize::from(one), "{name}: {actions:?}");
            if one {
                direct.push(name.clone());
                reply(&mut app);
                press(&mut app, KeyCode::Enter);
                assert_eq!(sent(&mut rx).len(), 1, "{name}");
            }
            if critical {
                let named = matches!(
                    &app.dialog,
                    Some(Dialog::Command {
                        focus: Focus::Name,
                        ..
                    })
                );
                assert!(named, "{name}");
            }
        }
    }
    let wanted = ["EMERGENCY STOP 0", "Disable all axes 0", "Stop 0"];
    assert!(
        wanted.iter().all(|w| direct.iter().any(|d| d == w)),
        "{direct:?}"
    );
    // Stop, all axes, three axes, spindle, and six directions.
    assert_eq!(direct.len(), 12, "{direct:?}");
}

/// R4: also when the dashboard does not ask.
#[test]
fn a_critical_button_always_needs_the_typed_name() {
    let (mut app, mut rx) = online(true);
    let mut button = Widget::new(WidgetKind::Button);
    (button.label, button.command, button.confirm) = ("Harmless".into(), Some(65002), false);
    app.profiles[1].dashboards[0].widgets = vec![button];
    dashboard(&mut app, 0);
    use_control(&mut app, "Harmless");
    for _ in 0..5 {
        press(&mut app, KeyCode::Enter);
    }
    assert!(sent(&mut rx).is_empty());
    // The dialog shows the real command, not the label.
    assert!(text(&app).contains("Send Reset Firmware (65002) to CNC-01?"));
    type_text(&mut app, "CNC-01");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(sent(&mut rx)[..], [Action::Command(65002, _)]));
}

/// The two directions of a jog pad are one machine.
#[test]
fn a_jog_step_waits_for_the_reply_to_the_last_one() {
    let (mut app, mut rx) = online(true);
    dashboard(&mut app, 0);
    use_control(&mut app, "X+");
    use_control(&mut app, "Y+");
    assert!(matches!(sent(&mut rx)[..], [Action::Command(20, 0)]));
    // A stop does not wait.
    use_control(&mut app, "EMERGENCY STOP");
    assert!(matches!(sent(&mut rx)[..], [Action::Command(14, 0)]));
    reply(&mut app);
    use_control(&mut app, "Y+");
    assert!(matches!(sent(&mut rx)[..], [Action::Command(22, 0)]));
}

#[test]
fn a_profile_from_a_file_asks_before_each_button() {
    let text = default_profiles()[1].export().to_string();
    let file = std::env::temp_dir().join(format!(
        "dshub-tui-asks-{}.dshub-profile",
        std::process::id()
    ));
    std::fs::write(&file, text).unwrap();
    let options = Options {
        profile: Some(file.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut app = App::new(&options, vec![], Settings::default(), None).unwrap();
    std::fs::remove_file(&file).unwrap();
    let (tx, mut rx) = unbounded_channel();
    app.session.tx = tx;
    app.session.connection = Some(connection(true));
    app.session.took_control = true;
    app.drain();
    dashboard(&mut app, 0);
    assert!(app.dash.sheet.controls.len() > 20);
    for i in 0..app.dash.sheet.controls.len() {
        go_to(&mut app, i);
        press(&mut app, KeyCode::Enter);
        assert!(app.dialog.is_some(), "{}", facts(&app, i).0);
        press(&mut app, KeyCode::Esc);
    }
    assert!(sent(&mut rx).is_empty());
}

#[test]
fn a_dashboard_writes_a_value_and_an_option() {
    let (mut app, mut rx) = online(true);
    dashboard(&mut app, 0);
    use_control(&mut app, "Target speed");
    type_text(&mut app, "7500");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        sent(&mut rx)[..],
        [Action::Write(Space::Register, 13, 7500)]
    ));
    // The present option is selected first: Enter sends nothing.
    use_control(&mut app, "Jog step");
    press(&mut app, KeyCode::Enter);
    assert!(sent(&mut rx).is_empty() && app.dialog.is_none());
    use_control(&mut app, "Jog step");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        sent(&mut rx)[..],
        [Action::Write(Space::Register, 14, 500)]
    ));
    // A row of a table.
    dashboard(&mut app, 2);
    use_control(&mut app, "MOTOR_Y_MAX_VEL");
    type_text(&mut app, "123");
    press(&mut app, KeyCode::Enter);
    let actions = sent(&mut rx);
    assert!(
        matches!(actions[..], [Action::Write(Space::Parameter, 1, 123)]),
        "{actions:?}"
    );
    // A button that writes a value.
    app.profile = 0;
    dashboard(&mut app, 0);
    use_control(&mut app, "Write 1 to PLACEHOLDER");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Enter);
    let actions = sent(&mut rx);
    assert!(
        matches!(actions[..], [Action::Write(Space::Register, _, 1)]),
        "{actions:?}"
    );
}

/// A reading from before the last write does not show what the device has.
#[test]
fn an_option_list_waits_until_the_device_shows_the_last_write() {
    let key = (Space::Register, 14);
    let reading = |app: &mut App, value, timestamp| {
        let r = app.session.readings.get_mut(&key).unwrap();
        (r.value, r.timestamp) = (value, timestamp);
        app.drain();
    };
    for status in [
        OutcomeStatus::Sending,
        OutcomeStatus::Confirmed,
        OutcomeStatus::Unknown,
        OutcomeStatus::Refused,
    ] {
        let (mut app, mut rx) = online(true);
        dashboard(&mut app, 0);
        // From 100 to 500, and back to 100 before a new reading.
        use_control(&mut app, "Jog step");
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(sent(&mut rx)[..], [Action::Write(_, 14, 500)]));
        let at = now_ms();
        let mut o = outcome(status);
        o.sent_at = at;
        o.acked_at = (status == OutcomeStatus::Confirmed).then_some(at + 10.);
        app.session.writes.insert(key, o);
        reading(&mut app, 100, at - 100.);
        // A held Enter key changes nothing: no option is selected.
        use_control(&mut app, "Jog step");
        for _ in 0..3 {
            press(&mut app, KeyCode::Enter);
        }
        assert!(sent(&mut rx).is_empty(), "{status:?}");
        assert!(app.dialog.is_some(), "{status:?}: {}", text(&app));
        for _ in 0..5 {
            press(&mut app, KeyCode::Up);
        }
        while !matches!(&app.dialog, Some(Dialog::Options { widget, selected: Some(i), .. })
            if widget.options[*i].value == "100")
        {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        let seen = text(&app);
        assert!(sent(&mut rx).is_empty(), "{status:?}");
        assert!(!seen.contains("The device has this value now"), "{seen}");
        assert!(seen.contains("Wait until the device shows the last write"));
        // The user can send as soon as a new reading shows the other value.
        if status != OutcomeStatus::Sending {
            reading(&mut app, 500, at + 6000.);
            press(&mut app, KeyCode::Enter);
            assert!(matches!(sent(&mut rx)[..], [Action::Write(_, 14, 100)]));
        }
    }
}

/// A list for some bits keeps the other bits, and needs a new reading.
#[test]
fn an_option_for_some_bits_keeps_the_other_bits() {
    let (mut app, mut rx) = online(true);
    let mut list = Widget::new(WidgetKind::Dropdown);
    list.label = "Mode".into();
    list.binding = {
        let parsed = app.profile().parsed(Space::Register);
        let e = parsed.entries.iter().find(|e| e.name == "JOG_DISTANCE");
        Some(Binding::new(Space::Register, e.unwrap()))
    };
    list.bit_mask = 0x0c;
    list.options = (0..4)
        .map(|v| ValueLabel {
            value: v.to_string(),
            label: format!("Mode {v}"),
        })
        .collect();
    app.profiles[1].dashboards[0].widgets = vec![list];
    dashboard(&mut app, 0);
    // 100 is 0b110_0100: the bits of the list have the value 1.
    assert!(text(&app).contains("‹ Mode 1 ›"));
    let choose = |app: &mut App, key| {
        use_control(app, "Mode");
        press(app, key);
        press(app, KeyCode::Enter);
    };
    choose(&mut app, KeyCode::Down);
    assert!(matches!(
        sent(&mut rx)[..],
        [Action::Write(_, 14, 0b110_1000)]
    ));
    // The last write has no reply, and then no new reading.
    for status in [OutcomeStatus::Sending, OutcomeStatus::Confirmed] {
        let mut o = outcome(status);
        o.acked_at = (status == OutcomeStatus::Confirmed).then(|| now_ms() + 1000.);
        app.session.writes.insert((Space::Register, 14), o);
        choose(&mut app, KeyCode::Up);
        assert!(sent(&mut rx).is_empty());
        assert!(text(&app).contains("Wait until the device shows the last write"));
        press(&mut app, KeyCode::Esc);
    }
    app.session
        .readings
        .get_mut(&(Space::Register, 14))
        .unwrap()
        .timestamp = now_ms() + 2000.;
    choose(&mut app, KeyCode::Up);
    assert!(matches!(
        sent(&mut rx)[..],
        [Action::Write(_, 14, 0b110_0000)]
    ));
}

/// R8 for a dashboard.
#[test]
fn a_widget_of_a_changed_map_stops_and_needs_a_review() {
    let (mut app, mut rx) = online(true);
    let map = app.profiles[1]
        .registers_map
        .replace("SPINDLE_SPEED_SETPOINT", "OTHER_SETPOINT");
    let map = map.replace("JOG_DISTANCE", "OTHER_DISTANCE");
    app.profiles[1].registers_map = map;
    dashboard(&mut app, 0);
    let mut asked = None;
    while let Ok(action) = rx.try_recv() {
        if let Action::Subscriptions(set) = action {
            asked = Some(set);
        }
    }
    let asked: Vec<u16> = asked.unwrap().iter().map(|s| s.1).collect();
    assert!(
        asked.contains(&10) && !asked.contains(&13) && !asked.contains(&14),
        "{asked:?}"
    );
    assert!(text(&app).contains("! Needs review: JOG_DISTANCE was at address 14"));
    for label in ["Jog step", "Target speed"] {
        use_control(&mut app, label);
        assert!(app.dialog.is_none() && sent(&mut rx).is_empty());
        let toast = &app.session.toasts.last().unwrap().text;
        assert!(toast.contains("needs review"), "{toast}");
    }
}

#[test]
fn a_dashboard_reads_its_values_only_on_the_screen() {
    let (mut app, mut rx) = online(false);
    let mut last = || {
        let mut wanted = None;
        while let Ok(action) = rx.try_recv() {
            if let Action::Subscriptions(set) = action {
                wanted = Some(set);
            }
        }
        wanted
    };
    last();
    dashboard(&mut app, 1);
    let set = last().unwrap();
    assert!(set.iter().any(|s| s.0 == Space::SysRegister), "{set:?}");
    assert!(set.iter().any(|s| s.2 == "MOTOR_Z_ENCODER" && s.3 == 250));
    app.view = View::Log;
    app.update();
    assert!(last().unwrap().is_empty());
}

/// The arrow keys find each control, and the selected one is on the screen.
#[test]
fn the_arrow_keys_reach_each_control() {
    for (profile, d, controls) in all_dashboards() {
        for (width, height) in [(80, 24), (100, 30), (200, 60)] {
            let mut app = still(online(true));
            app.profile = profile;
            resize(&mut app, width, height);
            dashboard(&mut app, d);
            // The first key can scroll until a control is on the screen.
            let mut presses = 0;
            while app.dash.selected.is_none() && presses < 100 {
                press(&mut app, KeyCode::Down);
                presses += 1;
            }
            let Some(first) = app.dash.selected else {
                assert_eq!(controls, 0);
                continue;
            };
            let (mut found, mut next) = (vec![first], vec![first]);
            while let Some(from) = next.pop() {
                for key in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right] {
                    go_to(&mut app, from);
                    press(&mut app, key);
                    let Some(to) = app.dash.selected else {
                        continue;
                    };
                    // Exactly the selected control has the mark.
                    let marked = picture(&app);
                    let cells = marked.content.iter();
                    let marked = cells.filter(|c| c.modifier.contains(Modifier::REVERSED));
                    // The tab of the view also has it.
                    assert!(marked.count() > 14, "{profile} {d} {to}");
                    if !found.contains(&to) {
                        found.push(to);
                        next.push(to);
                    }
                }
            }
            assert_eq!(found.len(), controls, "{profile} {d} at {width}");
        }
    }
}

/// A Profile from a file can have any dashboard.
#[test]
fn a_strange_dashboard_does_not_stop_the_program() {
    let mut widgets = vec![];
    for (i, kind) in WidgetKind::ALL.into_iter().cycle().take(1500).enumerate() {
        let mut w = Widget::new(kind);
        w.label = ["", "\x1b[2J\x07", "速度速度", BAD][i % 4].into();
        (w.min, w.max, w.time_span) = (5., [5., -1., 1e300][i % 3], [0., -1., 1e300][i % 3]);
        w.position = Some([(i % 7) as f32 * 1e30, i as f32 * -3.]);
        w.height = [-5., 0., 1e30][i % 3];
        widgets.push(w);
    }
    let mut deep = Widget::new(WidgetKind::Label);
    for _ in 0..200 {
        let mut c = Widget::new(WidgetKind::Container);
        c.children = vec![deep];
        deep = c;
    }
    widgets.push(deep);
    let mut app = still(online(true));
    app.profiles[1].dashboards[0].widgets = widgets;
    for (width, height) in [(80, 24), (100, 30), (200, 60), (1, 1)] {
        resize(&mut app, width, height);
        dashboard(&mut app, 0);
        for key in [
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::Down,
            KeyCode::Enter,
            KeyCode::Home,
        ] {
            press(&mut app, key);
            for symbol in picture(&app).content.iter().map(|c| c.symbol()) {
                assert!(!symbol.chars().any(unsafe_char), "{symbol:?}");
            }
        }
    }
    app.profiles[1].dashboards.clear();
    dashboard(&mut app, 0);
    press(&mut app, KeyCode::Char('n'));
    resize(&mut app, 80, 24);
    assert!(text(&app).contains("The Profile has no dashboard"));
}

// ── The Stream view ──────────────────────────────────────────────────────────

fn stream_settings(app: &App) -> Option<receiver::Settings> {
    app.stream.view.settings
}

/// R9: only Enter in the start dialog starts a stream, and not before the
/// channels of the device are known.
#[test]
fn a_stream_starts_only_from_its_dialog() {
    for read_only in [false, true] {
        let (mut app, mut rx) = online(false);
        app.session.read_only = read_only;
        for c in (' '..='~').filter(|c| !matches!(c, 'q' | 'Q')) {
            app.view = View::Stream;
            press(&mut app, KeyCode::Char(c));
            if c.eq_ignore_ascii_case(&'s') {
                // The dialog is open. A key other than Enter starts nothing.
                assert!(matches!(app.dialog, Some(Dialog::Stream(_))));
                for code in [
                    KeyCode::Char('s'),
                    KeyCode::Char(' '),
                    KeyCode::Tab,
                    KeyCode::Down,
                    KeyCode::Right,
                ] {
                    press(&mut app, code);
                }
                // The device did not give its channels.
                press(&mut app, KeyCode::Enter);
                assert!(matches!(app.dialog, Some(Dialog::Stream(_))));
            }
            app.dialog = None;
            app.end = None;
        }
        assert!(!app.stream.has_socket() && !app.stream.active());
        // No Control is necessary, and nothing goes to the registers.
        assert!(sent(&mut rx).is_empty());
    }
}

#[test]
fn the_start_dialog_refuses_a_wrong_value() {
    let (mut app, _rx) = online(false);
    start_dialog(&mut app);
    // N, Lease and Memory.
    for (row, wrong, right) in [(3, "0", "4"), (4, "100", "1000"), (5, "99999999999", "20")] {
        let Some(Dialog::Stream(start)) = &mut app.dialog else {
            panic!("no dialog");
        };
        start.row = crate::stream::Row::ALL[row];
        start.field().unwrap().clear();
        type_text(&mut app, wrong);
        press(&mut app, KeyCode::Enter);
        assert!(text(&app).contains("type a number from"), "{}", text(&app));
        let Some(Dialog::Stream(start)) = &mut app.dialog else {
            panic!("the dialog is closed");
        };
        start.field().unwrap().clear();
        type_text(&mut app, right);
    }
    // No channel.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("Select one channel or more"));
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none());
    let s = &app.settings.stream;
    assert_eq!(
        (s.decimation, s.lease_ms, s.raw_seconds, s.skip),
        (4, 1000, 20., 0)
    );
}

/// The description of one device must not start a stream of another one.
#[test]
fn a_changed_address_needs_the_channels_again() {
    let (mut app, _rx) = online(false);
    start_dialog(&mut app);
    assert!(text(&app).contains("Enter starts the stream"));
    type_text(&mut app, "10.0.0.99");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.dialog, Some(Dialog::Stream(_))));
    assert!(text(&app).contains("The device sends its channels"));
    app.stream.view.problem = Some(Problem::NoAnswer);
    assert!(text(&app).contains("The device did not answer"));
    let Some(Dialog::Stream(start)) = &mut app.dialog else {
        panic!("no dialog");
    };
    start.address.clear();
    type_text(&mut app, "no address");
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("is not an IP address"));
}

#[test]
fn a_loss_makes_a_break_in_the_curve() {
    let (mut app, _rx) = online(false);
    streamed(&mut app, true);
    let p = app.stream.picture.as_ref().unwrap();
    assert_eq!(p.breaks.len(), 2);
    let note = p.note.as_ref().unwrap();
    assert!(
        note.contains("2 losses") && note.contains("60 lost packets"),
        "{note}"
    );
    for (from, to) in &p.breaks {
        // Dots in the middle of the loss have no data, and the curve does not
        // go across it.
        let (a, b) = ((from + 1) * p.dots / p.cells, to * p.dots / p.cells);
        assert!(b > a, "the loss is too short for this test");
        for t in p.groups.iter().flat_map(|g| &g.traces) {
            let inside = t.line.iter().find(|c| (a as i64..b as i64).contains(&c.at));
            assert!(inside.is_none(), "{a}..{b}: {inside:?}");
            let next = t.line.iter().find(|c| c.at >= b as i64).unwrap();
            assert!(!next.joined, "{} goes across a loss", t.name);
        }
        for lane in &p.lanes {
            assert!(lane.cells[from + 1..*to].iter().all(|m| *m == Mark::Empty));
        }
    }
    let joined = |app: &App| {
        let p = app.stream.picture.as_ref().unwrap();
        let line = &p.groups[0].traces[0].line;
        line.iter().skip(1).filter(|c| !c.joined).count()
    };
    assert_eq!(joined(&app), 2);
    let (mut app, _rx) = online(false);
    streamed(&mut app, false);
    assert_eq!(joined(&app), 0);
    assert!(app.stream.picture.as_ref().unwrap().note.is_none());
}

/// Each column has the lowest and the highest sample, also in a long window.
#[test]
fn a_column_of_the_stream_loses_no_peak() {
    let (mut app, _rx) = online(false);
    streamed(&mut app, false);
    for span in dshub_core::stream_view::WINDOWS.map(|w| w.0) {
        app.settings.stream.span = span;
        app.update();
        let p = app.stream.picture.as_ref().unwrap();
        let line = &p.groups[0].traces[0].line;
        let shown = line.iter().filter(|c| (0..p.dots as i64).contains(&c.at));
        let (low, high) = shown.fold((f64::MAX, f64::MIN), |(l, h), c| {
            (l.min(c.low), h.max(c.high))
        });
        // The curve is a sine of 40 Hz with 5 V.
        if span >= 0.1 {
            assert!(
                (low + 5.).abs() < 0.001 && (high - 5.).abs() < 0.001,
                "{span}: {low} {high}"
            );
        }
        let gaps = line
            .windows(2)
            .filter(|w| w[1].at - w[0].at > 1 && span > 0.1);
        assert_eq!(gaps.count(), 0, "{span}");
    }
}

#[test]
fn the_keys_of_the_stream_move_the_time_and_not_the_stream() {
    let (mut app, _rx) = online(false);
    streamed(&mut app, false);
    let end = |app: &App| app.stream.picture.as_ref().unwrap().to;
    let live = end(&app);
    press(&mut app, KeyCode::Char(' '));
    assert!(text(&app).contains("Paused"));
    press(&mut app, KeyCode::Left);
    assert!((live - end(&app) - 0.01).abs() < 0.002);
    for _ in 0..100 {
        press(&mut app, KeyCode::Left);
    }
    assert_eq!(end(&app), 0.);
    for _ in 0..100 {
        press(&mut app, KeyCode::Right);
    }
    assert!((end(&app) - 0.2).abs() < 1e-9);
    press(&mut app, KeyCode::End);
    assert!(app.stream.paused.is_none());
    for _ in 0..100 {
        press(&mut app, KeyCode::Down);
    }
    let top = app.stream.top;
    press(&mut app, KeyCode::Up);
    assert!(top > 0 && app.stream.top == top - 1);
    assert_eq!(app.stream.view.state, State::Streaming);
    let before = stream_settings(&app);
    press(&mut app, KeyCode::Char('8'));
    assert!(text(&app).contains("● Stream"));
    assert_eq!(stream_settings(&app), before);
}

#[test]
fn the_end_of_the_program_asks_during_a_stream_recording() {
    let (mut app, _rx) = online(false);
    streamed(&mut app, false);
    let progress = |outcome| Progress {
        outcome,
        ..Default::default()
    };
    app.stream.recording = Some((progress(Outcome::Running), Duration::ZERO));
    press(&mut app, KeyCode::Char('q'));
    assert!(app.end.is_none() && matches!(app.dialog, Some(Dialog::Quit)));
    app.dialog = None;
    app.stream.recording = Some((progress(Outcome::Done), Duration::ZERO));
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(app.end, Some(End::User));
}

/// A Linux console has no check mark, cross or rounded corner. It shows the
/// same sign for all of them.
#[test]
fn a_plain_terminal_gets_only_plain_characters() {
    for (name, mut app) in scenes() {
        app.ascii = true;
        for (width, height) in [(80, 24), (200, 60)] {
            resize(&mut app, width, height);
            let seen = text(&app);
            // The console fonts have the letters of Western Europe, but not ×.
            let bad: String = seen.chars().filter(|&c| c > '\u{ff}' || c == '×').collect();
            assert!(bad.is_empty(), "{name}: {bad}\n{seen}");
        }
    }
}

fn two_networks() -> Vec<Network> {
    let mask = [255, 255, 255, 0].into();
    [("eth0", [10, 0, 0, 7]), ("wlan0", [192, 168, 1, 20])]
        .map(|(name, ip)| Network::new(name, ip.into(), mask).unwrap())
        .into()
}

/// A scan of each address needs a scan with no reply, and then Enter in the
/// dialog that shows the risk.
#[test]
fn only_the_dialog_starts_a_scan_of_each_address() {
    let (mut app, mut rx) = offline(false);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('a'));
    assert!(app.dialog.is_none(), "no scan before");
    app.session.unanswered = Some(vec![]);
    assert!(text(&app).contains("A firewall on this computer"));
    assert!(!text(&app).contains("A queries all addresses"));
    press(&mut app, KeyCode::Char('a'));
    assert!(app.dialog.is_none(), "no network of the correct size");

    app.session.unanswered = Some(two_networks());
    assert!(text(&app).contains("A queries all addresses"));
    press(&mut app, KeyCode::Char('a'));
    let shown = text(&app);
    for part in ["254 addresses", "eth0 10.0.0.0/24", "the administrator can"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Esc);
    assert!(rx.try_recv().is_err(), "Esc sends nothing");
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    let sent = rx.try_recv();
    assert!(
        matches!(&sent, Ok(Action::ScanNetwork(n, 22011)) if *n == two_networks()[1]),
        "{sent:?}"
    );
    assert!(app.dialog.is_none() && app.session.scanning);
    assert!(app.session.unanswered.is_none());
}

/// The dialog changes the ports of the scan, the connection and the stream.
#[test]
fn the_user_can_change_the_default_ports() {
    let (mut app, mut rx) = offline(false);
    press(&mut app, KeyCode::Esc);
    let change = |app: &mut App, ports: [&str; 3]| {
        press(app, KeyCode::Char('o'));
        for port in ports {
            app.dialog.as_mut().unwrap().field().unwrap().clear();
            type_text(app, port);
            press(app, KeyCode::Down);
        }
        press(app, KeyCode::Enter);
    };
    change(&mut app, ["0", "2011", "2012"]);
    assert!(text(&app).contains("Type a port from 1 to 65535"));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.session.ports, Ports::default(), "Esc changes nothing");

    change(&mut app, ["2009", "2011", "2012"]);
    assert!(app.dialog.is_none());
    assert_eq!(app.settings.ports, app.session.ports);
    press(&mut app, KeyCode::Char('s'));
    assert!(matches!(rx.try_recv(), Ok(Action::Scan(2011))));
    app.connect_to("10.0.0.5", false);
    let sent = std::iter::from_fn(|| rx.try_recv().ok()).last();
    assert!(matches!(sent, Some(Action::Connect(_, 2009, false))));
    app.session.connection = Some(connection(false));
    let start = Start::new(&app.settings.stream);
    assert_eq!(app.stream_address(&start).unwrap().port(), 2012);

    // Empty fields give the ports of the library.
    app.session.connection = None;
    change(&mut app, ["", "", ""]);
    assert_eq!(app.session.ports, Ports::default());
}

/// The box shows and uses the ports from the settings. A default port in it
/// is not a port that the user typed.
#[test]
fn the_address_box_uses_the_ports_of_the_settings() {
    let own = Ports {
        tcp: 3009,
        udp: 3011,
        stream: 3012,
    };
    let recent = |address: &str| Recent {
        address: address.into(),
        udp: false,
        name: None,
        profile: None,
        used: 0.,
    };
    let start = |address: &str| {
        let settings = Settings {
            ports: own,
            recent: vec![recent(address)],
            ..Settings::default()
        };
        let mut app = App::new(&Options::default(), vec![], settings, None).unwrap();
        let (tx, rx) = unbounded_channel();
        app.session.tx = tx;
        app.view = View::Connect;
        (app, rx)
    };
    let connect = |app: &mut App| {
        press(app, KeyCode::Char('i'));
        press(app, KeyCode::Enter);
    };
    // The default port of the settings is not a port of the address.
    let (mut app, mut rx) = start("10.0.0.9:3009");
    assert_eq!(app.address.port.text(), "");
    assert!(box_line(&app).contains(" 3009 "), "{}", text(&app));
    connect(&mut app);
    assert_eq!(connects(&mut rx), [("10.0.0.9".into(), 3009, false)]);

    // The user changes the default ports: the box after a connection, and the
    // box with a transport that changed.
    let changed = Ports {
        tcp: 4009,
        udp: 4011,
        stream: 4012,
    };
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('o'));
    for port in ["4009", "4011", "4012"] {
        app.dialog.as_mut().unwrap().field().unwrap().clear();
        type_text(&mut app, port);
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.session.ports, changed);
    assert_eq!(app.address.host.text(), "10.0.0.9");
    assert!(box_line(&app).contains(" 4009 "), "{}", text(&app));
    press(&mut app, KeyCode::Char('t'));
    assert!(box_line(&app).contains(" 4011 "), "{}", text(&app));
    connect(&mut app);
    assert_eq!(connects(&mut rx), [("10.0.0.9".into(), 4011, true)]);

    // An address with a different port keeps it.
    let (mut app, mut rx) = start("10.0.0.9:5000");
    app.session.ports = changed;
    assert!(box_line(&app).contains(" 5000 "), "{}", text(&app));
    connect(&mut app);
    assert_eq!(connects(&mut rx), [("10.0.0.9".into(), 5000, false)]);

    // An address that is not complete has no port of a device.
    let (mut app, _rx) = start("10.0.0.9:3009");
    app.address.set("", None);
    assert!(box_line(&app).contains(" 3009 "), "{}", text(&app));
}
/// The line of the address box.
fn box_line(app: &App) -> String {
    let screen = text(app);
    let line = screen.lines().find(|l| l.contains("IP address"));
    line.unwrap().to_string()
}
