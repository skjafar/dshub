use super::*;
use crate::runtime::Event;
use crate::types::{DeviceConnection, InterfaceType, RegisterData};

struct Harness {
    ctx: egui::Context,
    session: Session,
    profile: Profile,
    pane: Pane,
    prefs: Preferences,
    series: Vec<PlotSeries>,
    time: f64,
    width: f32,
}
impl Harness {
    fn new(kind: PaneKind) -> Self {
        let mut profile = default_profiles().remove(1);
        profile.dashboards.truncate(1);
        profile.dashboards[0].widgets.clear();
        // Built-in dashboards are read-only; tests edit one of their own.
        profile.dashboards[0].id = "test-dashboard".into();
        // Same fonts and theme as the application.
        let ctx = egui::Context::default();
        fonts::install(&ctx);
        theme::apply(&ctx, true);
        let mut session = Session::new();
        // The control state of the connection of a test decides.
        session.took_control = true;
        Self {
            ctx,
            session,
            profile,
            pane: Pane::new(kind),
            prefs: Preferences::default(),
            series: vec![],
            time: 0.,
            width: 1400.,
        }
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.width, 1000.),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut moved = vec![];
                let mut added = vec![];
                let mut viewer = panes::Viewer {
                    session: &mut self.session,
                    profile: &mut self.profile,
                    prefs: &self.prefs,
                    series: &mut self.series,
                    moved: &mut moved,
                    added: &mut added,
                    window_id: "test",
                    destinations: &[],
                };
                egui_dock::TabViewer::ui(&mut viewer, ui, &mut self.pane);
            });
        });
        // No renderer consumes texture updates in tests.
        output.textures_delta.clear();
        output
    }
    /// The widgets being edited: the Dashboard pane's draft.
    fn draft(&self) -> &Vec<Widget> {
        &self
            .pane
            .dashboard_draft
            .as_ref()
            .expect("dashboard is being edited")
            .widgets
    }
    fn click(&mut self, label: &str) {
        self.click_nth(label, 0);
    }
    /// Clicks the `n`th control named `label`, in drawing order.
    fn click_nth(&mut self, label: &str, n: usize) {
        self.frame(vec![]);
        let output = self.frame(vec![]);
        let position = output
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(t) = &shape.shape {
                    (t.galley.text() == label).then(|| t.pos + t.galley.size() / 2.)
                } else {
                    None
                }
            })
            .nth(n)
            .unwrap_or_else(|| panic!("No rendered control named {label}"));
        self.frame(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ]);
        self.frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
    }
}
#[test]
fn a_right_click_on_a_row_offers_its_actions() {
    let mut h = Harness::new(PaneKind::Registers);
    connect(&mut h, true);
    let name = h.profile.entries(Space::Register)[0].name.clone();
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Copy name"), 0, "no menu before the click");
    let position = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        })
        .expect("the first row is drawn");
    let press = |pressed| egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    h.frame(vec![egui::Event::PointerMoved(position), press(true)]);
    h.frame(vec![press(false)]);
    let out = h.frame(vec![]);
    for action in ["Copy name", "Copy value", "Plot", "Read"] {
        assert!(count_all(&out, action) >= 1, "{action} in the row menu");
    }
}
#[test]
fn map_editor_add_and_save_updates_profile() {
    let mut h = Harness::new(PaneKind::MapEditor);
    let initial = h.profile.entries(Space::Register).len();
    h.click("Add entry");
    assert_eq!(
        h.profile.entries(Space::Register).len(),
        initial,
        "draft must remain separate before save"
    );
    h.click("Save Profile");
    assert_eq!(h.profile.entries(Space::Register).len(), initial + 1);
    assert!(h.profile.registers_map.contains("NEW_ENTRY_1"));
}
#[test]
fn every_pane_and_widget_renders_with_live_and_offline_state() {
    let mut h = Harness::new(PaneKind::Overview);
    for connected in [false, true] {
        h.session.connection = connected.then_some(DeviceConnection {
            ip: "127.0.0.1".into(),
            port: 2009,
            interface_type: InterfaceType::Tcp,
            connected: true,
            reconnecting: false,
            control_state: 1,
            device_name: Some("Emulator".into()),
        });
        for space in Space::ALL {
            for e in h.profile.entries(space) {
                h.session.readings.insert(
                    (space, e.address),
                    RegisterData {
                        address: e.address,
                        name: e.name.clone(),
                        value: 42,
                        valid: connected,
                        timestamp: 1_000.,
                    },
                );
            }
        }
        for kind in PaneKind::ALL {
            h.pane = Pane::new(kind);
            let output = h.frame(vec![]);
            assert!(!output.shapes.is_empty(), "{kind:?}");
        }
        for kind in WidgetKind::ALL {
            let entry = h.profile.entries(Space::Register)[0].clone();
            let mut widget = Widget::new(kind);
            widget.binding = Some(Binding::new(Space::Register, &entry));
            widget.rows.push(Binding::new(Space::Register, &entry));
            widget.directions.push(DirectionTarget {
                direction: "up".into(),
                command: 20,
                label: "Up".into(),
            });
            widget.command = Some(0);
            h.profile.dashboards[0].widgets = vec![widget];
            h.pane = Pane::new(PaneKind::Dashboard);
            let output = h.frame(vec![]);
            assert!(!output.shapes.is_empty(), "{kind:?}");
        }
    }
}
#[test]
fn save_and_restore_preserves_native_layout_profiles_and_windows() {
    let mut s = Saved::default();
    s.windows.push(NativeWindow {
        id: "daughter".into(),
        title: "Monitor".into(),
        dock: DockState::new(vec![Pane::new(PaneKind::Plot)]),
        position: Some([25., 50.]),
        size: [1000., 700.],
    });
    s.workspaces.push(Workspace {
        id: "saved".into(),
        name: "Inspection".into(),
        series_catalog: vec![],
        profile_id: s.active.clone(),
        dock: s.dock.clone(),
        windows: s.windows.clone(),
    });
    #[derive(Default)]
    struct MemoryStorage(std::collections::BTreeMap<String, String>);
    impl eframe::Storage for MemoryStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }
    let mut storage = MemoryStorage::default();
    eframe::set_value(&mut storage, "state", &s);
    let restored: Saved = eframe::get_value(&storage, "state")
        .expect("native state must roundtrip through the production storage codec");
    assert_eq!(restored.windows.len(), 1);
    assert_eq!(restored.workspaces[0].name, "Inspection");
    assert_eq!(restored.dock.iter_all_tabs().count(), 10);
}
#[test]
fn unreviewed_widgets_do_not_subscribe_or_write() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let e = h.profile.entries(Space::Register)[10].clone();
    let mut widget = Widget::new(WidgetKind::ValueWrite);
    widget.binding = Some(Binding::new(Space::Register, &e));
    h.profile.dashboards[0].widgets = vec![widget];
    h.profile.registers_map = format!("uint32_t INSERTED;\n{}", h.profile.registers_map);
    h.frame(vec![]);
    assert!(h.session.interests.is_empty());
    assert_eq!(review::count(&h.profile, &[]), 1);
}
#[test]
fn nested_and_hidden_bindings_are_in_review_count() {
    let mut p = default_profiles().remove(1);
    p.dashboards.truncate(1);
    p.dashboards[0].widgets.clear();
    let mut child = Widget::new(WidgetKind::ValueRead);
    child.binding = Some(Binding::new(
        Space::Register,
        &p.entries(Space::Register)[0],
    ));
    let mut container = Widget::new(WidgetKind::Container);
    container.children.push(child);
    p.dashboards[0].widgets.push(container);
    p.registers_map = "uint32_t REPLACED;".into();
    assert_eq!(review::count(&p, &[]), 1);
}

#[test]
fn dashboard_cards_wrap_in_rows_and_keep_vertical_content() {
    let mut h = Harness::new(PaneKind::Dashboard);
    h.profile.dashboards[0].widgets = (0..6)
        .map(|i| {
            let mut w = Widget::new(WidgetKind::ValueRead);
            w.label = format!("Card{i}");
            w.width = 300.;
            w.height = 100.;
            w
        })
        .collect();
    h.frame(vec![]);
    let output = h.frame(vec![]);
    let pos = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    (t.galley.text() == label).then_some(t.pos)
                } else {
                    None
                }
            })
            .unwrap()
    };
    assert!(pos("Card1").x > pos("Card0").x);
    assert!(
        pos("Card4").y > pos("Card0").y,
        "fifth card must wrap below the first row"
    );
}
#[test]
fn saving_a_map_draft_preserves_concurrent_dashboard_changes() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.frame(vec![]);
    h.profile.dashboards[0]
        .widgets
        .push(Widget::new(WidgetKind::Gauge));
    h.click("Save Profile");
    assert_eq!(h.profile.dashboards[0].widgets.len(), 1);
}
#[test]
fn write_outcomes_wait_for_device_acknowledgement_and_preserve_refusal() {
    use crate::types::{WriteAck, CMD_WRITE_REGISTER};
    use session::{OutcomeStatus, WriteOutcome};
    let mut h = Harness::new(PaneKind::Registers);
    let now = crate::communicator::now_ms();
    let ack = |status: i16, timestamp: f64| WriteAck {
        command: CMD_WRITE_REGISTER,
        address: 10,
        status,
        valid: status >= 0,
        timestamp,
    };
    let sending = || WriteOutcome {
        sent_at: now,
        status: OutcomeStatus::Sending,
        acked_at: None,
        refusal: None,
    };
    h.session.writes.insert((Space::Register, 10), sending());
    h.session.app.emit(Event::WriteAck(ack(-5, now + 1.)));
    h.session.drain(&h.profile, &h.prefs);
    assert_eq!(
        h.session.writes[&(Space::Register, 10)].status,
        OutcomeStatus::Refused
    );
    h.session.app.emit(Event::Register(RegisterData {
        address: 10,
        name: "MOTOR_X_SETPOINT".into(),
        value: 123,
        valid: true,
        timestamp: now + 2.,
    }));
    h.session.app.emit(Event::WriteAck(ack(2, now + 3.)));
    h.session.drain(&h.profile, &h.prefs);
    assert_eq!(
        h.session.writes[&(Space::Register, 10)].status,
        OutcomeStatus::Refused,
        "later traffic must not turn a refused write into a success"
    );
    // PROTOCOL.md: the status decides the outcome, not the echoed value.
    h.session.writes.insert((Space::Register, 10), sending());
    h.session.app.emit(Event::WriteAck(ack(2, now + 4.)));
    h.session.drain(&h.profile, &h.prefs);
    assert_eq!(
        h.session.writes[&(Space::Register, 10)].status,
        OutcomeStatus::Confirmed
    );
    assert_eq!(
        h.session.readings[&(Space::Register, 10)].value,
        123,
        "an acknowledgement is not a reading"
    );
    h.session.writes.insert(
        (Space::Register, 11),
        WriteOutcome {
            sent_at: now - 6000.,
            status: OutcomeStatus::Sending,
            acked_at: None,
            refusal: None,
        },
    );
    h.session.drain(&h.profile, &h.prefs);
    assert_eq!(
        h.session.writes[&(Space::Register, 11)].status,
        OutcomeStatus::Unknown
    );
}
#[test]
fn connection_endpoints_prefer_explicit_then_reported_ports() {
    use crate::types::{DiscoveredDevice, Ports};
    let mut h = Harness::new(PaneKind::Registers);
    assert_eq!(
        h.session.endpoint("10.0.0.5", false).unwrap(),
        ("10.0.0.5".into(), 22009)
    );
    h.session.devices.push(DiscoveredDevice {
        ip_address: "10.0.0.5".into(),
        board_name: "Board".into(),
        mac_address: String::new(),
        device_id: 1,
        board_type: 1,
        firmware_version: 1,
        tcp_port: 3009,
        udp_port: 3011,
        claimed_ip: None,
    });
    assert_eq!(h.session.endpoint("10.0.0.5", false).unwrap().1, 3009);
    assert_eq!(h.session.endpoint("10.0.0.5", true).unwrap().1, 3011);
    assert_eq!(h.session.endpoint(" 10.0.0.5:4000 ", true).unwrap().1, 4000);
    assert_eq!(
        h.session.endpoint("[::1]:2009", false).unwrap(),
        ("::1".into(), 2009)
    );
    assert_eq!(h.session.endpoint("10.0.0.6", true).unwrap().1, 22011);
    // The user can change the default ports.
    h.session.ports = Ports {
        tcp: 2009,
        udp: 2011,
        stream: 2012,
    };
    assert_eq!(h.session.endpoint("10.0.0.6", false).unwrap().1, 2009);
    assert_eq!(h.session.endpoint("10.0.0.6", true).unwrap().1, 2011);
    assert_eq!(h.session.endpoint("10.0.0.5", true).unwrap().1, 3011);
    assert!(h.session.endpoint("10.0.0.5:0", false).is_err());
    assert!(h.session.endpoint("", false).is_err());
}
#[test]
fn opening_details_without_editing_leaves_the_draft_unchanged() {
    let mut h = Harness::new(PaneKind::MapEditor);
    let name = h.profile.entries(Space::Register)[0]
        .name
        .split('[')
        .next()
        .unwrap()
        .to_string();
    h.profile.registers_metadata.remove(&name);
    h.pane.draft = None;
    h.frame(vec![]);
    h.click_nth(super::icons::EXPAND, 0);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(
        count_all(&out, "ENGINEERING"),
        1,
        "the details panel is open"
    );
    assert!(!h.pane.draft.as_ref().unwrap().maps_differ(&h.profile));
}
#[test]
fn the_details_panel_stays_open_while_its_fields_are_used() {
    let mut h = Harness::new(PaneKind::MapEditor);
    let name = h.profile.entries(Space::Register)[0].name.clone();
    h.profile.registers_metadata.remove(&name);
    h.frame(vec![]);
    h.click_nth(super::icons::EXPAND, 0);
    // Click into a field of the panel, as a user does before typing.
    h.click("Add value label");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(
        count_all(&out, "ENGINEERING"),
        1,
        "still open after a click inside"
    );
    let draft = h.pane.draft.as_ref().unwrap();
    assert_eq!(draft.registers_metadata[&name].value_list.len(), 1);
    assert!(
        draft.maps_differ(&h.profile),
        "the new label is an unsaved change"
    );
}
#[test]
fn row_buttons_move_and_remove_entries_within_their_access_group() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.frame(vec![]);
    let names = |h: &Harness| -> Vec<String> {
        parse_map(
            h.pane.draft.as_ref().unwrap().map(Space::Register),
            Space::Register,
        )
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect()
    };
    let before = names(&h);
    // The first row has no Move up, so the first arrow drawn is its Move down.
    h.click_nth(super::icons::MOVE_DOWN, 0);
    let after = names(&h);
    assert_eq!((&after[0], &after[1]), (&before[1], &before[0]));
    h.click_nth(super::icons::REMOVE, 0);
    assert_eq!(names(&h).len(), before.len() - 1);
    assert!(!names(&h).contains(&before[1]));
}
#[test]
fn commands_and_board_types_have_their_own_tabs() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.frame(vec![]);
    h.click("Commands");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Add command"), 1);
    assert_eq!(count_all(&out, "Add entry"), 0, "no map table on this tab");
    h.click("Board types");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Add command"), 0);
    h.click("System Registers");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "DS_PACKET_COUNT"), 1);
    h.click_nth(super::icons::EXPAND, 0);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(
        count_all(&out, "Data frames received with a valid CRC."),
        1,
        "a system register explains itself"
    );
}
#[test]
fn scrolling_on_a_following_plot_narrows_its_time_window() {
    let (mut h, _, _) = stats_harness();
    h.pane.plot_span = 60.;
    let over = egui::pos2(700., 500.);
    h.frame(vec![egui::Event::PointerMoved(over)]);
    h.frame(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., 3.),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    }]);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(h.pane.plot_span < 60., "zoomed in: {}", h.pane.plot_span);
    assert!(h.pane.auto, "still following live");
}
#[test]
fn changing_connections_cancels_old_write_confirmations() {
    let mut h = Harness::new(PaneKind::Registers);
    h.session.confirm = Some((
        "Old device write".into(),
        Action::Write(Space::Register, 10, 42),
    ));
    h.session.send(Action::Connect(
        "127.0.0.1".into(),
        crate::types::Ports::default().tcp,
        false,
    ));
    assert!(h.session.confirm.is_none());
}

#[test]
fn plot_panes_select_traces_independently() {
    let mut h = Harness::new(PaneKind::Plot);
    let e = h.profile.entries(Space::Register)[0].clone();
    h.series.push(PlotSeries {
        id: "state".into(),
        binding: Binding::new(Space::Register, &e),
        enabled: true,
    });
    // Another Plot's trace is not shown, only offered.
    h.frame(vec![]);
    let output = h.frame(vec![]);
    assert!(text_shown(&output, "Add trace…"));
    assert!(!text_shown(&output, "CONTROLLER_STATE"));
    h.click("Add trace…");
    h.click("CONTROLLER_STATE");
    assert_eq!(h.pane.plot_series, vec!["state"]);
    h.frame(vec![]);
    assert!(
        !text_shown(&h.frame(vec![]), "Add trace…"),
        "nothing left to add"
    );
    let first = h.pane.clone();

    h.pane = Pane::new(PaneKind::Plot);
    h.click("Add trace…");
    h.click("CONTROLLER_STATE");
    h.click(super::icons::CLOSE);
    assert!(h.pane.plot_series.is_empty(), "removed from this Plot");
    assert_eq!(first.plot_series, vec!["state"], "the other Plot keeps it");
    assert_eq!(h.series.len(), 1, "the App drops traces no Plot shows");
    let toast = h.session.toasts.last().expect("removal can be undone");
    assert!(toast.undo.is_some());
}

fn text_shown(output: &egui::FullOutput, text: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|shape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == text))
}

#[test]
fn bundled_cnc_dashboards_render_offline_and_with_feedback() {
    let mut h = Harness::new(PaneKind::Dashboard);
    h.profile = default_profiles().remove(1);
    for online in [false, true] {
        for space in Space::ALL {
            for e in h.profile.entries(space) {
                h.session.readings.insert(
                    (space, e.address),
                    RegisterData {
                        address: e.address,
                        name: e.name,
                        value: 0,
                        valid: online,
                        timestamp: 1000.,
                    },
                );
            }
        }
        for index in 0..h.profile.dashboards.len() {
            h.pane.dashboard = index;
            let result = h.frame(vec![]);
            assert!(!result.shapes.is_empty());
            assert_eq!(review::count(&h.profile, &[]), 0);
        }
    }
}

#[test]
fn map_table_renders_separate_rows_without_changing_unedited_source() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.profile.registers_map =
        "// Keep firmware comments\nuint32_t FIRST;\nfloat SECOND[2];\n".into();
    h.frame(vec![]);
    let output = h.frame(vec![]);
    let position = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos),
                _ => None,
            })
            .unwrap()
    };
    assert!(position("SECOND").y > position("FIRST").y);
    assert!((position("SECOND").x - position("FIRST").x).abs() < 1.);
    assert_eq!(
        h.pane.draft.as_ref().unwrap().registers_map,
        h.profile.registers_map
    );
}

#[test]
fn system_map_is_reference_only_and_draft_cannot_override_it() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.pane.map_space = Space::SysRegister;
    let original = h.profile.system_registers_map.clone();
    let output = h.frame(vec![]);
    for shape in output.shapes {
        if let egui::Shape::Text(text) = shape.shape {
            assert!(!["Add entry", "Import map / header", "Remove", "Details…"]
                .contains(&text.galley.text()));
        }
    }
    let mut draft = h.profile.clone();
    draft.system_registers_map = "uint32_t CUSTOM;".into();
    h.profile.apply_map_draft(&draft);
    assert_eq!(h.profile.system_registers_map, original);
}

fn text_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos),
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {label}"))
}
fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}
#[test]
fn canvas_drag_resize_and_configuration_keep_geometry_live() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut widget = Widget::new(WidgetKind::ValueRead);
    widget.label = "Movable".into();
    widget.width = 300.;
    widget.height = 160.;
    h.profile.dashboards[0].widgets = vec![widget];
    h.frame(vec![]);
    let normal = h.frame(vec![]);
    let original = text_position(&normal, "Movable");
    h.pane.editing = true;
    h.frame(vec![]);
    let edit = h.frame(vec![]);
    assert_eq!(
        text_position(&edit, "Movable"),
        original,
        "edit mode must not shift the canvas"
    );
    let start = original + egui::vec2(30., 8.);
    h.frame(vec![egui::Event::PointerMoved(start)]);
    h.frame(vec![pointer_button(start, true)]);
    let end = start + egui::vec2(70., 40.);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    let moved = h.draft()[0].position.unwrap();
    assert!(
        moved[0] >= 60. && moved[1] >= 30.,
        "widget must move before pointer release: {moved:?}"
    );
    h.frame(vec![pointer_button(end, false)]);
    let output = h.frame(vec![]);
    let top_left = text_position(&output, "Movable") - egui::vec2(6., 6.);
    let corner = top_left + egui::vec2(297., 157.);
    h.frame(vec![egui::Event::PointerMoved(corner)]);
    h.frame(vec![pointer_button(corner, true)]);
    let bigger = corner + egui::vec2(50., 35.);
    h.frame(vec![egui::Event::PointerMoved(bigger)]);
    let widget = &h.draft()[0];
    assert!(
        widget.width > 340. && widget.height > 185.,
        "resize must apply while held: {} x {}",
        widget.width,
        widget.height
    );
    h.frame(vec![pointer_button(bigger, false)]);
    let geometry = (
        h.draft()[0].position,
        h.draft()[0].width,
        h.draft()[0].height,
    );
    h.frame(vec![egui::Event::PointerMoved(
        top_left + egui::vec2(20., 20.),
    )]);
    h.click("Configure");
    h.frame(vec![]);
    let output = h.frame(vec![]);
    text_position(&output, "Changes apply immediately");
    let w = &h.draft()[0];
    assert_eq!(
        (w.position, w.width, w.height),
        geometry,
        "configuration window must not resize widget"
    );
    // DragValue's text entry changes the actual canvas geometry without Save/Apply.
    h.click("SIZE AND POSITION");
    // The value and its " px" suffix are drawn as separate text.
    h.click(&geometry.1.to_string());
    h.frame(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        },
        egui::Event::Text("420".into()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
    ]);
    h.frame(vec![]);
    assert_eq!(h.draft()[0].width, 420.);
    // Nothing reaches the Profile until Save.
    assert_ne!(h.profile.dashboards[0].widgets[0].width, 420.);
    h.click("Save");
    h.pane.editing = false;
    h.frame(vec![]);
    let w = &h.profile.dashboards[0].widgets[0];
    assert_eq!(
        (w.position, w.width, w.height),
        (geometry.0, 420., geometry.2)
    );
    let restored: Widget = serde_json::from_str(&serde_json::to_string(w).unwrap()).unwrap();
    assert_eq!(restored.position, w.position);
}

#[test]
fn buttons_and_containers_can_be_dragged_without_dispatching_commands() {
    for kind in [WidgetKind::Button, WidgetKind::Container] {
        let mut h = Harness::new(PaneKind::Dashboard);
        let mut w = Widget::new(kind);
        w.label = "Drag target".into();
        if kind == WidgetKind::Button {
            w.command = Some(14);
            // The button fills its widget and centres its label, so a short
            // button puts the label inside the drag strip along the top.
            w.height = 40.;
        }
        h.profile.dashboards[0].widgets = vec![w];
        h.session.connection = Some(DeviceConnection {
            ip: "127.0.0.1".into(),
            port: 2009,
            interface_type: InterfaceType::Tcp,
            connected: true,
            reconnecting: false,
            control_state: 1,
            device_name: None,
        });
        h.pane.editing = true;
        h.frame(vec![]);
        let out = h.frame(vec![]);
        let start = text_position(&out, "Drag target") + egui::vec2(45., 5.);
        h.frame(vec![egui::Event::PointerMoved(start)]);
        h.frame(vec![pointer_button(start, true)]);
        h.frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(40., 30.),
        )]);
        assert!(
            h.draft()[0].position.unwrap()[0] > 20.,
            "{kind:?} must move while held"
        );
        assert!(h.session.commands.is_empty());
    }
}

#[test]
fn pointer_drag_reparents_widgets_and_hover_x_removes_them() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut a = Widget::new(WidgetKind::Container);
    a.label = "Source".into();
    a.width = 400.;
    a.height = 300.;
    a.position = Some([0., 0.]);
    let mut child = Widget::new(WidgetKind::ValueRead);
    child.label = "Transfer me".into();
    child.width = 180.;
    child.height = 100.;
    child.position = Some([0., 0.]);
    let child_id = child.id.clone();
    a.children.push(child);
    let mut b = Widget::new(WidgetKind::Container);
    b.label = "Destination".into();
    b.width = 400.;
    b.height = 300.;
    b.position = Some([500., 0.]);
    h.profile.dashboards[0].widgets = vec![a, b];
    h.pane.editing = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let start = text_position(&out, "Transfer me") + egui::vec2(45., 5.);
    let end = text_position(&out, "Destination") + egui::vec2(80., 70.);
    h.frame(vec![egui::Event::PointerMoved(start)]);
    h.frame(vec![pointer_button(start, true)]);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    h.frame(vec![pointer_button(end, false)]);
    assert!(h.draft()[0].children.is_empty());
    assert_eq!(h.draft()[1].children[0].id, child_id);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let label = text_position(&out, "Transfer me");
    // The small X occupies the first 20 points of the hovered header.
    let x = label + egui::vec2(8., 8.);
    h.frame(vec![egui::Event::PointerMoved(x)]);
    h.frame(vec![pointer_button(x, true)]);
    h.frame(vec![pointer_button(x, false)]);
    assert!(h.draft()[1].children.is_empty());
}

#[test]
fn binding_picker_search_selects_the_matching_register() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut w = Widget::new(WidgetKind::ValueRead);
    w.label = "Search widget".into();
    h.profile.dashboards[0].widgets = vec![w];
    h.pane.editing = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    h.frame(vec![egui::Event::PointerMoved(
        text_position(&out, "Search widget") + egui::vec2(45., 5.),
    )]);
    h.click("Configure");
    h.frame(vec![]);
    h.click("Choose binding");
    h.frame(vec![]);
    h.frame(vec![egui::Event::Text("MOTOR_X_ENCODER".into())]);
    let out = h.frame(vec![]);
    assert!(!out.shapes.iter().any(
        |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("MOTOR_Y_ENCODER"))
    ));
    h.click("MOTOR_X_ENCODER · Registers · 1 (int32_t)");
    let binding = h.draft()[0].binding.as_ref().unwrap();
    assert_eq!(binding.name, "MOTOR_X_ENCODER");
    assert_eq!(binding.space, Space::Register);
}

#[test]
fn button_command_is_chosen_from_the_profile_list_or_typed() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut w = Widget::new(WidgetKind::Button);
    w.label = "Command button".into();
    w.command = Some(4321);
    w.height = 40.;
    h.profile.dashboards[0].widgets = vec![w];
    h.pane.editing = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    h.frame(vec![egui::Event::PointerMoved(
        text_position(&out, "Command button") + egui::vec2(45., 0.),
    )]);
    h.click("Configure");
    h.frame(vec![]);
    // A code outside the list is kept and labelled as custom.
    h.click("Custom code");
    h.click("Write Flash · 65001");
    assert_eq!(h.draft()[0].command, Some(65001));
    h.frame(vec![]);
    let out = h.frame(vec![]);
    text_position(&out, "Write Flash");
}

#[test]
fn dashboard_edits_stay_in_a_draft_until_saved_or_reverted() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut a = Widget::new(WidgetKind::ValueRead);
    a.label = "Kept".into();
    let b = Widget::new(WidgetKind::Gauge);
    h.profile.dashboards[0].widgets = vec![a, b];
    h.pane.editing = true;
    h.frame(vec![]);
    // Placing the unplaced widgets is not an edit.
    assert!(!super::widgets::unsaved(&h.pane, &h.profile));
    let saved = h.profile.dashboards[0].clone();
    // Edit the draft: one widget changes, one is removed, one is added.
    let draft = h.pane.dashboard_draft.as_mut().unwrap();
    draft.widgets[0].label = "Changed".into();
    draft.widgets.remove(1);
    draft.widgets.push(Widget::new(WidgetKind::StateLed));
    let changes = super::widgets::unsaved_changes(&saved, draft);
    assert_eq!(
        changes.modified.len(),
        2,
        "the changed and the added widget"
    );
    assert_eq!(changes.removed, 1);
    h.frame(vec![]);
    assert_eq!(h.profile.dashboards[0], saved, "edits wait for Save");
    // Leaving edit mode with unsaved changes is refused.
    h.click("Edit dashboard");
    assert!(h.pane.editing);
    assert!(super::widgets::unsaved(&h.pane, &h.profile));
    h.click("Revert");
    assert_eq!(h.pane.dashboard_draft.as_ref(), Some(&saved));
    h.pane.dashboard_draft.as_mut().unwrap().widgets[0].label = "Saved".into();
    h.frame(vec![]);
    h.click("Save");
    assert_eq!(h.profile.dashboards[0].widgets[0].label, "Saved");
    assert!(!super::widgets::unsaved(&h.pane, &h.profile));
    h.click("Edit dashboard");
    h.frame(vec![]);
    assert!(!h.pane.editing && h.pane.dashboard_draft.is_none());
}

#[test]
fn widget_text_is_optional_and_scalable() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let e = h.profile.entries(Space::Register)[0].clone();
    let bound = |kind| {
        let mut w = Widget::new(kind);
        w.binding = Some(Binding::new(Space::Register, &e));
        w
    };
    let mut readout = bound(WidgetKind::ValueRead);
    readout.label.clear();
    let mut led = bound(WidgetKind::StateLed);
    led.label.clear();
    led.thresholds = crate::model::led_states(7., "", "", &[]);
    let mut bar = bound(WidgetKind::ProgressBar);
    bar.label = "Quiet bar".into();
    bar.unit = "units".into();
    bar.show_value = false;
    let mut big = Widget::new(WidgetKind::Label);
    big.label = "Large heading".into();
    big.text_size = 2.;
    let mut small = Widget::new(WidgetKind::Label);
    small.label = "Normal text".into();
    h.profile.dashboards[0].widgets = vec![readout, led, bar, big, small];
    h.session.readings.insert(
        (Space::Register, e.address),
        RegisterData {
            address: e.address,
            name: e.name.clone(),
            value: 7,
            valid: true,
            timestamp: crate::communicator::now_ms(),
        },
    );
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let texts: Vec<(String, f32)> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.galley.rows.first().map_or(0., |r| r.height()),
            )),
            _ => None,
        })
        .collect();
    let has = |needle: &str| texts.iter().any(|(t, _)| t == needle);
    assert!(
        !has("Value Readout") && !has("State LED"),
        "empty labels add no title"
    );
    assert!(
        !has("On") && !has("Off"),
        "an LED whose states have no labels is only its lamp"
    );
    assert!(
        has("Quiet bar") && !has("units"),
        "the bar's value text is hidden"
    );
    let height = |needle: &str| texts.iter().find(|(t, _)| t == needle).unwrap().1;
    assert!(height("Large heading") > height("Normal text") * 1.8);
}

#[test]
fn resizing_keeps_neighbors_fixed_until_release() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut a = Widget::new(WidgetKind::ValueRead);
    a.label = "Resize target".into();
    a.width = 300.;
    a.height = 160.;
    a.position = Some([0., 0.]);
    let mut b = Widget::new(WidgetKind::ValueRead);
    b.label = "Neighbor".into();
    b.width = 200.;
    b.height = 160.;
    b.position = Some([308., 0.]);
    h.profile.dashboards[0].widgets = vec![a, b];
    h.pane.editing = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let corner = text_position(&out, "Resize target") - egui::vec2(6., 6.) + egui::vec2(297., 157.);
    h.frame(vec![egui::Event::PointerMoved(corner)]);
    h.frame(vec![pointer_button(corner, true)]);
    let end = corner + egui::vec2(50., 20.);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    assert_eq!(h.draft()[1].position, Some([308., 0.]));
    h.frame(vec![pointer_button(end, false)]);
    assert_eq!(h.draft()[1].position, Some([358., 0.]));
}

#[test]
fn refinement_startup_resets_dashboard_editing() {
    let mut saved = Saved::default();
    for (_, pane) in saved.dock.iter_all_tabs_mut() {
        pane.editing = true;
    }
    saved.profile_sessions.insert(
        "test".into(),
        LayoutState {
            dock: saved.dock.clone(),
            windows: vec![],
            series: vec![],
        },
    );
    saved.leave_dashboard_edit_mode();
    for dock in [&saved.dock, &saved.profile_sessions["test"].dock] {
        for (_, pane) in dock.iter_all_tabs() {
            if pane.kind == PaneKind::Dashboard {
                assert!(!pane.editing);
            }
        }
    }
}

#[test]
fn refinement_map_rows_drag_within_access_sections() {
    let mut h = Harness::new(PaneKind::MapEditor);
    h.profile.registers_map =
        "uint32_t FIRST;\nuint32_t SECOND;\n// Read/Write\nuint32_t OUTPUT;".into();
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let start = text_position(&out, &format!("{} 0", icons::DRAG)) + egui::vec2(8., 6.);
    let end = text_position(&out, "SECOND") + egui::vec2(30., 6.);
    h.frame(vec![egui::Event::PointerMoved(start)]);
    h.frame(vec![pointer_button(start, true)]);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    h.frame(vec![pointer_button(end, false)]);
    let entries = h.pane.draft.as_ref().unwrap().entries(Space::Register);
    assert_eq!(entries[0].name, "SECOND");
    assert_eq!(entries[1].name, "FIRST");
    assert!(entries[2].writable);
}
#[test]
fn plot_windows_keep_extremes_when_thinned() {
    let h: std::collections::VecDeque<[f64; 2]> = (0..10_000)
        .map(|i| [i as f64, if i == 5_000 { 99. } else { 0. }])
        .collect();
    let raw = panes::window(&h, 1_000., 9_000.);
    // The sample on each side of the range comes too, so that the line goes
    // to the edges of the range.
    assert_eq!(raw.first().unwrap()[0], 999.);
    assert_eq!(raw.last().unwrap()[0], 9_001.);
    // Columns of 16 samples: at most 4 points for each column.
    let drawn = panes::thin(&raw, 16., panes::gap_limit(&raw));
    assert!(drawn.points.len() <= 4 * (8_003 / 16 + 2));
    assert!(drawn.breaks.is_empty());
    assert_eq!(drawn.points.first(), raw.first());
    assert_eq!(drawn.points.last(), raw.last());
    assert!(
        drawn.points.iter().any(|p| p[1] == 99.),
        "the spike must survive thinning"
    );
    assert_eq!(panes::window(&h, 10., 19.).len(), 12);
    assert_eq!(
        panes::window(&h, -5., 0.).len(),
        2,
        "no sample before the first"
    );
}
#[test]
fn histories_are_kept_only_for_plotted_addresses() {
    let mut h = Harness::new(PaneKind::Registers);
    let plotted = Binding::new(Space::Register, &h.profile.entries(Space::Register)[0]);
    let reading = |address| {
        Event::Register(RegisterData {
            address,
            name: String::new(),
            value: 1,
            valid: true,
            timestamp: crate::communicator::now_ms(),
        })
    };
    h.session.want_history(&plotted);
    h.session.sync();
    h.session.app.emit(reading(plotted.address));
    h.session.app.emit(reading(plotted.address + 1));
    h.session.drain(&h.profile, &h.prefs);
    assert!(h
        .session
        .histories
        .contains_key(&(Space::Register, plotted.address)));
    assert!(!h
        .session
        .histories
        .contains_key(&(Space::Register, plotted.address + 1)));
    // Once nothing plots it, the history is released.
    h.session.sync();
    assert!(h.session.histories.is_empty());
}
#[test]
fn duplicated_profiles_get_unused_names() {
    let mut profiles = default_profiles();
    let name = profiles[0].name.clone();
    assert_eq!(unique_name("Fresh", &profiles), "Fresh");
    assert_eq!(unique_name(&name, &profiles), format!("{name} 2"));
    profiles[1].name = format!("{name} 2");
    assert_eq!(unique_name(&name, &profiles), format!("{name} 3"));
}

#[test]
fn removed_widgets_and_traces_can_be_restored_in_place() {
    let mut profiles = default_profiles();
    let profile = profiles[1].id.clone();
    let dashboard = &mut profiles[1].dashboards[0];
    let dashboard_id = dashboard.id.clone();
    let mut container = Widget::new(WidgetKind::Container);
    container.children = vec![
        Widget::new(WidgetKind::ValueRead),
        Widget::new(WidgetKind::StateLed),
    ];
    let container_id = container.id.clone();
    dashboard.widgets.insert(0, container);
    let removed = dashboard.widgets[0].children.remove(0);
    let removed_id = removed.id.clone();
    assert!(widgets::restore(
        &mut profiles,
        &profile,
        &dashboard_id,
        Some(&container_id),
        0,
        removed
    ));
    assert_eq!(
        profiles[1].dashboards[0].widgets[0].children[0].id,
        removed_id
    );
    assert!(!widgets::restore(
        &mut profiles,
        &profile,
        "missing",
        None,
        0,
        Widget::new(WidgetKind::StateLed)
    ));

    let mut session = Session::new();
    let entry = default_profiles()[1].entries(Space::Register)[0].clone();
    session.removed(
        "Removed trace",
        session::Undo::Trace {
            index: 0,
            series: PlotSeries {
                id: "trace".into(),
                binding: Binding::new(Space::Register, &entry),
                enabled: true,
            },
            pane: "plot".into(),
            position: 0,
        },
    );
    let toast = session.toasts.last().unwrap();
    assert!(toast.undo.is_some());
    assert_eq!(toast.lifetime(), Some(8000.));
}

#[test]
fn autosave_ignores_hover_but_not_clicks_or_keys() {
    let ctx = egui::Context::default();
    let edited_by = |events: Vec<egui::Event>| {
        let mut result = false;
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| result = edited(ui.ctx()),
        )
        .drop_without_applying_deltas();
        result
    };
    assert!(!edited_by(vec![egui::Event::PointerMoved(egui::pos2(
        4., 4.
    ))]));
    assert!(edited_by(vec![egui::Event::PointerButton {
        pos: egui::pos2(4., 4.),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]));
    assert!(edited_by(vec![egui::Event::Text("1".into())]));
}

#[test]
fn plot_history_changes_are_logged_when_enabled() {
    let mut session = Session::new();
    session
        .app
        .state()
        .log_filter
        .update(&crate::types::LogSettings {
            enable_plotting_logs: true,
            ..Default::default()
        });
    let entry = default_profiles()[1].entries(Space::Register)[0].clone();
    let binding = Binding::new(Space::Register, &entry);
    session.want_history(&binding);
    session.sync();
    session.want_history(&binding);
    session.sync();
    session.sync();
    let messages: Vec<_> = session.logs.iter().map(|l| l.message.clone()).collect();
    assert_eq!(
        messages,
        vec![
            format!(
                "Recording plot history for {} (register {})",
                entry.name, entry.address
            ),
            format!(
                "Stopped recording plot history for {} (register {})",
                entry.name, entry.address
            ),
        ]
    );
}

#[test]
fn settings_saved_before_the_showcase_gain_it_once_after_profile_files_load() {
    // Settings written before the showcase existed have no flag.
    let mut saved: Saved = serde_json::from_str(r#"{"schema": 3}"#).unwrap();
    assert!(!saved.showcase_added);
    // As at startup: the Profile files (here, without the showcase) replace
    // the inline Profiles before the showcase is added.
    let mut default = default_profiles().remove(0);
    default
        .dashboards
        .retain(|d| d.id != crate::showcase_dashboard::ID);
    let before = default.dashboards.clone();
    saved.profiles = vec![default];
    saved.migrate();
    saved.add_showcase();
    let default = &saved.profiles[0];
    assert_eq!(
        default.dashboards[..before.len()],
        before[..],
        "existing order kept"
    );
    assert_eq!(
        default.dashboards.last().unwrap().id,
        crate::showcase_dashboard::ID
    );
    // Once only: a deleted showcase stays deleted.
    saved.profiles[0].dashboards.pop();
    saved.add_showcase();
    assert_eq!(saved.profiles[0].dashboards, before);
    // New settings already have it.
    assert!(Saved::default().showcase_added);
}

#[test]
fn stored_bundled_dashboards_gain_the_current_layout_once() {
    let mut saved: Saved = serde_json::from_str(r#"{"schema": 2}"#).unwrap();
    assert_eq!(saved.bundled_layouts, 0);
    let mut cnc = default_profiles().remove(1);
    let current = cnc.dashboards.clone();
    // An older layout of a bundled panel, next to a dashboard of the user's.
    cnc.dashboards[0].widgets.truncate(1);
    cnc.dashboards.push(Dashboard {
        id: "mine".into(),
        name: "Mine".into(),
        widgets: vec![Widget::new(WidgetKind::ValueRead)],
    });
    let mine = cnc.dashboards[3].clone();
    // A changed map keeps the stored copies, which might no longer bind.
    let mut changed = cnc.clone();
    changed.id = "other".into();
    saved.profiles = vec![cnc, changed.clone()];
    saved.refresh_bundled();
    // Widget ids are fresh each time the panels are built.
    fn layout(d: &Dashboard) -> Vec<String> {
        d.widgets
            .iter()
            .map(|w| {
                format!(
                    "{:?} {} {:?} {}×{}",
                    w.kind, w.label, w.position, w.width, w.height
                )
            })
            .collect()
    }
    for (stored, current) in saved.profiles[0].dashboards.iter().zip(&current) {
        assert_eq!(stored.id, current.id);
        assert_eq!(layout(stored), layout(current));
    }
    assert_eq!(saved.profiles[0].dashboards[3], mine, "own dashboards kept");
    assert_eq!(saved.profiles[1].dashboards, changed.dashboards);
    // Once only.
    saved.profiles[0].dashboards[0].widgets.clear();
    saved.refresh_bundled();
    assert!(saved.profiles[0].dashboards[0].widgets.is_empty());
    assert_eq!(Saved::default().bundled_layouts, super::BUNDLED_LAYOUTS);
}

#[test]
fn settings_saved_before_versioning_migrate_to_the_current_schema() {
    struct Legacy;
    impl eframe::Storage for Legacy {
        fn get_string(&self, _: &str) -> Option<String> {
            Some("(active: \"default\")".into())
        }
        fn set_string(&mut self, _: &str, _: String) {}
        fn remove_string(&mut self, _: &str) {}
        fn flush(&mut self) {}
    }
    let (mut saved, error, persist) = load_saved(Some(&Legacy));
    assert!(error.is_none() && persist);
    assert_eq!(saved.schema, 1);
    assert!(!saved.profiles.is_empty());
    saved.migrate();
    assert_eq!(saved.schema, SCHEMA);
}

#[test]
fn built_in_dashboards_are_changed_on_a_copy() {
    let mut h = Harness::new(PaneKind::Dashboard);
    h.profile = default_profiles().remove(1);
    let count = h.profile.dashboards.len();
    assert!(h.profile.dashboards[0].bundled());
    // Edit mode cannot be entered on a built-in, even from saved state.
    h.pane.editing = true;
    h.frame(vec![]);
    assert!(!h.pane.editing);
    h.frame(vec![]);
    h.click("Duplicate to edit");
    h.frame(vec![]);
    assert_eq!(h.profile.dashboards.len(), count + 1);
    let copy = h.profile.dashboards.last().unwrap();
    assert!(!copy.bundled());
    assert_eq!(copy.name, "CNC · Operator (copy)");
    assert_eq!(h.pane.dashboard, count);
    assert!(h.pane.editing, "the copy opens for editing");
}

#[test]
fn an_edited_built_in_is_kept_beside_its_replacement_once() {
    let mut saved: Saved = serde_json::from_str(r#"{"schema": 2}"#).unwrap();
    let mut cnc = default_profiles().remove(1);
    let untouched = cnc.dashboards[1].name.clone();
    cnc.dashboards[0].widgets.truncate(1);
    saved.profiles = vec![cnc];
    saved.refresh_bundled();
    let names: Vec<_> = saved.profiles[0]
        .dashboards
        .iter()
        .map(|d| d.name.clone())
        .collect();
    assert!(names.contains(&"CNC · Operator (previous)".to_string()));
    assert!(
        !names.contains(&format!("{untouched} (previous)")),
        "an unchanged built-in is simply replaced"
    );
    let kept = saved.profiles[0].dashboards.last().unwrap();
    assert!(!kept.bundled() && kept.widgets.len() == 1);
}

#[test]
fn fit_width_stretches_for_drawing_and_restores_the_saved_layout() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let mut group = Widget::new(WidgetKind::Container);
    group.position = Some([0., 0.]);
    group.width = 400.;
    group.height = 200.;
    let mut child = Widget::new(WidgetKind::Label);
    child.position = Some([10.5, 4.]);
    child.width = 133.3;
    group.children.push(child);
    let mut right = Widget::new(WidgetKind::Label);
    right.position = Some([416., 0.]);
    right.width = 184.;
    h.profile.dashboards[0].widgets = vec![group, right];
    let before = h.profile.dashboards[0].clone();
    h.pane.fit_width = true;
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(
        h.profile.dashboards[0], before,
        "the saved layout is untouched, to the last bit"
    );
}

#[test]
fn profiles_name_their_boards_and_the_session_knows_the_connected_one() {
    use crate::types::DiscoveredDevice;
    let mut p = default_profiles().remove(1);
    assert!(p.suits_board(9), "no board types: any board");
    p.board_types = vec![2];
    assert!(p.suits_board(2) && !p.suits_board(9));
    let back = Profile::import(&p.export().to_string()).unwrap();
    assert_eq!(back.board_types, vec![2]);

    let mut h = Harness::new(PaneKind::Registers);
    assert_eq!(h.session.board_type(), None);
    h.session.devices.push(DiscoveredDevice {
        ip_address: "10.0.0.5".into(),
        board_name: "Board".into(),
        mac_address: String::new(),
        device_id: 1,
        board_type: 7,
        firmware_version: 1,
        tcp_port: 2009,
        udp_port: 2011,
        claimed_ip: None,
    });
    h.session.connection = Some(DeviceConnection {
        ip: "10.0.0.5".into(),
        port: 2009,
        interface_type: InterfaceType::Tcp,
        connected: true,
        reconnecting: false,
        control_state: 0,
        device_name: None,
    });
    assert_eq!(h.session.board_type(), Some(7));
}

#[test]
fn cleared_plot_samples_come_back_ahead_of_newer_ones() {
    let mut h = Harness::new(PaneKind::Plot);
    let key = (Space::Register, 3);
    h.session
        .histories
        .insert(key, [[1., 10.], [2., 20.]].into_iter().collect());
    h.session.clear_histories();
    assert!(h.session.histories.is_empty());
    let Some(super::session::Undo::Histories(cleared)) =
        h.session.toasts.last().and_then(|t| t.undo.clone())
    else {
        panic!("Clear data offers Undo");
    };
    h.session
        .histories
        .insert(key, [[3., 30.]].into_iter().collect());
    h.session.restore_histories(cleared);
    let points: Vec<_> = h.session.histories[&key].iter().map(|p| p[0]).collect();
    assert_eq!(points, vec![1., 2., 3.]);
}

#[test]
fn built_in_dashboard_widgets_fit_their_boxes() {
    // The layout helper estimates heights the renderer decides; this keeps
    // the two from drifting apart.
    let mut overflowing = vec![];
    for (profile_index, connected) in [(0, true), (1, true), (1, false)] {
        let mut h = Harness::new(PaneKind::Dashboard);
        h.profile = default_profiles().remove(profile_index);
        if connected {
            h.session.connection = Some(DeviceConnection {
                ip: "127.0.0.1".into(),
                port: 2009,
                interface_type: InterfaceType::Tcp,
                connected: true,
                reconnecting: false,
                control_state: 1,
                device_name: None,
            });
        }
        for index in 0..h.profile.dashboards.len() {
            if !h.profile.dashboards[index].bundled() {
                continue;
            }
            h.pane.dashboard = index;
            h.frame(vec![]);
            super::widgets::fits::take();
            h.frame(vec![]);
            for (name, fit, size) in super::widgets::fits::take() {
                if fit.y > size.y + 0.5 {
                    overflowing.push(format!(
                        "{name} in {}: content needs {:.0} px of height, box is {:.0}",
                        h.profile.dashboards[index].name, fit.y, size.y
                    ));
                }
                if fit.x > size.x + 0.5 {
                    overflowing.push(format!(
                        "{name} in {}: content needs {:.0} px of width, box is {:.0}",
                        h.profile.dashboards[index].name, fit.x, size.x
                    ));
                }
            }
        }
    }
    overflowing.sort();
    overflowing.dedup();
    assert!(overflowing.is_empty(), "{}", overflowing.join("\n"));
}

fn connect(h: &mut Harness, control: bool) {
    h.session.connection = Some(DeviceConnection {
        ip: "127.0.0.1".into(),
        port: 2009,
        interface_type: InterfaceType::Tcp,
        connected: true,
        reconnecting: false,
        control_state: if control { 1 } else { 0 },
        device_name: None,
    });
}

#[test]
fn disabled_controls_say_why() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let reason =
        |h: &Harness, editing, writable| super::widgets::blocked(&h.session, editing, writable);
    assert!(reason(&h, false, true).unwrap().contains("Connect"));
    connect(&mut h, false);
    assert!(reason(&h, false, true).unwrap().contains("Take Control"));
    connect(&mut h, true);
    assert!(reason(&h, true, true).unwrap().contains("Leave Edit"));
    assert!(reason(&h, false, false).unwrap().contains("read-only"));
    assert_eq!(reason(&h, false, true), None);
}

#[test]
fn choosing_an_entry_fills_the_unit_from_the_map() {
    let h = Harness::new(PaneKind::Dashboard);
    let space = Space::Register;
    let entries = h.profile.entries(space);
    let with_unit = entries.iter().find(|e| {
        h.profile
            .metadata(space, &e.name)
            .is_some_and(|m| !m.unit.trim().is_empty())
    });
    let without = entries
        .iter()
        .find(|e| {
            h.profile
                .metadata(space, &e.name)
                .is_none_or(|m| m.unit.trim().is_empty())
        })
        .unwrap();
    let mut w = Widget::new(WidgetKind::ValueRead);
    w.unit = "typed".into();
    w.binding = Some(Binding::new(space, without));
    super::widgets::fill_unit(&mut w, &h.profile);
    assert_eq!(w.unit, "", "no unit in the map leaves the field empty");
    if let Some(e) = with_unit {
        w.binding = Some(Binding::new(space, e));
        super::widgets::fill_unit(&mut w, &h.profile);
        assert_eq!(
            w.unit,
            h.profile.metadata(space, &e.name).unwrap().unit.trim()
        );
    }
}

#[test]
fn widgets_keep_their_size_and_width_while_writing() {
    use session::{OutcomeStatus, WriteOutcome};
    let mut h = Harness::new(PaneKind::Dashboard);
    connect(&mut h, true);
    let e = h
        .profile
        .entries(Space::Register)
        .into_iter()
        .find(|e| e.writable)
        .unwrap();
    let mut write = Widget::new(WidgetKind::ValueWrite);
    write.binding = Some(Binding::new(Space::Register, &e));
    write.width = 120.;
    write.height = 80.;
    write.position = Some([0., 0.]);
    let mut matrix = Widget::new(WidgetKind::StatusMatrix);
    matrix.binding = Some(Binding::new(Space::Register, &e));
    matrix.bit_count = 16;
    matrix.position = Some([0., 100.]);
    let mut large = matrix.clone();
    large.id = "large".into();
    large.text_size = 2.;
    large.position = Some([320., 100.]);
    h.profile.dashboards[0].widgets = vec![write, matrix, large];
    let measure = |h: &mut Harness| {
        h.frame(vec![]);
        super::widgets::fits::take();
        h.frame(vec![]);
        super::widgets::fits::take()
    };
    let before = measure(&mut h);
    assert!(
        before[0].1.x <= 120. + 1.,
        "Value Write fits 120 px: {:?}",
        before[0]
    );
    let (normal, double) = (before[1].1.y, before[2].1.y);
    assert!(
        double > normal * 1.3,
        "a Status Matrix at 200 % is much taller: {normal} {double}"
    );
    h.session.writes.insert(
        (Space::Register, e.address),
        WriteOutcome {
            sent_at: 0.,
            status: OutcomeStatus::Sending,
            acked_at: None,
            refusal: None,
        },
    );
    let after = measure(&mut h);
    assert_eq!(
        before[0].1, after[0].1,
        "a pending write does not resize the widget"
    );
}
#[test]
fn write_fields_outline_unsent_refused_and_mismatched_values() {
    use session::{OutcomeStatus, WriteOutcome};
    use write_field::{attention, Sent, State, Target};
    let mut h = Harness::new(PaneKind::Registers);
    let entry: Entry = h.profile.entry_at(Space::Register, 10).unwrap().clone();
    let target = Target {
        space: Space::Register,
        entry: &entry,
        meta: None,
        format: DisplayFormat::Native,
        confirm: false,
        initial: "",
    };
    let key = (Space::Register, 10);
    let now = crate::communicator::now_ms();
    let role = |h: &Harness, state: &State| attention(&h.session, &target, state).map(|n| n.0);
    let mut state = State {
        text: "500".into(),
        sent: None,
        refocus: false,
    };
    assert_eq!(role(&h, &state), Some(Role::Warn), "typed but not sent");
    state.sent = Some(Sent {
        text: "500".into(),
        raw: 500,
        at: now,
    });
    assert_eq!(
        role(&h, &state),
        Some(Role::Warn),
        "a declined confirmation leaves the value unsent"
    );
    let outcome = |status, acked_at| WriteOutcome {
        sent_at: now,
        status,
        acked_at,
        refusal: None,
    };
    h.session
        .writes
        .insert(key, outcome(OutcomeStatus::Sending, None));
    assert_eq!(role(&h, &state), None, "sending");
    h.session
        .writes
        .insert(key, outcome(OutcomeStatus::Refused, None));
    assert_eq!(role(&h, &state), Some(Role::Error), "refused");
    h.session.writes.get_mut(&key).unwrap().refusal = Some(-10);
    let note = attention(&h.session, &target, &state).unwrap().1;
    assert!(
        note.starts_with("Refused: the device does not permit this value. "),
        "{note}"
    );
    h.session
        .writes
        .insert(key, outcome(OutcomeStatus::Unknown, None));
    assert_eq!(role(&h, &state), Some(Role::Warn), "no acknowledgement");
    h.session
        .writes
        .insert(key, outcome(OutcomeStatus::Confirmed, Some(now + 1.)));
    let read = |h: &mut Harness, value: i32, timestamp: f64| {
        h.session.readings.insert(
            key,
            RegisterData {
                address: 10,
                name: entry.name.clone(),
                value,
                valid: true,
                timestamp,
            },
        );
    };
    read(&mut h, 480, now + 0.5);
    assert_eq!(role(&h, &state), None, "a reading from before the ack");
    read(&mut h, 500, now + 2.);
    assert_eq!(role(&h, &state), None, "read back as sent");
    read(&mut h, 480, now + 3.);
    let note = attention(&h.session, &target, &state).unwrap();
    assert_eq!(note.0, Role::Error, "the device holds another value");
    assert!(
        note.1.contains("500") && note.1.contains("480"),
        "{}",
        note.1
    );
    state.text = "600".into();
    assert_eq!(role(&h, &state), Some(Role::Warn), "edited after sending");
    state.text.clear();
    assert_eq!(role(&h, &state), None, "an empty field needs nothing");
}
#[test]
fn widgets_fitted_to_their_content_never_scroll() {
    // "Fit contents" sizes a widget to the size it records; at that size the
    // content must fit its viewport exactly, in view and edit mode.
    let mut h = Harness::new(PaneKind::Dashboard);
    connect(&mut h, true);
    // The showcase has every kind, bound to its own Profile's entries.
    h.profile = default_profiles()
        .into_iter()
        .find(|p| p.dashboards.iter().any(|d| d.name == "Widget showcase"))
        .unwrap();
    let index = h
        .profile
        .dashboards
        .iter()
        .position(|d| d.name == "Widget showcase")
        .unwrap();
    let mut showcase = h.profile.dashboards.remove(index);
    // Built-in dashboards are read-only; edit a copy.
    showcase.id = "test-showcase".into();
    h.profile.dashboards.insert(0, showcase);
    h.pane.dashboard = 0;
    let mut problems = vec![];
    for editing in [false, true] {
        h.pane.editing = editing;
        h.pane.dashboard_draft = None;
        // Fit every widget, innermost first, until the sizes settle.
        for _ in 0..4 {
            h.frame(vec![]);
            super::widgets::fits::take();
            h.frame(vec![]);
            let fits = super::widgets::fits::take();
            fn apply(widgets: &mut [Widget], fits: &[(String, egui::Vec2, egui::Vec2)]) {
                for w in widgets {
                    apply(&mut w.children, fits);
                    let name = format!("{:?} \"{}\"", w.kind, w.label);
                    if let Some((_, fit, _)) = fits.iter().find(|f| f.0 == name) {
                        w.width = fit.x.ceil().max(120.);
                        w.height = fit.y.ceil().max(w.kind.min_height());
                    }
                }
            }
            let widgets = match h.pane.dashboard_draft.as_mut() {
                Some(d) => &mut d.widgets,
                None => &mut h.profile.dashboards[0].widgets,
            };
            apply(widgets, &fits);
        }
        super::widgets::fits::take_scrolls();
        h.frame(vec![]);
        // In edit mode a hovered widget shows its edit controls; hover across
        // the canvas so nested widgets show theirs too.
        if editing {
            for y in (0..1000).step_by(40) {
                for x in (0..1400).step_by(60) {
                    h.frame(vec![egui::Event::PointerMoved(egui::pos2(
                        x as f32, y as f32,
                    ))]);
                }
            }
        }
        for (name, content, viewport) in super::widgets::fits::take_scrolls() {
            if content.x > viewport.x + 0.5 || content.y > viewport.y + 0.5 {
                problems.push(format!(
                    "{name} (editing: {editing}): content {content:?} in viewport {viewport:?}"
                ));
            }
        }
    }
    problems.sort();
    problems.dedup();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn bit_mask_dropdowns_rewrite_only_their_bits() {
    let mut h = Harness::new(PaneKind::Dashboard);
    let e = h
        .profile
        .entries(Space::Register)
        .into_iter()
        .find(|e| e.writable && e.data_type != DataType::Float)
        .expect("a writable integer register");
    let mut w = Widget::new(WidgetKind::Dropdown);
    w.label = "Cal input".into();
    w.binding = Some(Binding::new(Space::Register, &e));
    w.bit_mask = 1 << 9;
    w.confirm = true;
    w.options = vec![
        ValueLabel {
            value: "0".into(),
            label: "Ref 2.5 V".into(),
        },
        ValueLabel {
            value: "1".into(),
            label: "Ref GND".into(),
        },
    ];
    h.profile.dashboards[0].widgets = vec![w];
    connect(&mut h, true);
    let key = (Space::Register, e.address);
    let now = crate::communicator::now_ms();
    h.session.readings.insert(
        key,
        RegisterData {
            address: e.address,
            name: e.name.clone(),
            value: 0x05FE,
            valid: true,
            timestamp: now,
        },
    );
    // Bit 9 clear names the first option, whatever the other bits hold.
    h.click("Ref 2.5 V");
    h.click("Ref GND");
    let Some((_, Action::Write(space, address, value))) = h.session.confirm.take() else {
        panic!("choosing an option asks to write");
    };
    assert_eq!((space, address), key);
    assert_eq!(value, 0x07FE, "only bit 9 changes: {value:#X}");

    // Until the device reads back an earlier write, the field has no
    // trustworthy base and the options stay disabled.
    h.session.writes.insert(
        key,
        session::WriteOutcome {
            sent_at: now,
            status: session::OutcomeStatus::Confirmed,
            acked_at: Some(now + 1.),
            refusal: None,
        },
    );
    h.click("Ref 2.5 V");
    h.click("Ref GND");
    assert!(
        h.session.confirm.is_none(),
        "stale base must not be written"
    );
}

#[test]
fn linked_plots_share_time_settings_and_crosshair() {
    let mut h = Harness::new(PaneKind::Plot);
    let e = h.profile.entries(Space::Register)[0].clone();
    h.series.push(PlotSeries {
        id: "state".into(),
        binding: Binding::new(Space::Register, &e),
        enabled: true,
    });
    let now = crate::communicator::now_ms() / 1000.;
    h.session.histories.insert(
        (Space::Register, e.address),
        (0..50)
            .map(|i| [now - 5. + i as f64 * 0.1, i as f64])
            .collect(),
    );
    let mut panes = [0, 1, 2].map(|i| {
        let mut p = Pane::new(PaneKind::Plot);
        p.id = format!("plot-{i}");
        p.plot_series = vec!["state".into()];
        p
    });
    // Three Plots side by side in one pass, as the dock draws them.
    let pass = |h: &mut Harness, panes: &mut [Pane; 3], events| {
        h.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(2400., 800.),
            )),
            time: Some(h.time),
            events,
            ..Default::default()
        };
        let mut out = h.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.columns(3, |columns| {
                    for (ui, pane) in columns.iter_mut().zip(panes.iter_mut()) {
                        let (mut moved, mut added) = (vec![], vec![]);
                        let mut viewer = panes::Viewer {
                            session: &mut h.session,
                            profile: &mut h.profile,
                            prefs: &h.prefs,
                            series: &mut h.series,
                            moved: &mut moved,
                            added: &mut added,
                            window_id: "test",
                            destinations: &[],
                        };
                        let id = pane.id.clone();
                        ui.push_id(id, |ui| egui_dock::TabViewer::ui(&mut viewer, ui, pane));
                    }
                });
            });
        });
        out.textures_delta.clear();
        out
    };
    // Where `label` is drawn in Plot `column`.
    let find = |out: &egui::FullOutput, column: usize, label: &str| {
        out.shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                _ => None,
            })
            .find(|pos| (pos.x / 800.) as usize == column)
    };
    let click = |h: &mut Harness, panes: &mut [Pane; 3], column: usize, label: &str| {
        pass(h, panes, vec![]);
        let out = pass(h, panes, vec![]);
        let pos = find(&out, column, label)
            .unwrap_or_else(|| panic!("No control named {label} in Plot {column}"));
        pass(
            h,
            panes,
            vec![egui::Event::PointerMoved(pos), pointer_button(pos, true)],
        );
        pass(h, panes, vec![pointer_button(pos, false)]);
    };

    click(&mut h, &mut panes, 0, "Link time");
    assert!(panes[0].plot_linked, "the tick links the Plot");
    // A pause and window chosen in one linked Plot reach the others.
    click(&mut h, &mut panes, 0, "Pause");
    let frozen = panes[0].frozen.expect("paused");
    click(&mut h, &mut panes, 0, "Window: 1 min");
    click(&mut h, &mut panes, 0, "30 s");
    assert_eq!(panes[0].plot_span, 30.);
    click(&mut h, &mut panes, 1, "Link time");
    assert_eq!(
        (panes[1].frozen, panes[1].plot_span),
        (Some(frozen), 30.),
        "joining adopts the group's settings"
    );
    assert_eq!(
        (panes[2].frozen, panes[2].plot_span),
        (None, 0.),
        "an unlinked Plot stays apart"
    );
    // Unpausing the second Plot unpauses the first.
    click(&mut h, &mut panes, 1, "Pause");
    pass(&mut h, &mut panes, vec![]);
    assert_eq!((panes[0].frozen, panes[1].frozen), (None, None));

    // Hovering one linked Plot shows the read-out in the other linked Plot,
    // not in the unlinked one.
    pass(&mut h, &mut panes, vec![]);
    let resting = pass(&mut h, &mut panes, vec![]);
    let names = |out: &egui::FullOutput, column: usize| {
        out.shapes
            .iter()
            .filter(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    t.galley.text() == e.name && (t.pos.x / 800.) as usize == column
                }
                _ => false,
            })
            .count()
    };
    let plot_centre = egui::pos2(400., 500.);
    pass(
        &mut h,
        &mut panes,
        vec![egui::Event::PointerMoved(plot_centre)],
    );
    let hovered = pass(&mut h, &mut panes, vec![]);
    assert!(
        names(&hovered, 1) > names(&resting, 1),
        "linked Plot shows the read-out"
    );
    assert_eq!(
        names(&hovered, 2),
        names(&resting, 2),
        "unlinked Plot does not"
    );

    // Cursors placed in one linked Plot appear in the other.
    click(&mut h, &mut panes, 0, "View");
    click(&mut h, &mut panes, 0, "Cursors");
    pass(&mut h, &mut panes, vec![]);
    assert!(panes[0].cursors.is_some());
    assert_eq!(panes[1].cursors, panes[0].cursors, "linked cursors");
    assert_eq!(panes[2].cursors, None, "unlinked Plot has none");
}

#[test]
fn plot_stats_use_every_sample_in_the_span() {
    use super::panes::stats;
    let h: std::collections::VecDeque<[f64; 2]> = (0..10).map(|i| [i as f64, i as f64]).collect();
    let s = stats(&h, 2., 5., None).unwrap();
    assert_eq!(
        (s.count, s.last, s.min, s.max, s.mean),
        (4, 5., 2., 5., 3.5)
    );
    assert!((s.std_dev - 1.25_f64.sqrt()).abs() < 1e-12);
    // Engineering scaling applies before the statistics.
    let s = stats(&h, 0., 1., Some((2., 10.))).unwrap();
    assert_eq!((s.min, s.max, s.mean), (10., 12., 11.));
    assert!(stats(&h, 20., 30., None).is_none(), "nothing in the span");
    // A tiny spread on a large value keeps its precision.
    let big: std::collections::VecDeque<[f64; 2]> = (0..1000)
        .map(|i| [i as f64, 1e9 + if i % 2 == 0 { 0.001 } else { -0.001 }])
        .collect();
    let s = stats(&big, 0., 1000., None).unwrap();
    // 1e9 ± 0.001 is stored to about 1e-7, so that is the spread recorded.
    assert!((s.std_dev - 0.001).abs() < 1e-6, "{}", s.std_dev);
}

/// A Plot of two traces with five seconds of samples; returns the entries.
fn stats_harness() -> (Harness, Vec<Entry>, f64) {
    let mut h = Harness::new(PaneKind::Plot);
    let entries: Vec<Entry> = h.profile.entries(Space::Register)[..2].to_vec();
    let now = crate::communicator::now_ms() / 1000.;
    for (i, e) in entries.iter().enumerate() {
        let id = format!("trace-{i}");
        h.series.push(PlotSeries {
            id: id.clone(),
            binding: Binding::new(Space::Register, e),
            enabled: true,
        });
        h.pane.plot_series.push(id);
        h.session.histories.insert(
            (Space::Register, e.address),
            (0..50)
                .map(|n| [now - 5. + n as f64 * 0.1, (n + 100 * i) as f64])
                .collect(),
        );
    }
    h.pane.auto = true;
    (h, entries, now)
}
/// How often `text` is drawn in the statistics table, below its header.
fn count_text(out: &egui::FullOutput, text: &str) -> usize {
    let top = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Trace" => Some(t.pos.y),
            _ => None,
        })
        .unwrap_or(f32::INFINITY);
    out.shapes
        .iter()
        .filter(|s| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text && t.pos.y >= top)
        })
        .count()
}

#[test]
fn sigma_on_a_trace_puts_it_in_the_stats_table() {
    let (mut h, _, _) = stats_harness();
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_text(&out, "Peak-to-peak"), 0, "off by default");
    assert_eq!(count_all(&out, "Σ"), 0, "no Σ without Stats");
    h.click("View");
    h.click("Stats");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Σ"), 2, "a Σ beside each trace");
    assert_eq!(count_text(&out, "Peak-to-peak"), 1);
    // Trace 0 runs 0..49 and trace 1 100..149.
    assert_eq!(
        count_text(&out, "49.000000"),
        4,
        "current, max and peak-to-peak of trace 1, peak-to-peak of trace 2"
    );
    assert_eq!(
        count_text(&out, "149.000000"),
        2,
        "current and max of trace 2"
    );
    let name = h.series[1].binding.name.clone();
    assert_eq!(count_text(&out, &name), 1, "trace 2 has a row");

    // Σ off: the trace leaves the table altogether.
    h.click_nth("Σ", 1);
    assert_eq!(h.pane.stats_hidden, vec!["trace-1"]);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_text(&out, &name), 0, "no row for trace 2");
    assert_eq!(count_text(&out, "149.000000"), 0);
    assert_eq!(count_text(&out, "49.000000"), 3, "trace 1 untouched");

    // With every Σ off the table says how to bring rows back.
    h.click_nth("Σ", 0);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(
        count_all(&out, "Turn on Σ beside a trace to show its statistics."),
        1
    );
    h.click_nth("Σ", 1);
    assert_eq!(h.pane.stats_hidden, vec!["trace-0"], "Σ on again");
}

/// How often `text` is drawn anywhere.
fn count_all(out: &egui::FullOutput, text: &str) -> usize {
    out.shapes
        .iter()
        .filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text))
        .count()
}

#[test]
fn cursors_switch_stats_to_their_span_and_drag() {
    let (mut h, _, now) = stats_harness();
    h.pane.plot_stats = true;
    h.click("View · 1 on");
    h.click("Cursors");
    let [a, b] = h.pane.cursors.expect("cursors placed in view");
    assert!(a < b);
    // Cursors over samples 11..=20 of each trace; A sits nearest sample 10.
    h.pane.cursors = Some([now - 4. + 0.05, now - 3. + 0.05]);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_text(&out, "At A"), 1, "cursor columns");
    assert_eq!(
        count_text(&out, "10.000000"),
        3,
        "trace 1 at A, and B − A of each trace"
    );
    assert_eq!(count_text(&out, "10"), 2, "samples of each trace");
    assert_eq!(count_text(&out, "110.000000"), 1, "trace 2 at A");
    assert_eq!(
        count_text(&out, "111.000000"),
        1,
        "trace 2 minimum in the span"
    );

    // Drag cursor A by its line.
    let label = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "A" => Some(t.pos),
            _ => None,
        })
        .expect("cursor A label");
    let on_line = egui::pos2(label.x - 4., label.y - 60.);
    let before = h.pane.cursors.unwrap()[0];
    h.frame(vec![egui::Event::PointerMoved(on_line)]);
    h.frame(vec![pointer_button(on_line, true)]);
    let to = on_line + egui::vec2(80., 0.);
    h.frame(vec![egui::Event::PointerMoved(to)]);
    h.frame(vec![pointer_button(to, false)]);
    let after = h.pane.cursors.unwrap()[0];
    assert!(after > before + 0.1, "A moved right: {before} → {after}");
    // The view itself did not pan.
    assert!(h.pane.auto, "still following live");
}

#[test]
fn stats_columns_fill_the_pane_and_hold_their_width() {
    let (mut h, entries, now) = stats_harness();
    h.pane.plot_stats = true;
    h.prefs.stats_decimals = 3;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_text(&out, "149.000"), 2, "three decimals");
    let header_x = |out: &egui::FullOutput, text: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos.x + t.galley.size().x)
                }
                _ => None,
            })
            .unwrap()
    };
    let samples = header_x(&out, "Samples");
    assert!(samples > 1300., "the table fills the pane: {samples}");
    let max = header_x(&out, "Max");

    // Much larger values keep the columns where they were.
    h.session.histories.insert(
        (Space::Register, entries[1].address),
        (0..50)
            .map(|n| [now - 5. + n as f64 * 0.1, -1_234_567.0 * n as f64])
            .collect(),
    );
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(header_x(&out, "Max"), max);
    assert_eq!(header_x(&out, "Samples"), samples);

    // A narrow pane keeps fewer decimals, never below two.
    h.prefs.stats_decimals = 10;
    h.width = 420.;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let decimals: Vec<usize> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => t
                .galley
                .text()
                .strip_prefix("49.")
                .filter(|d| d.chars().all(|c| c == '0'))
                .map(str::len),
            _ => None,
        })
        .collect();
    assert!(!decimals.is_empty(), "trace 1 values shown");
    assert!(
        decimals.iter().all(|&d| (2..10).contains(&d)),
        "fewer decimals when narrow: {decimals:?}"
    );
}

#[test]
fn write_fields_keep_focus_to_send_again() {
    let mut h = Harness::new(PaneKind::Dashboard);
    connect(&mut h, true);
    let e = h
        .profile
        .entries(Space::Register)
        .into_iter()
        .find(|e| e.writable && e.data_type != DataType::Float)
        .unwrap();
    let mut write = Widget::new(WidgetKind::ValueWrite);
    write.id = "vw".into();
    write.binding = Some(Binding::new(Space::Register, &e));
    write.value = String::new();
    h.profile.dashboards[0].widgets = vec![write];
    let field = egui::Id::unique(("value-write", "vw")).with("edit");
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    let focused = |h: &Harness| h.ctx.memory(|m| m.focused()) == Some(field);
    h.frame(vec![]);
    h.ctx.memory_mut(|m| m.request_focus(field));
    h.frame(vec![]);
    assert!(focused(&h));

    // Without confirmation: sent, and the field is ready for the next value.
    h.frame(vec![egui::Event::Text("5".into()), enter.clone()]);
    let first = h.session.writes[&(Space::Register, e.address)].sent_at;
    h.frame(vec![]);
    assert!(focused(&h), "focus returns after Enter");
    std::thread::sleep(std::time::Duration::from_millis(2));
    h.frame(vec![egui::Event::Text("7".into()), enter.clone()]);
    let second = h.session.writes[&(Space::Register, e.address)].sent_at;
    assert!(second > first, "the new value is sent too");

    // With confirmation: the field waits for the dialog, then takes focus.
    h.profile.dashboards[0].widgets[0].confirm = true;
    h.frame(vec![]);
    h.frame(vec![egui::Event::Text("9".into()), enter.clone()]);
    let (message, _) = h.session.confirm.clone().expect("asks first");
    assert!(message.contains("579"), "{message}");
    h.frame(vec![]);
    assert!(!focused(&h), "nothing types behind the dialog");
    h.session.confirm = None;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(focused(&h), "editable again after the dialog");
    h.frame(vec![egui::Event::Text("1".into()), enter]);
    assert!(h.session.confirm.is_some(), "and sendable again");
}

#[test]
fn moving_average_covers_the_span_and_starts_with_the_data() {
    use super::panes::averaged;
    let h: std::collections::VecDeque<[f64; 2]> = (0..10).map(|i| [i as f64, i as f64]).collect();
    // Each point averages it and up to three samples before it, including
    // samples before the span.
    let a = averaged(&h, 5., 7., 4, None);
    assert_eq!(a, vec![[5., 3.5], [6., 4.5], [7., 5.5]]);
    // Samples before the first full window give no point.
    assert!(averaged(&h, 0., 2., 4, None).is_empty());
    let a = averaged(&h, 0., 4., 4, None);
    assert_eq!(a, vec![[3., 1.5], [4., 2.5]]);
    assert!(
        averaged(&h, 0., 9., 11, None).is_empty(),
        "fewer samples than the window"
    );
    assert_eq!(
        averaged(&h, 0., 1., 1, None),
        vec![[0., 0.], [1., 1.]],
        "a window of one"
    );
    // Engineering scaling applies to the average.
    let a = averaged(&h, 9., 9., 2, Some((10., 1.)));
    assert_eq!(a, vec![[9., 86.]]);
}

#[test]
fn averaged_traces_draw_and_list_what_is_shown() {
    let (mut h, entries, _) = stats_harness();
    h.pane.plot_stats = true;
    h.pane.trace_average.insert("trace-0".into(), 4);
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let avg = format!("{} · avg 4", entries[0].name);
    let raw = format!("{} · raw", entries[0].name);
    assert!(
        count_all(&out, &avg) >= 2,
        "legend and stats row name the average"
    );
    assert_eq!(count_all(&out, &raw), 0, "raw line hidden by default");
    assert_eq!(
        count_all(&out, "avg 4"),
        1,
        "the trace row shows the window"
    );
    // Trace 0 is 0..49: the average's current value is (46+47+48+49)/4.
    // The first full window is 0..=3, so the average starts at 1.5 and its
    // peak-to-peak is 46.
    assert_eq!(
        count_text(&out, "47.500000"),
        2,
        "current and max of the average"
    );
    assert_eq!(count_text(&out, "1.500000"), 1, "min of the average");
    assert_eq!(
        count_text(&out, "46.000000"),
        1,
        "peak-to-peak of the average"
    );
    assert_eq!(
        count_text(&out, "47"),
        1,
        "its samples: 50 less the first 3"
    );

    h.pane.show_raw = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert!(count_all(&out, &raw) >= 2, "raw line and its stats row");
    assert_eq!(
        count_text(&out, "49.000000"),
        4,
        "raw current, max and peak-to-peak, and trace 2 peak-to-peak"
    );
    assert_eq!(count_text(&out, "47.500000"), 2, "average still listed");
    // An averaged trace adds Show raw to the View menu.
    h.click("View · 2 on");
    h.frame(vec![]);
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Show raw"), 1);
}

#[test]
fn restoring_a_moved_value_warns_then_writes_it() {
    use super::values::{plan, Dialog, SavedValue, ValuesFile};
    let mut h = Harness::new(PaneKind::Registers);
    connect(&mut h, true);
    let e = h
        .profile
        .entries(Space::Register)
        .into_iter()
        .find(|e| e.writable && e.data_type != DataType::Float)
        .unwrap();
    let file = ValuesFile {
        dshub_values: 1,
        profile: h.profile.name.clone(),
        space: Space::Register,
        saved: "earlier".into(),
        board_type: None,
        entries: vec![SavedValue {
            name: e.name.clone(),
            address: e.address + 40,
            data_type: e.data_type,
            raw: 7,
            value: "7".into(),
            unit: String::new(),
        }],
    };
    let mut rows = plan(&file, &h.profile.entries(Space::Register));
    assert!(!rows[0].selected, "moved values start unticked");
    rows[0].selected = true;
    h.pane.values = Some(Dialog::Preview {
        file,
        rows,
        filter: String::new(),
    });
    h.click("Restore 1 (1 changed)");
    assert!(
        matches!(h.pane.values, Some(Dialog::Warning { .. })),
        "warned before anything is sent"
    );
    assert!(h.session.writes.is_empty());
    h.click("Restore anyway");
    assert!(matches!(h.pane.values, Some(Dialog::Restoring { .. })));
    let outcome = &h.session.writes[&(Space::Register, e.address)];
    assert_eq!(
        outcome.status,
        session::OutcomeStatus::Sending,
        "written to the current address"
    );
}

#[test]
fn a_hold_in_one_window_is_not_reset_by_another() {
    use super::controls::hold_progress;
    let ctx = egui::Context::default();
    let button = egui::Id::unique("confirm-device-action").with("hold-button");
    let main = button.with(("hold", egui::ViewportId::ROOT));
    let daughter = button.with(("hold", egui::ViewportId::from_hash_of("daughter")));
    // Held in the main window while the daughter window draws the same
    // dialog, not pressed, on every pass.
    let mut done = false;
    for frame in 0..100 {
        let now = frame as f64 * 0.02;
        if hold_progress(&ctx, main, true, now, 1.5) == Some(1.) {
            done = true;
            break;
        }
        assert_eq!(hold_progress(&ctx, daughter, false, now, 1.5), None);
    }
    assert!(done, "the hold completes after 1.5 s");
    // A completed hold starts again from zero.
    assert_eq!(hold_progress(&ctx, main, true, 10., 1.5), Some(0.));
    // One shared key, as before the fix, never completes.
    let shared = button.with("hold");
    for frame in 0..100 {
        let now = frame as f64 * 0.02;
        assert_ne!(hold_progress(&ctx, shared, true, now, 1.5), Some(1.));
        hold_progress(&ctx, shared, false, now, 1.5);
    }
}

#[test]
fn holding_confirm_sends_a_critical_command() {
    let mut h = Harness::new(PaneKind::Overview);
    connect(&mut h, true);
    h.session.confirm = Some(("Send Reset?".into(), Action::Command(5, 0)));
    h.session.confirm_hold = true;
    let pass = |h: &mut Harness, events: Vec<egui::Event>| {
        h.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            time: Some(h.time),
            events,
            ..Default::default()
        };
        let mut out = h.ctx.run_ui(input, |ui| {
            super::confirm_modal(ui.ctx(), &mut h.session);
        });
        out.textures_delta.clear();
        out
    };
    pass(&mut h, vec![]);
    let out = pass(&mut h, vec![]);
    let button = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Hold to confirm" => {
                Some(t.pos + t.galley.size() / 2.)
            }
            _ => None,
        })
        .expect("hold button");
    pass(
        &mut h,
        vec![
            egui::Event::PointerMoved(button),
            pointer_button(button, true),
        ],
    );
    for _ in 0..20 {
        pass(&mut h, vec![]);
    }
    assert!(h.session.confirm.is_some(), "not yet after one second");
    for _ in 0..20 {
        pass(&mut h, vec![]);
    }
    assert!(h.session.confirm.is_none(), "held 2 s: confirmed");
    assert!(h.session.commands.contains_key(&5), "and sent");
}

#[test]
fn the_crosshair_marks_the_pointer_time_and_height() {
    let (mut h, _, _) = stats_harness();
    // Full-height and full-width one-pixel crosshair segments.
    let lines = |out: &egui::FullOutput| {
        let (mut vertical, mut horizontal) = (vec![], vec![]);
        for shape in &out.shapes {
            if let egui::Shape::LineSegment { points: [a, b], .. } = &shape.shape {
                if (a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() > 300. {
                    vertical.push(a.x);
                }
                if (a.y - b.y).abs() < 0.1 && (a.x - b.x).abs() > 900. {
                    horizontal.push(a.y);
                }
            }
        }
        (vertical, horizontal)
    };
    h.frame(vec![]);
    let (_, resting) = lines(&h.frame(vec![]));
    let pointer = egui::pos2(700., 450.);
    h.frame(vec![egui::Event::PointerMoved(pointer)]);
    let (vertical, horizontal) = lines(&h.frame(vec![]));
    assert!(
        vertical.iter().any(|x| (x - pointer.x).abs() < 1.),
        "{vertical:?}"
    );
    assert!(
        horizontal.iter().any(|y| (y - pointer.y).abs() < 1.) && !resting.contains(&pointer.y),
        "a horizontal line at the pointer: {horizontal:?}"
    );
}

#[test]
fn typed_plot_windows_read_in_hours_minutes_and_seconds() {
    use super::panes::parse_span;
    assert_eq!(parse_span("90"), Some(90.));
    assert_eq!(parse_span("45 min"), Some(2700.));
    assert_eq!(parse_span("2h"), Some(7200.));
    assert_eq!(parse_span("1 h 30 min"), Some(5400.));
    assert_eq!(parse_span("1.5 h"), Some(5400.));
    assert_eq!(parse_span("2 Hours 5 m 10 s"), Some(7510.));
    assert_eq!(parse_span("7 days"), Some(604800.));
    for bad in ["", "abc", "10 parsecs", "0", "8 d", "h"] {
        assert_eq!(parse_span(bad), None, "{bad:?}");
    }
}

#[test]
fn history_keeps_what_the_longest_plot_window_shows() {
    use session::trim_history;
    let mut h: std::collections::VecDeque<[f64; 2]> = (0..100).map(|i| [i as f64, 0.]).collect();
    // A 10-sample minimum, but a window back to t = 30 keeps 70.
    trim_history(&mut h, 10, 30.);
    assert_eq!((h.len(), h[0][0]), (70, 30.));
    // Without a window the minimum applies.
    trim_history(&mut h, 10, f64::INFINITY);
    assert_eq!((h.len(), h[0][0]), (10, 90.));
}

#[test]
fn plot_windows_apply_to_the_view_and_can_be_typed() {
    let (mut h, _, _) = stats_harness();
    h.pane.auto = false;
    let visible = |h: &Harness| {
        let id = egui::Id::unique((&h.pane.id, "visible-range"));
        h.ctx.data(|d| d.get_temp::<[f64; 2]>(id)).unwrap()
    };
    h.frame(vec![]);
    h.frame(vec![]);
    // Not following, a chosen window still sets the view's width.
    h.click("Window: 1 min");
    h.click("10 s");
    h.frame(vec![]);
    let [from, to] = visible(&h);
    assert!((to - from - 10.).abs() < 0.5, "10 s shown: {}", to - from);
    assert_eq!(h.pane.plot_span, 10.);

    // A typed window: "2 min".
    h.frame(vec![]);
    let field = egui::Id::unique((&h.pane.id, "custom-window"));
    h.click("Custom");
    h.frame(vec![
        egui::Event::Text("2 min".into()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
    ]);
    h.frame(vec![]);
    assert_eq!(h.pane.plot_span, 120., "typed window applied");
    assert_eq!(
        h.ctx.data(|d| d.get_temp::<String>(field)),
        Some(String::new())
    );
    let [from, to] = visible(&h);
    assert!((to - from - 120.).abs() < 1., "2 min shown: {}", to - from);
    assert_eq!(super::panes::MAX_SPAN, 604800.);
}

#[test]
fn plot_sampling_is_separate_and_carried_over_from_older_settings() {
    // Settings saved before plots had their own sampling time.
    let old: Preferences = serde_json::from_str(r#"{"poll_ms": 250}"#).unwrap();
    assert_eq!((old.poll_ms, old.plot_poll_ms), (250, 0));
    let mut saved = Saved {
        preferences: old,
        ..Default::default()
    };
    saved.migrate();
    assert_eq!(
        saved.preferences.plot_poll_ms, 250,
        "plots keep the rate they had"
    );
    saved.preferences.poll_ms = 1000;
    saved.migrate();
    assert_eq!(saved.preferences.plot_poll_ms, 250, "and stay separate");
    let defaults = Preferences::default();
    assert_eq!((defaults.poll_ms, defaults.plot_poll_ms), (500, 100));
}

#[test]
fn a_plot_can_set_its_own_sampling_time() {
    let (mut h, _, _) = stats_harness();
    h.prefs.plot_poll_ms = 200;
    h.frame(vec![]);
    h.click("Sampling: 200 ms");
    h.click("500 ms");
    assert_eq!(h.pane.plot_poll_ms, 500);
    h.click("Sampling: 500 ms");
    h.click("Preferences (200 ms)");
    assert_eq!(h.pane.plot_poll_ms, 0, "back to the Preferences time");
}

#[test]
fn recent_sample_spacing_is_measured_while_samples_arrive() {
    use super::panes::recent_spacing;
    let h: std::collections::VecDeque<[f64; 2]> =
        (0..30).map(|i| [100. + i as f64 * 0.1, 0.]).collect();
    let dt = recent_spacing(&h, 103.).unwrap();
    assert!((dt - 0.1).abs() < 1e-9, "{dt}");
    assert_eq!(recent_spacing(&h, 110.), None, "stopped arriving");
    let short: std::collections::VecDeque<[f64; 2]> = h.iter().take(4).copied().collect();
    assert_eq!(recent_spacing(&short, 100.4), None, "too few to tell");
}

#[test]
fn a_plot_says_when_it_samples_slower_than_asked() {
    let (mut h, _, _) = stats_harness();
    connect(&mut h, false);
    // The harness traces arrive every 100 ms.
    let warning = |h: &mut Harness| {
        h.frame(vec![]);
        let out = h.frame(vec![]);
        out.shapes.iter().any(
            |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().ends_with("≈ 100 ms")),
        )
    };
    h.pane.plot_poll_ms = 50;
    assert!(warning(&mut h), "50 ms asked, 100 ms received");
    h.pane.plot_poll_ms = 100;
    assert!(!warning(&mut h), "as asked");
    h.pane.plot_poll_ms = 500;
    assert!(!warning(&mut h), "faster than asked is not a warning");
}

#[test]
fn a_zoomed_plot_draws_only_what_is_visible() {
    let mut h = Harness::new(PaneKind::Plot);
    let now = crate::communicator::now_ms() / 1000.;
    // Eight noisy traces, so the last four are drawn dashed.
    for (i, e) in h.profile.entries(Space::Register)[..8]
        .to_vec()
        .iter()
        .enumerate()
    {
        let id = format!("trace-{i}");
        h.series.push(PlotSeries {
            id: id.clone(),
            binding: Binding::new(Space::Register, e),
            enabled: true,
        });
        h.pane.plot_series.push(id);
        h.session.histories.insert(
            (Space::Register, e.address),
            (0..600)
                .map(|n| [now - 60. + n as f64 * 0.1, ((n * 7 + i * 13) % 11) as f64])
                .collect(),
        );
    }
    h.pane.auto = false;
    let shapes = |out: &egui::FullOutput| out.shapes.len();
    h.frame(vec![]);
    let normal = shapes(&h.frame(vec![]));
    // Zoom in about 200 times over the plot's centre.
    let centre = egui::pos2(700., 500.);
    h.frame(vec![egui::Event::PointerMoved(centre)]);
    for _ in 0..4 {
        h.frame(vec![egui::Event::Zoom(4.)]);
    }
    let started = std::time::Instant::now();
    let zoomed = shapes(&h.frame(vec![]));
    let took = started.elapsed();
    // A dashed line on dense data, or a full line far outside the view,
    // gave hundreds of thousands of shapes and frames that took minutes.
    assert!(normal < 5000, "normal view: {normal} shapes");
    assert!(zoomed < 5000, "zoomed view: {zoomed} shapes");
    assert!(
        took < std::time::Duration::from_secs(1),
        "zoomed frame: {took:?}"
    );
}

#[test]
fn short_lines_past_the_fourth_trace_stay_dashed() {
    let mut h = Harness::new(PaneKind::Plot);
    let now = crate::communicator::now_ms() / 1000.;
    // Five flat traces: the fifth is dashed, and its line is short.
    for (i, e) in h.profile.entries(Space::Register)[..5]
        .to_vec()
        .iter()
        .enumerate()
    {
        let id = format!("trace-{i}");
        h.series.push(PlotSeries {
            id: id.clone(),
            binding: Binding::new(Space::Register, e),
            enabled: true,
        });
        h.pane.plot_series.push(id);
        h.session.histories.insert(
            (Space::Register, e.address),
            (0..600)
                .map(|n| [now - 60. + n as f64 * 0.1, i as f64])
                .collect(),
        );
    }
    h.pane.auto = true;
    h.frame(vec![]);
    let out = h.frame(vec![]);
    let dashes = out
        .shapes
        .iter()
        .filter(|s| {
            matches!(&s.shape, egui::Shape::LineSegment { points: [a, b], .. }
            if (a.y - b.y).abs() < 0.1 && (a.x - b.x).abs() < 8. && (a.x - b.x).abs() > 1.)
        })
        .count();
    assert!(dashes > 60, "the fifth trace is dashed: {dashes} dashes");
}

#[test]
fn a_dashboard_too_wide_for_its_pane_wraps_and_is_restored() {
    let widget = |x: f32, y: f32, width: f32| {
        let mut w = Widget::new(WidgetKind::ValueRead);
        w.position = Some([x, y]);
        w.width = width;
        w.height = 100.;
        w
    };
    // Two rows: 600 + 300 wide, then three of 300.
    let mut widgets = vec![
        widget(0., 0., 600.),
        widget(608., 0., 300.),
        widget(0., 108., 300.),
        widget(308., 108., 300.),
        widget(616., 108., 300.),
    ];
    let saved: Vec<_> = widgets.iter().map(|w| w.position).collect();
    let mut kept = vec![];
    // Wide enough: nothing moves.
    widgets::reflow(&mut widgets, 1000., &mut kept);
    assert!(kept.is_empty());
    // 650 wide: each widget keeps its size and wraps in reading order.
    widgets::reflow(&mut widgets, 650., &mut kept);
    let placed: Vec<_> = widgets.iter().map(|w| w.position.unwrap()).collect();
    assert_eq!(placed[0], [0., 0.]);
    assert_eq!(placed[1], [0., 108.], "too wide beside the first: next row");
    assert_eq!(placed[2], [308., 108.]);
    assert_eq!(placed[3], [0., 216.]);
    assert_eq!(placed[4], [308., 216.]);
    assert!(widgets
        .iter()
        .all(|w| w.position.unwrap()[0] + w.width <= 650.));
    assert_eq!(kept, saved, "the saved layout is kept to put back");
}

// Stable Plot curves (spec `docs/specs/Done/plot-stable-curves`): tests T1, T2,
// T3 and T5.

/// Random values that are the same in each run.
struct Noise(u64);
impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The lines that the Plot pane draws for one trace when its visible range
/// is `from..=to` in a plot of `width` pixels. Each item is one line.
fn drawn(
    h: &std::collections::VecDeque<[f64; 2]>,
    from: f64,
    to: f64,
    width: f64,
) -> Vec<Vec<[f64; 2]>> {
    let margin = (to - from) * 0.25;
    let raw = panes::window(h, from - margin, to + margin);
    let drawn = panes::thin(
        &raw,
        panes::column_width(to - from, width as f32),
        panes::gap_limit(&raw),
    );
    drawn.lines().map(<[_]>::to_vec).collect()
}

/// The lowest and the highest value of the lines in the column `c0..c1`:
/// the points in the column, and the lines where they cross its edges.
fn column_extent(lines: &[Vec<[f64; 2]>], c0: f64, c1: f64) -> Option<(f64, f64)> {
    let mut extent: Option<(f64, f64)> = None;
    let mut add = |v: f64| {
        extent = Some(extent.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
    };
    for line in lines {
        for p in line.iter().filter(|p| p[0] >= c0 && p[0] < c1) {
            add(p[1]);
        }
        for pair in line.windows(2) {
            let ([t0, v0], [t1, v1]) = (pair[0], pair[1]);
            for edge in [c0, c1] {
                if t0 < edge && edge < t1 {
                    add(v0 + (v1 - v0) * (edge - t0) / (t1 - t0));
                }
            }
        }
    }
    extent
}

#[test]
fn t1_plot_points_stay_when_the_view_moves() {
    let mut noise = Noise(7);
    let h: std::collections::VecDeque<[f64; 2]> = (0..20_000)
        .map(|i| [i as f64 * 0.05, 2.5 + noise.next() * 1e-3])
        .collect();
    let width = 760.;
    let (from, to) = (300., 500.);
    let column = (to - from) / width;
    let before = drawn(&h, from, to, width).concat();
    let mut changed = vec![];
    for part in [0.001, 0.01, 0.1] {
        let d = (to - from) * part;
        let after = drawn(&h, from + d, to + d, width).concat();
        // The visible time in both views, less one column at each edge.
        let (a, b) = (from + d + column, to - column);
        let inside = |points: &[[f64; 2]]| -> Vec<[f64; 2]> {
            points
                .iter()
                .copied()
                .filter(|p| p[0] >= a && p[0] <= b)
                .collect()
        };
        let (x, y) = (inside(&before), inside(&after));
        let same = x.iter().filter(|p| y.contains(p)).count();
        eprintln!(
            "T1 move {:>5.1} %: {} points before, {} after, {} the same",
            part * 100.,
            x.len(),
            y.len(),
            same
        );
        if x != y {
            changed.push(part);
        }
    }
    assert!(changed.is_empty(), "points changed for moves {changed:?}");
}

#[test]
fn t2_plot_columns_keep_the_top_and_bottom_of_all_samples() {
    // 760 columns of 0.125 s.
    let width = 760.;
    let (from, to) = (1000., 1000. + 95.);
    let column = (to - from) / width;
    let mut failed = vec![];
    for n in [500, 1999, 2001, 50_000] {
        let mut noise = Noise(n as u64);
        let step = (to - from) / n as f64;
        let h: std::collections::VecDeque<[f64; 2]> = (0..n)
            .map(|i| {
                let t = from + (i as f64 + 0.25 + noise.next() * 0.5) * step;
                [t, noise.next()]
            })
            .collect();
        let raw = vec![h.iter().copied().collect::<Vec<_>>()];
        let lines = drawn(&h, from, to, width);
        let wrong = (0..width as usize)
            .filter(|&c| {
                let (c0, c1) = (from + c as f64 * column, from + (c + 1) as f64 * column);
                let (a, b) = (column_extent(&raw, c0, c1), column_extent(&lines, c0, c1));
                match (a, b) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() > 1e-12 || (a.1 - b.1).abs() > 1e-12,
                    (a, b) => a.is_some() != b.is_some(),
                }
            })
            .count();
        let points: usize = lines.iter().map(Vec::len).sum();
        eprintln!("T2 {n:>6} samples: {points} points drawn, {wrong} of 760 columns wrong");
        if wrong > 0 {
            failed.push((n, wrong));
        }
    }
    assert!(failed.is_empty(), "(samples, wrong columns): {failed:?}");
}

#[test]
fn t3_plot_lines_break_at_a_gap() {
    // Samples each 50 ms, with no samples for 30 s.
    let history = |end: f64, gap: f64| -> std::collections::VecDeque<[f64; 2]> {
        (0..(end * 20.) as usize)
            .map(|i| i as f64 * 0.05)
            .filter(|t| *t < gap || *t >= gap + 30.)
            .map(|t| [t, (t * 3.).sin()])
            .collect()
    };
    let mut failed = vec![];
    // A view with all the samples drawn, and a wide view that is thinned.
    for (end, gap) in [(100., 40.), (600., 300.)] {
        let h = history(end, gap);
        let lines = drawn(&h, 0., end, 760.);
        let across = lines
            .iter()
            .flat_map(|l| l.windows(2))
            .filter(|p| p[0][0] < gap && p[1][0] >= gap + 30.)
            .count();
        let points = lines.concat();
        let before = points.iter().any(|p| p[0] >= gap - 1. && p[0] < gap);
        let after = points.iter().any(|p| p[0] >= gap + 30. && p[0] < gap + 31.);
        eprintln!(
            "T3 {} s, gap at {gap} s: {} lines, {across} segments across the gap, samples before: {before}, after: {after}",
            end,
            lines.len()
        );
        if across > 0 || !before || !after {
            failed.push(end);
        }
    }
    assert!(failed.is_empty(), "lines across a gap in views {failed:?}");
}

/// The number of points in the line shapes of a frame.
fn line_points(out: &egui::FullOutput) -> usize {
    fn count(shape: &egui::Shape) -> usize {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().map(count).sum(),
            egui::Shape::Path(path) => path.points.len(),
            egui::Shape::LineSegment { .. } => 2,
            _ => 0,
        }
    }
    out.shapes.iter().map(|s| count(&s.shape)).sum()
}

/// T5. Run in a release build:
/// `cargo test --locked --release -- --ignored --nocapture t5_`.
#[test]
#[ignore = "speed test: run in a release build"]
fn t5_a_plot_of_one_hour_draws_fast() {
    let mut h = Harness::new(PaneKind::Plot);
    let now = crate::communicator::now_ms() / 1000.;
    let mut noise = Noise(5);
    for (i, e) in h.profile.entries(Space::Register)[..8]
        .to_vec()
        .iter()
        .enumerate()
    {
        let id = format!("trace-{i}");
        h.series.push(PlotSeries {
            id: id.clone(),
            binding: Binding::new(Space::Register, e),
            enabled: true,
        });
        h.pane.plot_series.push(id);
        h.session.histories.insert(
            (Space::Register, e.address),
            (0..72_000)
                .map(|n| [now - 3600. + n as f64 * 0.05, i as f64 + noise.next()])
                .collect(),
        );
    }
    h.pane.plot_span = 3600.;
    h.pane.auto = true;
    let timed = |h: &mut Harness| {
        let mut times: Vec<_> = (0..7)
            .map(|_| {
                let started = std::time::Instant::now();
                let out = h.frame(vec![]);
                let took = started.elapsed();
                (took, out.shapes.len(), line_points(&out))
            })
            .collect();
        times.sort();
        times[3]
    };
    h.frame(vec![]);
    let (hour, shapes, points) = timed(&mut h);
    eprintln!("T5 1 h, 8 traces of 72000 samples: {hour:?} for each frame, {shapes} shapes, {points} line points");
    assert!(points > 8 * 500, "the traces must be drawn");
    // Zoom in about 200 times, as `a_zoomed_plot_draws_only_what_is_visible`.
    h.pane.auto = false;
    h.frame(vec![]);
    h.frame(vec![egui::Event::PointerMoved(egui::pos2(700., 500.))]);
    for _ in 0..4 {
        h.frame(vec![egui::Event::Zoom(4.)]);
    }
    let (zoomed, shapes, points) = timed(&mut h);
    eprintln!("T5 zoomed about 200 times: {zoomed:?} for each frame, {shapes} shapes, {points} line points");
    if !cfg!(debug_assertions) {
        assert!(
            hour < std::time::Duration::from_millis(50),
            "1 h frame: {hour:?}"
        );
    }
}

#[test]
fn hidden_traces_do_not_set_the_vertical_range() {
    for follow in [true, false] {
        let (mut h, entries, _) = stats_harness();
        h.pane.auto = follow;
        let plot = egui::Id::unique((&h.pane.id, "plot-chart"));
        let y_range = |h: &Harness| {
            let b = *egui_plot::PlotMemory::load(&h.ctx, plot).unwrap().bounds();
            [b.min()[1], b.max()[1]]
        };
        h.frame(vec![]);
        h.frame(vec![]);
        // Trace 1 runs 0..49 and trace 2 100..149: both are in the range.
        let [low, high] = y_range(&h);
        assert!(low <= 0. && high >= 149., "both traces: {low}..{high}");
        // Hide trace 2 in the legend.
        let mut memory = egui_plot::PlotMemory::load(&h.ctx, plot).unwrap();
        memory
            .hidden_items
            .insert(egui_plot::ItemId::new(&entries[1].name));
        memory.store(&h.ctx, plot);
        h.frame(vec![]);
        h.frame(vec![]);
        let [low, high] = y_range(&h);
        assert!(
            low <= 0. && (49. ..100.).contains(&high),
            "follow {follow}: only trace 1: {low}..{high}"
        );
    }
}

#[test]
fn showing_a_trace_after_all_were_hidden_fits_it() {
    for follow in [true, false] {
        let (mut h, entries, _) = stats_harness();
        h.pane.auto = follow;
        let plot = egui::Id::unique((&h.pane.id, "plot-chart"));
        let y_range = |h: &Harness| {
            let b = *egui_plot::PlotMemory::load(&h.ctx, plot).unwrap().bounds();
            [b.min()[1], b.max()[1]]
        };
        let hide = |h: &mut Harness, names: &[&String]| {
            let mut memory = egui_plot::PlotMemory::load(&h.ctx, plot).unwrap();
            memory.hidden_items = names.iter().map(egui_plot::ItemId::new).collect();
            memory.store(&h.ctx, plot);
            h.frame(vec![]);
            h.frame(vec![]);
        };
        h.frame(vec![]);
        h.frame(vec![]);
        hide(&mut h, &[&entries[0].name, &entries[1].name]);
        // Show trace 2 (100..149) again.
        hide(&mut h, &[&entries[0].name]);
        let [low, high] = y_range(&h);
        assert!(
            low <= 100. && high >= 149. && low > 50.,
            "follow {follow}: trace 2 fits: {low}..{high}"
        );
    }
}

/// Each window keeps the subscriptions of its last pass: the device data of
/// a hidden window continues, and a closed window stops its data.
#[test]
fn subscriptions_merge_the_windows_and_a_hidden_window_keeps_its_set() {
    let mut session = Session::new();
    let profile = default_profiles().remove(1);
    let entries = profile.entries(Space::Register);
    let main = Binding::new(Space::Register, &entries[0]);
    let daughter = Binding::new(Space::Register, &entries[1]);
    let pass = |session: &mut Session, window: &str, binding: Option<&Binding>| {
        session.begin_pass();
        if let Some(b) = binding {
            session.interest(b, &profile, 100);
        }
        session.end_pass(window);
        session.sync();
    };
    let addresses =
        |session: &Session| -> Vec<u16> { session.last_interests.iter().map(|i| i.1).collect() };
    pass(&mut session, "main", Some(&main));
    pass(&mut session, "daughter", Some(&daughter));
    assert_eq!(addresses(&session), vec![main.address, daughter.address]);
    // The daughter is hidden: only the main window makes passes.
    pass(&mut session, "main", Some(&main));
    pass(&mut session, "main", Some(&main));
    assert_eq!(addresses(&session), vec![main.address, daughter.address]);
    // The main window is hidden: only the daughter makes passes.
    pass(&mut session, "daughter", Some(&daughter));
    assert_eq!(addresses(&session), vec![main.address, daughter.address]);
    // The daughter closes.
    session.retain_windows(|w| w == "main");
    session.sync();
    assert_eq!(addresses(&session), vec![main.address]);
}

/// A pass of one window does not drop a Plot history that only another
/// window keeps (for example a MiniPlot in a daughter dashboard).
#[test]
fn a_pass_of_one_window_keeps_the_histories_of_the_others() {
    let mut session = Session::new();
    let profile = default_profiles().remove(1);
    let entries = profile.entries(Space::Register);
    let main = Binding::new(Space::Register, &entries[0]);
    let daughter = Binding::new(Space::Register, &entries[1]);
    let pass = |session: &mut Session, window: &str, binding: &Binding| {
        session.begin_pass();
        session.want_history(binding);
        session.end_pass(window);
        session.sync();
    };
    pass(&mut session, "main", &main);
    pass(&mut session, "daughter", &daughter);
    for b in [&main, &daughter] {
        session
            .histories
            .insert((b.space, b.address), [[0., 1.]].into());
    }
    // The main window is hidden: only the daughter makes passes.
    pass(&mut session, "daughter", &daughter);
    assert_eq!(session.histories.len(), 2);
    // The daughter is hidden: only the main window makes passes.
    pass(&mut session, "main", &main);
    assert_eq!(session.histories.len(), 2);
    session.retain_windows(|w| w == "main");
    session.sync();
    assert_eq!(
        session.histories.keys().collect::<Vec<_>>(),
        vec![&(main.space, main.address)]
    );
}

/// The pane requests of a daughter window apply in its own frame, with no
/// pass of the main window.
#[test]
fn pane_requests_of_a_daughter_apply_with_no_main_pass() {
    let mut saved = Saved::default();
    let main_tabs = saved.dock.iter_all_tabs().count();
    let plot = Pane::new(PaneKind::Plot);
    let log = Pane::new(PaneKind::Log);
    saved.windows.push(NativeWindow {
        id: "daughter".into(),
        title: "Monitor".into(),
        dock: DockState::new(vec![plot.clone(), log.clone()]),
        position: None,
        size: [900., 600.],
    });
    // Drag the Plot to the main window.
    let closed = apply_pass(
        &mut saved,
        vec![PaneMove {
            source: "daughter".into(),
            target: Some("main".into()),
            pane: plot,
        }],
        vec![],
        vec![],
    );
    assert!(!closed);
    assert_eq!(saved.dock.iter_all_tabs().count(), main_tabs + 1);
    // Drag the last pane to a new window: the empty daughter closes.
    let closed = apply_pass(
        &mut saved,
        vec![PaneMove {
            source: "daughter".into(),
            target: None,
            pane: log,
        }],
        vec![],
        vec![],
    );
    assert!(closed);
    assert_eq!(saved.windows.len(), 1);
    assert_ne!(saved.windows[0].id, "daughter");
    // Close the new window: its pane returns to the main window.
    let id = saved.windows[0].id.clone();
    apply_pass(&mut saved, vec![], vec![], vec![id]);
    assert!(saved.windows.is_empty());
    assert_eq!(saved.dock.iter_all_tabs().count(), main_tabs + 2);
}

/// egui removes a viewport only at the end of a pass of its parent. A
/// daughter that closes while the main window gets no frame registers
/// itself as its own child, so its next pass removes it.
#[test]
fn a_closed_daughter_removes_itself_with_no_main_pass() {
    fn daughter_left(self_register: bool) -> bool {
        let ctx = egui::Context::default();
        // As in eframe: each viewport is a native window.
        ctx.set_embed_viewports(false);
        let daughter = egui::ViewportId::from_hash_of("daughter");
        let register = |ctx: &egui::Context| {
            ctx.show_viewport_deferred(daughter, egui::ViewportBuilder::default(), |_, _| {});
        };
        let pass = |viewport: egui::ViewportId, f: &dyn Fn(&egui::Context)| {
            let mut input = egui::RawInput {
                viewport_id: viewport,
                ..Default::default()
            };
            input.viewports.insert(viewport, Default::default());
            let mut output = ctx.run_ui(input, |ui| f(ui.ctx()));
            output.textures_delta.clear();
            output.viewport_output
        };
        // The main window registers the daughter, then gets no more frames.
        pass(egui::ViewportId::ROOT, &register);
        // The daughter closes in this frame.
        pass(daughter, &|ctx| {
            if self_register {
                register(ctx);
            }
        });
        // Its next frame does not register it.
        let output = pass(daughter, &|_| {});
        output.contains_key(&daughter)
    }
    assert!(!daughter_left(true), "the daughter removes itself");
    assert!(daughter_left(false), "with no self-registration it stays");
}

/// Ctrl+S in the main window saves a dashboard draft in a daughter window,
/// also when the main window draws again before the daughter does.
#[test]
fn ctrl_s_in_the_main_window_saves_the_drafts_of_a_daughter() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    // The `App` registers the daughter viewport, so egui keeps its state.
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    let i = desktop.profile_index();
    let mut dashboard = desktop.saved.profiles[i].dashboards[0].clone();
    // Built-in dashboards are read-only.
    dashboard.id = "test-dashboard".into();
    dashboard.widgets = vec![Widget::new(WidgetKind::ValueRead)];
    desktop.saved.profiles[i].dashboards = vec![dashboard];
    let mut pane = Pane::new(PaneKind::Dashboard);
    pane.editing = true;
    desktop.saved.windows = vec![NativeWindow {
        id: "daughter".into(),
        title: "Panel".into(),
        dock: DockState::new(vec![pane]),
        position: None,
        size: [1400., 1000.],
    }];
    let daughter = egui::ViewportId::from_hash_of("daughter");
    let mut time = 0.;
    let mut pass = |desktop: &mut Desktop, viewport: egui::ViewportId, save: bool| {
        time += 0.02;
        let modifiers = if save {
            egui::Modifiers::COMMAND | egui::Modifiers::CTRL
        } else {
            egui::Modifiers::NONE
        };
        let mut input = egui::RawInput {
            viewport_id: viewport,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            time: Some(time),
            ..Default::default()
        };
        // As a real window: with no title, each pass sends the title again.
        let context = desktop.title_context();
        let title = if viewport == egui::ViewportId::ROOT {
            format!("DSHub — {context}")
        } else {
            format!("DSHub · Panel — {context}")
        };
        input.viewports.insert(
            viewport,
            egui::ViewportInfo {
                title: Some(title),
                ..Default::default()
            },
        );
        if save {
            input.events.push(egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        let mut output = ctx.run_ui(input, |ui| {
            if viewport == egui::ViewportId::ROOT {
                eframe::App::ui(desktop, ui, &mut eframe::Frame::_new_kittest());
            } else {
                desktop.daughter_frame("daughter", ui);
            }
        });
        output.textures_delta.clear();
    };
    let edit = |desktop: &mut Desktop, label: &str| {
        let (_, pane) = desktop.saved.windows[0]
            .dock
            .iter_all_tabs_mut()
            .next()
            .unwrap();
        let draft = pane.dashboard_draft.as_mut().expect("the draft is open");
        draft.widgets[0].label = label.into();
    };
    let saved = |desktop: &Desktop| {
        desktop.saved.profiles[i].dashboards[0].widgets[0]
            .label
            .clone()
    };
    // egui reports a repaint request only when none is pending, so the
    // windows settle first.
    for _ in 0..40 {
        pass(&mut desktop, egui::ViewportId::ROOT, false);
        pass(&mut desktop, daughter, false);
    }
    edit(&mut desktop, "First");
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    ctx.set_request_repaint_callback(move |info| {
        log.lock().unwrap().push((info.viewport_id, info.delay));
    });
    pass(&mut desktop, egui::ViewportId::ROOT, true);
    let woken = asked
        .lock()
        .unwrap()
        .contains(&(daughter, std::time::Duration::ZERO));
    // The release of the key gives the main window one more pass.
    pass(&mut desktop, egui::ViewportId::ROOT, false);
    // An autosave can run before the daughter draws.
    desktop.touched = false;
    pass(&mut desktop, daughter, false);
    assert_eq!(saved(&desktop), "First", "the daughter saves its draft");
    assert!(desktop.touched, "the next autosave writes the saved draft");
    assert!(woken, "Ctrl+S asks the daughter for a frame");
    // One Ctrl+S saves once: a later edit stays a draft.
    edit(&mut desktop, "Second");
    pass(&mut desktop, egui::ViewportId::ROOT, false);
    pass(&mut desktop, daughter, false);
    assert_eq!(saved(&desktop), "First", "a later edit waits for Save");
}

#[path = "../../examples/stream_device.rs"]
mod stream_device;

fn stream_harness(device: &stream_device::Device) -> Harness {
    let mut h = Harness::new(PaneKind::Stream);
    h.pane.stream.address = device.address.to_string();
    h
}
/// Draws frames until `done`, at most 6 s.
fn frames_until(h: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while !done(h) {
        assert!(
            std::time::Instant::now() < end,
            "{what}: {:#?}",
            h.session.stream.view()
        );
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
fn stream_state(h: &Harness) -> crate::backend::stream::receiver::State {
    h.session.stream.view().state
}
#[test]
fn the_stream_pane_describes_starts_and_stops_a_stream() {
    use crate::backend::stream::receiver::State;
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    // A new pane asks nothing from the device, and Start does nothing yet.
    h.click("Start");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(stream_state(&h), State::Stopped);
    assert_eq!(
        device
            .seen
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    h.click("Start");
    frames_until(&mut h, "the stream", |h| {
        h.session.stream.view().counters.frames > 20_000
    });
    // The four plots of the device, with one mesh for each trace.
    let out = h.frame(vec![]);
    for text in ["I32 · V", "F32 · V", "F32", "Flags"] {
        assert!(count_all(&out, &text.to_uppercase()) >= 1, "{text}");
    }
    let meshes = out
        .shapes
        .iter()
        .filter(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.vertices.len() > 1500))
        .count();
    assert!(meshes >= 15, "{meshes} meshes");
    // Bit 1 has no name yet; then the Profile gives one.
    assert_eq!(count_all(&out, "bit 1"), 1);
    let labels = vec![FlagLabel {
        bit: 1,
        width: 1,
        label: "Loop on".into(),
        values: vec![],
    }];
    h.profile
        .stream_flags
        .insert("ADC".into(), [("FLAGS".to_string(), labels)].into());
    let out = h.frame(vec![]);
    assert_eq!(
        (count_all(&out, "bit 1"), count_all(&out, "Loop on")),
        (0, 1)
    );

    // A changed setting waits for Apply.
    let started = || {
        device
            .seen
            .subscriptions
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    assert_eq!(started(), 1);
    h.pane.stream.skip = 0xFF;
    h.frame(vec![]);
    assert_eq!(started(), 1);
    h.click("Apply");
    frames_until(&mut h, "the new channels", |h| {
        let view = h.session.stream.view();
        view.subscription.is_some_and(|s| s.mask == 0xFF00) && view.counters.frames > 5_000
    });
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "I32 · V"), 0);
    assert_eq!(count_all(&out, "Apply"), 0);

    // Pause keeps the picture while the reception continues.
    h.click("Pause");
    let frames = h.session.stream.view().counters.frames;
    frames_until(&mut h, "data during the pause", |h| {
        h.session.stream.view().counters.frames > frames + 10_000
    });
    let out = h.frame(vec![]);
    assert_eq!(
        (count_all(&out, "Resume"), count_all(&out, "Pause")),
        (1, 0)
    );
    h.click("Stop");
    frames_until(&mut h, "the stop", |h| stream_state(h) == State::Stopped);
}
/// The answer of the pane to a click on its close button.
fn close_answer(h: &mut Harness) -> egui_dock::tab_viewer::OnCloseResponse {
    let (mut moved, mut added) = (vec![], vec![]);
    let mut viewer = panes::Viewer {
        session: &mut h.session,
        profile: &mut h.profile,
        prefs: &h.prefs,
        series: &mut h.series,
        moved: &mut moved,
        added: &mut added,
        window_id: "test",
        destinations: &[],
    };
    egui_dock::TabViewer::on_close(&mut viewer, &mut h.pane)
}
#[test]
fn a_recording_locks_the_settings_and_the_pane() {
    use crate::backend::stream::receiver::State;
    use egui_dock::tab_viewer::OnCloseResponse;
    let folder = std::env::temp_dir().join(format!("dshub-pane-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let files = |extension: &str| -> Vec<std::path::PathBuf> {
        let list = std::fs::read_dir(&folder).unwrap();
        list.map(|f| f.unwrap().path())
            .filter(|f| f.extension().is_some_and(|e| e == extension))
            .collect()
    };
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    h.session.stream.folder = Some(folder.clone());
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    // With no stream, there is nothing to record.
    h.click("Record");
    h.click("Record raw data");
    assert!(!h.session.stream.recording());
    h.click("Start");
    frames_until(&mut h, "the stream", |h| {
        stream_state(h) == State::Streaming
    });
    h.click("Record");
    h.click("Record raw data");
    assert!(h.session.stream.recording());

    // The clicks have no effect on a locked setting.
    let before = h.pane.stream.clone();
    h.click("MEAN");
    h.click("Channels 16/16");
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "None"), 0, "the menu of the channels");
    h.click("More");
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Lease"), 0, "the menu More");
    assert_eq!(h.pane.stream, before);
    // A change from another place, for example a new layout, has no Apply.
    h.pane.stream.skip = 1;
    let out = h.frame(vec![]);
    assert_eq!(count_all(&out, "Apply"), 0);
    h.pane.stream.skip = 0;

    assert!(matches!(close_answer(&mut h), OnCloseResponse::Ignore));
    assert!(h.session.notice.contains("Stop the recording"));
    assert!(h.session.stream.started());

    // The recording ends, and the stream continues.
    let frames = h.session.stream.view().counters.frames;
    frames_until(&mut h, "some data", |h| {
        h.session.stream.view().counters.frames > frames + 10_000
    });
    h.click("Stop recording");
    frames_until(&mut h, "the end of the file", |h| {
        !h.session.stream.recording()
    });
    assert_eq!(stream_state(&h), State::Streaming);
    assert_eq!(files("dsraw").len(), 1);
    h.click("MEAN");
    assert!(h.pane.stream.mean, "the setting is still locked");
    h.click("PICK");

    h.click("Record");
    h.click("Convert the last recording to CSV");
    frames_until(&mut h, "the CSV", |h| {
        h.session.stream.converted() == Some(1)
    });
    let csv = std::fs::read_to_string(&files("csv")[0]).unwrap();
    assert!(csv.starts_with("index,time_s,\"ADC0 (V)\""));
    assert!(csv.lines().count() > 10_000);

    // The error of a recording is told one time, also if the pane is hidden.
    let good = h.session.stream.folder.replace(files("csv")[0].clone());
    h.click("Record");
    h.click("Record raw data");
    frames_until(&mut h, "the error", |h| !h.session.stream.recording());
    let out = h.frame(vec![]);
    assert!(count_all(&out, "Record") > 0);
    assert!(h.session.stream.recording_failure().is_some());
    assert!(h.session.stream.recording_failure().is_none());
    h.session.stream.folder = good;

    // Stop ends the stream and the file.
    h.click("Record");
    h.click("Record CSV");
    frames_until(&mut h, "a recording", |h| h.session.stream.recording());
    h.click("Stop");
    frames_until(&mut h, "the end of the file", |h| {
        !h.session.stream.recording() && stream_state(h) == State::Stopped
    });
    assert_eq!(files("csv").len(), 2);
    assert!(matches!(close_answer(&mut h), OnCloseResponse::Close));
    std::fs::remove_dir_all(&folder).unwrap();
}
#[test]
fn a_still_pointer_over_a_stream_plot_asks_for_no_frame() {
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    h.click("Start");
    frames_until(&mut h, "the stream", |h| {
        h.session.stream.view().counters.frames > 20_000
    });
    // The view moves with the new data, and the pointer stays in its place.
    h.frame(vec![egui::Event::PointerMoved(egui::pos2(700., 400.))]);
    // The scroll bar fades when the pointer comes in.
    for _ in 0..20 {
        h.frame(vec![]);
    }
    let extra = (0..50)
        .filter(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let output = h.frame(vec![]);
            output.viewport_output[&egui::ViewportId::ROOT]
                .repaint_delay
                .is_zero()
        })
        .count();
    assert_eq!(extra, 0, "frames of 50 that ask for one more frame");
}
#[test]
fn closing_the_stream_pane_stops_the_stream() {
    use crate::backend::stream::receiver::State;
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    h.click("Start");
    frames_until(&mut h, "the stream", |h| {
        stream_state(h) == State::Streaming
    });
    assert!(h.session.stream.started());
    let answer = close_answer(&mut h);
    assert!(matches!(
        answer,
        egui_dock::tab_viewer::OnCloseResponse::Close
    ));
    assert!(!h.session.stream.started());
    frames_until(&mut h, "the stop", |h| stream_state(h) == State::Stopped);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while device
        .seen
        .subscribed
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        assert!(
            std::time::Instant::now() < end,
            "the device has no UNSUBSCRIBE"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[test]
fn a_layout_keeps_the_stream_settings_and_no_live_data() {
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    h.pane.stream.decimation = 10;
    h.pane.stream.span = 3.;
    h.pane.stream.hidden.insert("ADC3".into());
    h.pane.stream.moved.insert("VOUT".into(), "Plot 1".into());
    let settings = h.pane.stream.clone();
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    h.click("Start");
    frames_until(&mut h, "data", |h| {
        h.session.stream.view().counters.frames > 1000
    });
    let text = serde_json::to_string(&h.pane).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut names: Vec<&String> = value["stream"].as_object().unwrap().keys().collect();
    names.sort();
    assert_eq!(
        names,
        [
            "address",
            "decimation",
            "hidden",
            "lease_ms",
            "mean",
            "moved",
            "plots",
            "raw_seconds",
            "skip",
            "source",
            "span"
        ]
    );
    let restored: Pane = serde_json::from_str(&text).unwrap();
    assert_eq!(restored.stream, settings);
    // A pane of an older version has no stream settings, and still loads.
    let text = serde_json::to_string(&Pane::new(PaneKind::Plot)).unwrap();
    assert!(!text.contains("lease_ms"));
    let old: Pane = serde_json::from_str(&text).unwrap();
    assert!(old.stream.is_default());
}
#[test]
fn the_stream_pane_is_found_in_all_windows() {
    let mut saved = Saved::default();
    assert!(!has_pane(&saved, PaneKind::Stream));
    saved.windows.push(NativeWindow {
        id: "daughter".into(),
        title: "Monitor".into(),
        dock: DockState::new(vec![Pane::new(PaneKind::Stream)]),
        position: None,
        size: [900., 600.],
    });
    assert!(has_pane(&saved, PaneKind::Stream));
}
#[test]
fn the_mouse_zooms_and_moves_the_stream_plots() {
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton};
    let device = stream_device::Device::start(0).unwrap();
    let mut h = stream_harness(&device);
    h.click("Describe");
    frames_until(&mut h, "the channels", |h| {
        h.session.stream.view().descriptors.len() == 1
    });
    h.click("Start");
    frames_until(&mut h, "data for the window", |h| {
        h.session.stream.view().counters.frames > 60_000
    });
    // In the first plot.
    let at = egui::pos2(700., 250.);
    let wheel = |y, modifiers| Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: egui::vec2(0., y),
        phase: egui::TouchPhase::Move,
        modifiers,
        source: egui::MouseWheelSource::Wheel,
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![wheel(100., Modifiers::NONE)]);
    for _ in 0..20 {
        h.frame(vec![]);
    }
    let span = h.pane.stream.span;
    assert!(span < 0.9 && span > 0.3, "{span}");
    assert!(h.session.stream.follows());
    // A drag moves the time and stops Follow. Then the view stays.
    h.frame(vec![button(at, true)]);
    for x in [710., 740., 780.] {
        h.frame(vec![Event::PointerMoved(egui::pos2(x, 250.))]);
    }
    h.frame(vec![button(egui::pos2(780., 250.), false)]);
    assert!(!h.session.stream.follows());
    assert_eq!(h.pane.stream.span, span);
    // Two clicks: the newest data again.
    h.time += 1.;
    let at = egui::pos2(780., 250.);
    for pressed in [true, false, true, false] {
        h.frame(vec![button(at, pressed)]);
    }
    h.frame(vec![]);
    assert!(h.session.stream.follows());
    // A trace that is switched off is not in the plot.
    let meshes = |out: &egui::FullOutput| {
        out.shapes
            .iter()
            .filter(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.vertices.len() > 1500))
            .count()
    };
    let before = meshes(&h.frame(vec![]));
    h.pane.stream.hidden.insert("ADC0".into());
    assert_eq!(meshes(&h.frame(vec![])), before - 1);
}
#[test]
fn the_core_and_eframe_use_the_same_data_folder() {
    // The core must not use eframe. A different folder would hide the
    // Profiles, the recordings and the logs of the user.
    assert_eq!(dshub_core::storage_dir(), eframe::storage_dir("DSHub"));
}

/// A device with its own ports stays reachable after a restart, when the
/// scan has not found it yet. TCP and UDP each keep their own port.
#[test]
fn a_device_of_the_scan_is_stored_with_its_own_port() {
    let ctx = egui::Context::default();
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    desktop.session.devices = vec![crate::types::DiscoveredDevice {
        ip_address: "10.0.0.5".into(),
        board_name: "Own ports".into(),
        mac_address: String::new(),
        device_id: 1,
        board_type: 1,
        firmware_version: 1,
        tcp_port: 3009,
        udp_port: 3011,
        claimed_ip: None,
    }];
    let click = |desktop: &mut Desktop, label: &str| {
        click_text(&ctx, label, |ui| {
            desktop.connection_panel(ui);
        });
    };
    let after_restart = |desktop: &Desktop| {
        let p = &desktop.saved.preferences;
        super::session::Session::default()
            .endpoint(&p.last_ip, p.udp)
            .unwrap()
    };
    click(&mut desktop, "Own ports");
    assert_eq!(after_restart(&desktop), ("10.0.0.5".into(), 3009));
    click(&mut desktop, "UDP");
    assert_eq!(after_restart(&desktop), ("10.0.0.5".into(), 3011));
}

/// The text that `draw` shows, with its position, after `events`.
fn shown(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&mut egui::Ui),
) -> Vec<(String, egui::Pos2)> {
    shown_in(ctx, 1440., events, draw)
}
fn shown_in(
    ctx: &egui::Context,
    width: f32,
    events: Vec<egui::Event>,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<(String, egui::Pos2)> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, 900.),
        )),
        time: Some(ctx.input(|i| i.time) + 0.02),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| draw(ui));
    });
    output.textures_delta.clear();
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos + t.galley.size() / 2.)),
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}
fn click_text(ctx: &egui::Context, label: &str, mut draw: impl FnMut(&mut egui::Ui)) {
    shown(ctx, vec![], &mut draw);
    let texts = shown(ctx, vec![], &mut draw);
    let found = texts.iter().find(|t| t.0 == label);
    let pos = found.unwrap_or_else(|| panic!("no {label}: {texts:?}")).1;
    for pressed in [true, false] {
        let events = vec![egui::Event::PointerMoved(pos), pointer_button(pos, pressed)];
        shown(ctx, events, &mut draw);
    }
}

/// The toolbar shows who can write, and releases the Control of a different
/// interface only after a question that names it.
#[test]
fn the_toolbar_shows_and_releases_control() {
    let ctx = egui::Context::default();
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    desktop.session.tx = tx;
    let state = |desktop: &mut Desktop, udp: bool, owner: u32, took: bool| {
        desktop.session.connection = Some(DeviceConnection {
            ip: "127.0.0.1".into(),
            port: 22009,
            interface_type: if udp {
                InterfaceType::Udp
            } else {
                InterfaceType::Tcp
            },
            connected: true,
            reconnecting: false,
            control_state: owner,
            device_name: None,
        });
        desktop.session.took_control = took;
        shown(&ctx, vec![], |ui| desktop.chrome(ui));
        let texts = shown(&ctx, vec![], |ui| desktop.chrome(ui));
        let shows = |part: &str| texts.iter().any(|t| t.0.contains(part));
        (
            shows("Control held"),
            shows("shared on UDP"),
            shows("Take control"),
            shows("Release control"),
        )
    };
    // Nobody, this session, a UDP client while this session did not take it.
    assert_eq!(
        state(&mut desktop, false, 0, false),
        (false, false, true, false)
    );
    assert_eq!(
        state(&mut desktop, false, 1, true),
        (true, false, false, true)
    );
    assert_eq!(
        state(&mut desktop, true, 2, true),
        (true, true, false, true)
    );
    assert_eq!(
        state(&mut desktop, true, 2, false),
        (false, false, true, true)
    );
    let sent = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Action>| {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|a| matches!(a, Action::Release(_) | Action::Control))
            .collect::<Vec<_>>()
    };
    sent(&mut rx);

    // USB has Control: a question first. Cancel sends nothing.
    state(&mut desktop, false, 102, false);
    for (button, count) in [("Cancel", 0), ("Confirm", 1)] {
        click_text(&ctx, "Release control", |ui| desktop.chrome(ui));
        assert!(sent(&mut rx).is_empty());
        let question = desktop.session.confirm.clone().expect("a question").0;
        assert!(question.contains("USB"), "{question}");
        click_text(&ctx, button, |ui| {
            confirm_modal(ui.ctx(), &mut desktop.session)
        });
        assert!(desktop.session.confirm.is_none());
        let sent = sent(&mut rx);
        assert_eq!(sent.len(), count);
        assert!(sent.iter().all(|a| matches!(a, Action::Release(102))));
    }

    // The own Control needs no question.
    state(&mut desktop, false, 1, true);
    click_text(&ctx, "Release control", |ui| desktop.chrome(ui));
    assert!(matches!(sent(&mut rx)[..], [Action::Release(1)]));
    assert!(!desktop.session.controlled());
}

/// The program of `the_end_of_the_program_releases_control`: the application
/// with Control and no window. It waits for SIGTERM, or it closes.
#[cfg(unix)]
#[test]
#[ignore = "a part of the_end_of_the_program_releases_control"]
fn a_program_with_control() {
    let Ok(mode) = std::env::var("DSHUB_TEST_END") else {
        return;
    };
    let mut app = App::new(&eframe::CreationContext::_new_kittest(
        egui::Context::default(),
    ));
    app.release_on_sigterm();
    let udp = mode.starts_with("udp");
    let mut desktop = App::lock(&app.desktop);
    desktop.session.connect_and_control("127.0.0.1", udp);
    while !desktop.session.controlled() {
        desktop.intake();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    drop(desktop);
    println!("READY");
    if mode.ends_with("term") {
        std::thread::sleep(std::time::Duration::from_secs(20));
    }
    eframe::App::on_exit(&mut app, None);
}

/// T9 of the spec datastream-0-5-1, for the desktop program.
#[cfg(unix)]
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn the_end_of_the_program_releases_control() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _emulator = Stop(
        Command::new("python3")
            .args(["-u", "emulator/dshub_emulator.py", "--local"])
            .stdout(Stdio::null())
            .spawn()
            .expect("Python emulator"),
    );
    std::thread::sleep(Duration::from_secs(1));
    let owner = || {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let timeout = Some(Duration::from_secs(1));
        socket.set_read_timeout(timeout).unwrap();
        let request = [6, 0, 2, 0, 0, 0, 0, 0];
        socket.send_to(&request, "127.0.0.1:22011").unwrap();
        let mut reply = [0; 8];
        socket.recv(&mut reply).expect("a reply");
        reply[4]
    };
    for (mode, own) in [
        ("tcp-term", 1),
        ("tcp-close", 1),
        ("udp-term", 2),
        ("udp-close", 2),
    ] {
        let test = "ui::tests::a_program_with_control";
        let mut program = Stop(
            Command::new(std::env::current_exe().unwrap())
                .args([test, "--exact", "--ignored", "--nocapture"])
                .env("DSHUB_TEST_END", mode)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let out = BufReader::new(program.0.stdout.take().unwrap());
        let mut lines = out.lines().map_while(Result::ok);
        assert!(lines.any(|l| l.contains("READY")), "{mode}: no Control");
        let start = Instant::now();
        if mode.ends_with("term") {
            assert_eq!(owner(), own, "{mode}");
            let pid = program.0.id().to_string();
            let kill = Command::new("kill").args(["-TERM", &pid]).status();
            assert!(kill.unwrap().success());
        }
        let status = program.0.wait().unwrap();
        let time = start.elapsed();
        assert_eq!(owner(), 0, "{mode}");
        assert!(time < Duration::from_millis(500), "{mode}: {time:?}");
        // The parent of the program sees the usual reason.
        let signal = mode.ends_with("term").then_some(15);
        assert_eq!(status.signal(), signal, "{mode}");
    }
}

/// The toolbar names the interface that has Control, beside the buttons that
/// change it.
#[test]
fn the_toolbar_names_the_owner_of_control() {
    let ctx = egui::Context::default();
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    for (udp, owner, took, name) in [
        (false, 0, false, "Control: nobody"),
        (false, 1, true, "Control held"),
        (true, 2, true, "Control held (shared on UDP)"),
        (true, 2, false, "Control: a UDP client"),
        (false, 1, false, "Control: a TCP client"),
        (false, 101, false, "Control: TCP command line"),
        (false, 102, false, "Control: USB"),
        (false, 103, false, "Control: control panel"),
        (false, 77, false, "Control: interface 77"),
    ] {
        desktop.session.connection = Some(DeviceConnection {
            ip: "192.168.100.100".into(),
            port: 22009,
            interface_type: if udp {
                InterfaceType::Udp
            } else {
                InterfaceType::Tcp
            },
            connected: true,
            reconnecting: false,
            control_state: owner,
            device_name: None,
        });
        desktop.session.took_control = took;
        shown(&ctx, vec![], |ui| desktop.chrome(ui));
        let texts = shown(&ctx, vec![], |ui| desktop.chrome(ui));
        let x = |label: &str| {
            let found = texts.iter().find(|t| t.0.ends_with(label));
            found.unwrap_or_else(|| panic!("no {label}: {texts:?}")).1.x
        };
        let button = if took {
            "Release control"
        } else {
            "Take control"
        };
        assert!(x("Disconnect") < x(name) && x(name) < x(button));
        // Nothing is between the owner and the button.
        let between = |t: &&(String, egui::Pos2)| t.1.x > x(name) && t.1.x < x(button);
        assert_eq!(texts.iter().filter(between).count(), 0, "{name}: {texts:?}");
    }
}

/// In a small window, the longest Control group does not cover the buttons at
/// the right side.
#[test]
fn the_control_group_has_room_in_a_small_window() {
    let ctx = egui::Context::default();
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    desktop.session.connection = Some(DeviceConnection {
        ip: "192.168.100.100".into(),
        port: 22009,
        interface_type: InterfaceType::Udp,
        connected: true,
        reconnecting: false,
        control_state: 101,
        device_name: None,
    });
    for width in [950., 1150., 1339., 1340., 1440.] {
        shown_in(&ctx, width, vec![], |ui| desktop.chrome(ui));
        let texts = shown_in(&ctx, width, vec![], |ui| desktop.chrome(ui));
        let at = |label: &str| texts.iter().find(|t| t.0 == label).unwrap().1;
        let (release, profile) = (at("Release control"), at("PROFILE"));
        let one_row = (release.y - profile.y).abs() < 10.;
        // Half of the button and of the caption, and a gap.
        assert!(
            !one_row || release.x + 90. < profile.x,
            "{width}: {texts:?}"
        );
        assert!(release.x + 60. < width, "{width}");
        assert_eq!(one_row, width >= 1340., "{width}");
    }
}

/// F11: after a scan with no reply, only the second button, below the risk,
/// starts a scan of each address.
#[test]
fn a_scan_of_each_address_needs_an_answer() {
    use crate::scanner::Network;
    let ctx = egui::Context::default();
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut desktop = App::lock(&app.desktop);
    let mask = [255, 255, 255, 0].into();
    let networks: Vec<_> = [("eth0", [10, 9, 8, 7]), ("wlan0", [10, 9, 7, 7])]
        .map(|(name, ip)| Network::new(name, ip.into(), mask).unwrap())
        .into();
    let show = |desktop: &mut Desktop, events| {
        shown_in(&ctx, 460., events, |ui| {
            desktop.connection_panel(ui);
        })
    };
    let click = |pos: egui::Pos2, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let press = |desktop: &mut Desktop, label: &str| {
        show(desktop, vec![]);
        let texts = show(desktop, vec![]);
        let found = texts.iter().find(|t| t.0 == label);
        let pos = found.unwrap_or_else(|| panic!("{label}: {texts:?}")).1;
        show(desktop, vec![egui::Event::PointerMoved(pos)]);
        show(desktop, vec![click(pos, true)]);
        show(desktop, vec![click(pos, false)]);
        let texts = show(desktop, vec![]);
        texts
            .into_iter()
            .map(|t| t.0)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    desktop.session.tx = tx;
    desktop.session.unanswered = Some(networks.clone());
    let text = press(&mut desktop, "Query all addresses…");
    assert!(text.contains("the administrator can see this"), "{text}");
    assert!(!desktop.session.scanning);
    let text = press(&mut desktop, "Cancel");
    assert!(!text.contains("the administrator") && text.contains(SCAN_HINT));
    press(&mut desktop, "Query all addresses…");
    press(&mut desktop, "wlan0 10.9.7.0/24");
    assert_eq!(desktop.scan_network, Some(1));
    assert!(
        rx.try_recv().is_err(),
        "nothing is sent before the last button"
    );
    press(&mut desktop, "Query 254 addresses");
    let sent = rx.try_recv();
    assert!(
        matches!(&sent, Ok(Action::ScanNetwork(n, 22011)) if *n == networks[1]),
        "{sent:?}"
    );
    assert!(desktop.session.scanning);

    desktop.session.scanning = false;
    desktop.scan_network = Some(0);
    desktop.session.unanswered = Some(vec![]);
    let texts = shown_in(&ctx, 460., vec![], |ui| {
        desktop.connection_panel(ui);
    });
    assert!(texts.iter().all(|t| !t.0.contains("all addresses")));
    assert_eq!(desktop.scan_network, None);
}
