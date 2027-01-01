//! Opt-in native smoke fixture. Uses the real emulator, never simulated readings.
use super::*;
impl Desktop {
    pub fn configure_smoke(&mut self, scene: &str) {
        println!("SMOKE_SCENE:{scene}");
        self.saved = Saved::default();
        self.saved.active = "cnc_motor_controller".into();
        self.active_profile = self.saved.active.clone();
        self.saved.preferences.poll_ms = 100;
        let kind = match scene {
            "dashboard" | "cnc" | "cnc-edit" => PaneKind::Dashboard,
            "parameters" => PaneKind::Parameters,
            "system" => PaneKind::System,
            "commands" => PaneKind::Commands,
            "inspector" => PaneKind::Inspector,
            "log" => PaneKind::Log,
            "plot" | "redraw" => PaneKind::Plot,
            "editor" => PaneKind::MapEditor,
            "stream" => PaneKind::Stream,
            _ => PaneKind::Registers,
        };
        let mut pane = Pane::new(kind);
        pane.auto = true;
        pane.editing = scene == "cnc-edit";
        let profile = &mut self.saved.profiles[1];
        if scene == "cnc-edit" {
            // Built-in dashboards are read-only; edit a copy.
            let copy = profile.dashboards[0].duplicate();
            profile.dashboards.push(copy);
            pane.dashboard = profile.dashboards.len() - 1;
        }
        for kind in WidgetKind::ALL
            .into_iter()
            .filter(|_| !matches!(scene, "cnc" | "cnc-edit"))
        {
            let writable = matches!(
                kind,
                WidgetKind::ValueWrite | WidgetKind::Button | WidgetKind::Dropdown
            );
            let entry = profile.entries(Space::Register)[if writable { 10 } else { 0 }].clone();
            let mut widget = Widget::new(kind);
            widget.binding = Some(Binding::new(Space::Register, &entry));
            widget.width = 300.;
            widget.height = 130.;
            widget.rows.push(Binding::new(Space::Register, &entry));
            widget.directions.push(DirectionTarget {
                direction: "up".into(),
                command: 20,
                label: "Jog X +".into(),
            });
            widget.options.push(ValueLabel {
                value: "0".into(),
                label: "Zero".into(),
            });
            if kind == WidgetKind::Container {
                let mut child = Widget::new(WidgetKind::ValueRead);
                child.binding = widget.binding.clone();
                widget.children.push(child);
            }
            profile.dashboards[0].widgets.push(widget);
        }
        let entry = profile.entries(Space::Register)[0].clone();
        self.session.selection = Some((Space::Register, entry.clone()));
        // DSHUB_SMOKE_SERIES (comma-separated register indices) picks the traces.
        let series: Vec<usize> = std::env::var("DSHUB_SMOKE_SERIES")
            .ok()
            .map(|v| v.split(',').filter_map(|i| i.trim().parse().ok()).collect())
            .unwrap_or_else(|| vec![0]);
        for index in series {
            if let Some(entry) = profile.entries(Space::Register).get(index) {
                self.saved.series.push(PlotSeries {
                    id: unique_id(),
                    binding: Binding::new(Space::Register, entry),
                    enabled: true,
                });
            }
        }
        if kind == PaneKind::Plot {
            pane.plot_series = self.saved.series.iter().map(|s| s.id.clone()).collect();
        }
        self.saved.preferences.dark = scene != "light";
        self.saved.dock = if matches!(scene, "workspace" | "light") {
            default_dock()
        } else {
            DockState::new(vec![pane])
        };
        if matches!(scene, "workspace" | "light") {
            let ids: Vec<String> = self.saved.series.iter().map(|s| s.id.clone()).collect();
            for (_, tab) in self.saved.dock.iter_all_tabs_mut() {
                tab.auto = true;
                if tab.kind == PaneKind::Plot {
                    tab.plot_series = ids.clone();
                }
            }
        }
        if scene == "redraw" {
            // A main Plot and a daughter Plot of the same traces, sampled at
            // 20 Hz, with a one-hour window.
            self.saved.preferences.plot_poll_ms = 50;
            self.saved.preferences.time_span = 3600.;
            // DSHUB_SMOKE_DAUGHTERS sets the number of daughter windows.
            let count: usize = std::env::var("DSHUB_SMOKE_DAUGHTERS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            let ids: Vec<String> = self.saved.series.iter().map(|s| s.id.clone()).collect();
            for n in 1..=count {
                let mut daughter = Pane::new(PaneKind::Plot);
                daughter.auto = true;
                daughter.plot_series = ids.clone();
                self.saved.windows.push(NativeWindow {
                    id: format!("redraw-daughter-{n}"),
                    title: format!("Redraw Plot {n}"),
                    dock: DockState::new(vec![daughter]),
                    position: None,
                    size: [900., 600.],
                });
            }
        }
        if scene == "native-window" {
            self.saved.windows.push(NativeWindow {
                id: "smoke-daughter".into(),
                title: "Native Monitor".into(),
                dock: DockState::new(vec![Pane::new(PaneKind::Overview)]),
                position: None,
                size: [1000., 700.],
            });
        }
        self.profiles_open = scene == "profiles";
        self.settings_open = scene == "preferences";
        self.guide_open = scene == "guide";
        if scene == "review" {
            profile.registers_map = format!("uint32_t INSERTED;\n{}", profile.registers_map);
            self.review_open = true;
        }
        if scene == "stream" {
            // The test device `examples/stream_device.rs`, not the emulator.
            // DSHUB_SMOKE_STREAM has its port, the time window in seconds,
            // "light" for the light theme, and a layout: "hidden" has the
            // pane behind another tab. "poll" has the pane in a daughter
            // window and a Plot of the emulator in the main window, and
            // "poll-only" is the same with no stream. "record" and "record-csv"
            // record the stream, and "poll-record" is "poll" with a recording.
            let text = std::env::var("DSHUB_SMOKE_STREAM").unwrap_or_default();
            let mut parts = text.split(' ');
            let port = parts.next().and_then(|v| v.parse().ok()).unwrap_or(22012);
            let span = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1.);
            self.saved.preferences.dark = parts.next() != Some("light");
            let names = include_str!("../../docs/specs/scripts/sce-cc-flags.json");
            self.saved.profiles[1].stream_flags =
                stream_pane::read_flags(names).expect("the names of the flags");
            for (_, pane) in self.saved.dock.iter_all_tabs_mut() {
                pane.stream.address = format!("127.0.0.1:{port}");
                pane.stream.span = span;
            }
            let layout = parts.next().unwrap_or_default();
            if layout != "poll-only" {
                self.session.stream.smoke(port);
            }
            match layout {
                "record" | "poll-record" => self.session.stream.smoke_record(false),
                "record-csv" => self.session.stream.smoke_record(true),
                _ => {}
            }
            if layout == "hidden" {
                self.saved
                    .dock
                    .push_to_focused_leaf(Pane::new(PaneKind::Log));
            }
            // "split" has a Registers pane below the Stream pane, and
            // "split-poll" also polls it from the emulator.
            if layout.starts_with("split") {
                let mut registers = Pane::new(PaneKind::Registers);
                registers.auto = true;
                registers.interval = 50;
                self.saved.dock.main_surface_mut().split_below(
                    egui_dock::NodeIndex::root(),
                    0.85,
                    vec![registers],
                );
            }
            if layout == "split" || !layout.contains("poll") {
                return;
            }
            if layout == "split-poll" {
                self.session.send(Action::Connect(
                    "127.0.0.1".into(),
                    crate::types::Ports::default().tcp,
                    false,
                ));
                return;
            }
            self.saved.preferences.plot_poll_ms = 50;
            self.saved.preferences.time_span = 60.;
            let mut plot = Pane::new(PaneKind::Plot);
            plot.auto = true;
            plot.plot_series = self.saved.series.iter().map(|s| s.id.clone()).collect();
            let dock = std::mem::replace(&mut self.saved.dock, DockState::new(vec![plot]));
            self.saved.windows.push(NativeWindow {
                id: "stream-daughter".into(),
                title: "Stream".into(),
                dock,
                position: None,
                size: [950., 800.],
            });
        }
        self.session.send(Action::Connect(
            "127.0.0.1".into(),
            crate::types::Ports::default().tcp,
            false,
        ));
        self.session.send(Action::Control);
    }
}

/// Test switches of the redraw scene. `DSHUB_FRAME_LOG` names a file that gets
/// one line for each pass of each window. `DSHUB_HISTORY_DUMP` names a file
/// that gets the Plot histories, written again each second.
pub mod probe {
    use super::*;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    struct Log {
        start: Instant,
        out: Option<Mutex<std::io::BufWriter<std::fs::File>>>,
        dump: Option<std::path::PathBuf>,
        dumped: Mutex<f64>,
    }
    fn log() -> &'static Log {
        static LOG: OnceLock<Log> = OnceLock::new();
        LOG.get_or_init(|| Log {
            start: Instant::now(),
            out: std::env::var_os("DSHUB_FRAME_LOG").and_then(|path| {
                let mut file = std::io::BufWriter::new(std::fs::File::create(path).ok()?);
                writeln!(file, "t_ms,window,pass_ms,drained,newest_s").ok()?;
                Some(Mutex::new(file))
            }),
            dump: std::env::var_os("DSHUB_HISTORY_DUMP").map(Into::into),
            dumped: Mutex::new(0.),
        })
    }
    /// The time now, for the pass time of a window.
    pub fn now() -> Instant {
        log();
        Instant::now()
    }
    /// The newest sample time (s) that the Plots of `dock` show.
    pub fn newest(session: &Session, series: &[PlotSeries], dock: &DockState<Pane>) -> f64 {
        dock.iter_all_tabs()
            .filter(|(_, p)| p.kind == PaneKind::Plot)
            .flat_map(|(_, p)| p.plot_series.iter())
            .filter_map(|id| series.iter().find(|s| &s.id == id))
            .filter_map(|s| {
                session
                    .histories
                    .get(&(s.binding.space, s.binding.address))
                    .and_then(|h| h.back())
                    .map(|p| p[0])
            })
            .fold(0., f64::max)
    }
    /// Records one pass of `window`.
    pub fn frame(window: &str, started: Instant, drained: usize, newest: f64) {
        let log = log();
        let Some(out) = &log.out else {
            return;
        };
        // Wall-clock time, so that the test script can compare it with its own events.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0., |d| d.as_secs_f64() * 1000.);
        let ms = started.elapsed().as_secs_f64() * 1000.;
        let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{t:.1},{window},{ms:.3},{drained},{newest:.3}");
        let _ = out.flush();
    }
    /// With `DSHUB_FRAME_TOTAL`, records the full time of the last frame of the
    /// main window as "total": layout, tessellation and paint. The paint then
    /// waits for the GPU, so its work is in the time.
    pub fn full_frame(ui: &egui::Ui, frame: &eframe::Frame) {
        if std::env::var_os("DSHUB_FRAME_TOTAL").is_none() {
            return;
        }
        if let Some(seconds) = frame.info().cpu_usage {
            let time = std::time::Duration::from_secs_f32(seconds);
            if let Some(start) = Instant::now().checked_sub(time) {
                // The width of the window is in the last field.
                self::frame("total", start, 0, ui.max_rect().width().into());
            }
        }
        let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("wait-for-gpu"));
        ui.ctx().layer_painter(layer).add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: std::sync::Arc::new(eframe::egui_glow::CallbackFn::new(|_, painter| {
                use eframe::glow::HasContext as _;
                // SAFETY: egui_glow calls this with its context current.
                unsafe { painter.gl().finish() };
            })),
        });
    }
    /// Whether the test asks the daughter window `window` to close: the file
    /// that `DSHUB_SMOKE_CLOSE_FILE` names exists. The file is removed, so
    /// the request applies once.
    pub fn close_requested(window: &str) -> bool {
        let Some(path) = std::env::var_os("DSHUB_SMOKE_CLOSE_FILE") else {
            return false;
        };
        window == "redraw-daughter-1" && std::fs::remove_file(path).is_ok()
    }
    /// `DSHUB_SMOKE_POINTER` has the place of a still pointer, for example
    /// "500 300", or "none". DSHub then ignores the real pointer.
    pub fn pointer(input: &mut egui::RawInput) {
        static SENT: std::sync::Once = std::sync::Once::new();
        let Ok(place) = std::env::var("DSHUB_SMOKE_POINTER") else {
            return;
        };
        input.events.retain(|e| {
            !matches!(
                e,
                egui::Event::PointerMoved(_)
                    | egui::Event::MouseMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::PointerGone
                    | egui::Event::MouseWheel { .. }
            )
        });
        let mut parts = place.split(' ').map_while(|v| v.parse().ok());
        if let (Some(x), Some(y)) = (parts.next(), parts.next()) {
            SENT.call_once(|| {
                input
                    .events
                    .push(egui::Event::PointerMoved(egui::pos2(x, y)));
            });
        }
    }
    /// Writes the Plot histories, at most once each second.
    pub fn dump(session: &Session) {
        let log = log();
        let Some(path) = &log.dump else {
            return;
        };
        let t = log.start.elapsed().as_secs_f64();
        {
            let mut dumped = log.dumped.lock().unwrap_or_else(|e| e.into_inner());
            if t - *dumped < 1. {
                return;
            }
            *dumped = t;
        }
        let mut text = String::from("space,address,t,value\n");
        for ((space, address), h) in &session.histories {
            for p in h {
                text.push_str(&format!("{space:?},{address},{:.3},{}\n", p[0], p[1]));
            }
        }
        let partial = path.with_extension("part");
        if std::fs::write(&partial, text).is_ok() {
            let _ = std::fs::rename(partial, path);
        }
    }
}
