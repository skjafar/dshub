//! `dshub-tui`: DSHub in a terminal.
mod address;
mod app;
mod args;
mod dash;
mod dialog;
// Windows reads the keys with crossterm, so only the tests use the parser.
#[cfg_attr(not(unix), allow(dead_code))]
mod input;
mod plot;
mod settings;
mod stream;
mod terminal;
#[cfg(test)]
mod tests;
mod text;
mod views;

use app::{App, End};
use args::{Options, Parsed};
use dshub_core::{diagnostics, profile_store::ProfileStore};
use input::Input;
use ratatui::{buffer::Buffer, layout::Rect};
use std::{
    io::IsTerminal,
    panic::AssertUnwindSafe,
    process::ExitCode,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

const LOG: &str = "dshub-tui.log";

/// Everything that wakes the main loop.
enum Message {
    /// The backend has events.
    Data,
    Input(Input),
    /// The terminal took a part of the picture.
    Written,
    Resize,
    End(End),
}

fn main() -> ExitCode {
    let options = match args::parse(std::env::args().skip(1)) {
        // The font of a Linux console has at most 512 characters.
        Ok(Parsed::Run(options)) => Options {
            ascii: options.ascii || std::env::var_os("TERM").is_some_and(|t| t == "linux"),
            ..options
        },
        Ok(Parsed::Help) => {
            println!("{}", args::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("dshub-tui {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("dshub-tui: {e}\nUse --help to see the options.");
            return ExitCode::from(2);
        }
    };
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("dshub-tui needs a terminal. With ssh, use the option -t.");
        return ExitCode::from(2);
    }
    diagnostics::init_file_only(LOG);
    match run(&options) {
        Ok(End::User) => ExitCode::SUCCESS,
        Ok(End::Signal(_)) => ExitCode::FAILURE,
        Ok(End::Fault) => ExitCode::from(101),
        Err(e) => {
            eprintln!("dshub-tui: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The last words, in the normal terminal.
fn farewell(end: &End) -> String {
    match end {
        End::User => String::new(),
        End::Signal(name) => format!("dshub-tui ended: {name}\n"),
        End::Fault => {
            let place = diagnostics::log_dir().map(|d| d.display().to_string());
            let place = place.unwrap_or_else(|| "the log folder".into());
            format!("dshub-tui had an internal error and ended. The report is in {place}\n")
        }
    }
}

fn run(options: &Options) -> Result<End, String> {
    let path = settings::Settings::path();
    let (settings, problem) = path
        .as_deref()
        .map(settings::Settings::load)
        .unwrap_or_default();
    let loaded = ProfileStore::open().map(|store| store.read(&[]));
    let (profiles, unreadable) = loaded.map_or((vec![], vec![]), |l| (l.profiles, l.problems));
    let mut app = App::new(options, profiles, settings, path)?;
    for text in problem.into_iter().chain(unreadable) {
        app.session.toast(dshub_core::model::Role::Warn, text);
    }

    let (tx, rx) = mpsc::channel();
    let end = tx.clone();
    install_panic_hook(tx.clone());
    let t = tx.clone();
    app.set_notifier(move || {
        let _ = t.send(Message::Data);
    });
    watch_signals(&app, tx.clone());
    terminal::start().map_err(|e| format!("The terminal cannot start: {e}"))?;
    let (written, lost) = (tx.clone(), tx.clone());
    let screen = terminal::Screen::new(
        area(),
        move || {
            let _ = written.send(Message::Written);
        },
        move || {
            let _ = lost.send(Message::End(End::Signal("the terminal is gone")));
        },
    );
    let keys = tx.clone();
    let reader = std::thread::Builder::new()
        .name("keys".into())
        .spawn(move || {
            input::read(
                |input| keys.send(Message::Input(input)).is_ok(),
                || {
                    let _ = end.send(Message::End(End::Signal("the terminal is gone")));
                },
            )
        });
    let (mut screen, _reader) = match (screen, reader) {
        (Ok(screen), Ok(reader)) => (screen, reader),
        (Err(e), _) | (_, Err(e)) => {
            terminal::restore();
            return Err(e.to_string());
        }
    };
    match &options.address {
        Some(address) => {
            app.connect_to(address, options.udp);
            app.view = app::View::Registers;
        }
        None => app.session.scan(),
    }
    let theme = views::Theme::from_env();
    // A fault in a view must not leave a recording incomplete.
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        work(&mut app, &mut screen, &rx, options.fps, theme)
    }));
    let end = result.unwrap_or(End::Fault);
    // The recording and the device come first: the terminal can be gone.
    app.close();
    log::info!("End: {end:?}");
    if matches!(end, End::User) {
        settle(&mut screen, &rx);
    }
    restore_in_time(farewell(&end));
    Ok(end)
}

/// The main loop: events, then the state, then the picture.
fn work(
    app: &mut App,
    screen: &mut terminal::Screen,
    rx: &mpsc::Receiver<Message>,
    fps: u32,
    theme: views::Theme,
) -> End {
    let gap = Duration::from_secs_f64(1. / fps as f64);
    let mut last = Instant::now();
    let (mut data, mut fresh) = (true, true);
    let draw = |app: &App, screen: &terminal::Screen| {
        let mut picture = Buffer::empty(screen.area());
        views::draw(app, theme, &mut picture);
        picture
    };
    // The picture before the first key that has no reaction yet.
    let mut before_key: Option<Buffer> = None;
    app.area = screen.area();
    app.update();
    loop {
        // The reaction to a key comes before new data, and alone.
        if !screen.writing() {
            if let Some(before) = before_key.take() {
                screen.reaction(&before, draw(app, screen));
                screen.send();
            }
        }
        // New data, at most `fps` times each second. A terminal that does not
        // read must not stop this: a recording needs each reading.
        let due = last + gap;
        if data && Instant::now() >= due {
            data = false;
            last = Instant::now();
            fresh |= app.drain();
        }
        if fresh && !screen.writing() && screen.complete() {
            screen.picture(draw(app, screen));
            fresh = false;
        }
        if let Some(end) = app.end.take() {
            return end;
        }
        screen.send();
        let now = Instant::now();
        let mut until: Option<Instant> = screen.next();
        let mut earlier = |time: Instant| until = Some(until.map_or(time, |u| u.min(time)));
        if data {
            earlier(due);
        } else if let Some(wake) = app.wake().filter(|_| !screen.writing()) {
            earlier(now + wake);
        }
        let message = match until {
            Some(time) => match rx.recv_timeout(time.saturating_duration_since(now)) {
                Ok(m) => Some(m),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // A message or an outcome became old.
                    data |= app.wake().is_some();
                    None
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return End::Fault,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return End::Fault,
            },
        };
        for message in message.into_iter().chain(rx.try_iter()) {
            match message {
                Message::Data => data = true,
                Message::Input(Input::Key(k)) => {
                    before_key.get_or_insert_with(|| draw(app, screen));
                    app.key(k);
                }
                Message::Input(Input::Paste(text)) => {
                    before_key.get_or_insert_with(|| draw(app, screen));
                    app.paste(&text);
                }
                Message::Input(Input::Reply) => screen.reply(),
                Message::Written => screen.written(),
                Message::Resize => {
                    screen.resize(area());
                    app.area = screen.area();
                    app.update();
                    fresh = true;
                }
                Message::End(end) => return end,
            }
            if let Some(end) = app.end.take() {
                return end;
            }
        }
    }
}

fn area() -> Rect {
    let (width, height) = ratatui::crossterm::terminal::size().unwrap_or(app::SMALLEST);
    // Some serial consoles give 0.
    let (width, height) = match (width, height) {
        (0, _) | (_, 0) => app::SMALLEST,
        size => size,
    };
    Rect::new(0, 0, width, height)
}

/// Waits for the replies of the terminal, so that they do not go to the shell.
fn settle(screen: &mut terminal::Screen, rx: &mpsc::Receiver<Message>) {
    let end = Instant::now() + Duration::from_millis(1000);
    while screen.waits_for_replies() || screen.writing() {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Message::Input(Input::Reply)) => screen.reply(),
            Ok(Message::Written) => screen.written(),
            Ok(Message::End(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

/// Makes the terminal normal and shows `text`. A terminal that does not read
/// cannot stop the end of the program.
fn restore_in_time(text: String) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        terminal::restore();
        eprint!("{text}");
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_secs(1));
}

/// A panic writes a report. On the main thread the terminal becomes normal at
/// once; on another thread the main loop ends the program.
fn install_panic_hook(tx: mpsc::Sender<Message>) {
    let main = std::thread::current().id();
    // The report also goes to stderr, and that would destroy the picture.
    let report = std::panic::take_hook();
    let tx = Arc::new(Mutex::new(tx));
    std::panic::set_hook(Box::new(move |info| {
        let main = std::thread::current().id() == main;
        if main {
            terminal::restore();
        }
        report(info);
        // Only now, or the program can end before the report is complete.
        if let Some(tx) = tx.lock().ok().filter(|_| !main) {
            let _ = tx.send(Message::End(End::Fault));
        }
    }));
}

#[cfg(unix)]
fn watch_signals(app: &App, tx: mpsc::Sender<Message>) {
    use tokio::signal::unix::{signal, SignalKind};
    let watch = |kind: SignalKind, message: fn() -> Message| {
        let tx = tx.clone();
        app.session._runtime.spawn(async move {
            let Ok(mut signal) = signal(kind) else {
                return;
            };
            while signal.recv().await.is_some() {
                if tx.send(message()).is_err() {
                    return;
                }
            }
        });
    };
    watch(SignalKind::window_change(), || Message::Resize);
    watch(SignalKind::terminate(), || {
        Message::End(End::Signal("SIGTERM"))
    });
    watch(SignalKind::hangup(), || {
        Message::End(End::Signal("the terminal is gone"))
    });
    watch(SignalKind::interrupt(), || {
        Message::End(End::Signal("SIGINT"))
    });
}
/// Windows ends the program when the handler of a closed window returns, or
/// after approximately 5 s. The handler of tokio does not return, so the normal
/// end of the program has this time.
///
/// Windows has no signal for a new size, so a task compares the size.
#[cfg(windows)]
fn watch_signals(app: &App, tx: mpsc::Sender<Message>) {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    macro_rules! watch {
        ($signal:expr, $name:literal) => {
            match $signal {
                Ok(mut signal) => {
                    let tx = tx.clone();
                    app.session._runtime.spawn(async move {
                        if signal.recv().await.is_some() {
                            let _ = tx.send(Message::End(End::Signal($name)));
                            // A dropped receiver gives the next event to the
                            // standard handler, which ends the program.
                            std::future::pending::<()>().await;
                        }
                    });
                }
                Err(e) => log::warn!("No signal for \"{}\": {e}", $name),
            }
        };
    }
    watch!(ctrl_close(), "the window closed");
    watch!(ctrl_break(), "Ctrl+Break");
    // The key Ctrl+C is an input. This signal comes from another program.
    watch!(ctrl_c(), "Ctrl+C");
    // Windows sends these two only to some programs.
    watch!(ctrl_logoff(), "the user logs off");
    watch!(ctrl_shutdown(), "Windows stops");
    app.session._runtime.spawn(async move {
        let mut old = area();
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let new = area();
            if new != old && tx.send(Message::Resize).is_err() {
                return;
            }
            old = new;
        }
    });
}
