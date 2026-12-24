use super::{clock, colors, controls, table_fit, theme, write_field};
use super::{
    session::{ImportTarget, Session},
    widgets, Pane, PaneKind,
};
use crate::model::Role;
use crate::{model::*, types::*};
use eframe::egui::{self, Color32, RichText};
use egui_dock::{tab_viewer::OnCloseResponse, TabViewer};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub struct Viewer<'a> {
    pub session: &'a mut Session,
    pub profile: &'a mut Profile,
    pub prefs: &'a Preferences,
    pub series: &'a mut Vec<PlotSeries>,
    pub moved: &'a mut Vec<super::PaneMove>,
    pub added: &'a mut Vec<super::PaneRequest>,
    pub window_id: &'a str,
    pub destinations: &'a [(String, String)],
}
impl TabViewer for Viewer<'_> {
    type Tab = Pane;
    fn title(&mut self, p: &mut Pane) -> egui::WidgetText {
        p.kind.title().into()
    }
    fn id(&mut self, p: &mut Pane) -> egui::Id {
        egui::Id::unique(&p.id)
    }
    fn ui(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        ui.push_id(p.id.clone(), |ui| self.content(ui, p));
    }
    fn context_menu(&mut self, ui: &mut egui::Ui, p: &mut Pane, _path: egui_dock::NodePath) {
        if ui.button("Move to new native window").clicked() {
            self.moved.push(super::PaneMove {
                source: self.window_id.into(),
                target: None,
                pane: p.clone(),
            });
            ui.close();
        }
        ui.menu_button("Move to window", |ui| {
            for (id, title) in self
                .destinations
                .iter()
                .filter(|(id, _)| id != self.window_id)
            {
                if ui.button(title).clicked() {
                    self.moved.push(super::PaneMove {
                        source: self.window_id.into(),
                        target: Some(id.clone()),
                        pane: p.clone(),
                    });
                    ui.close();
                }
            }
        });
        if ui.button("Focus pane").clicked() {
            p.focus = true;
            ui.close();
        }
        if !p.kind.singleton() && ui.button("Duplicate pane").clicked() {
            let mut copy = p.clone();
            copy.id = unique_id();
            self.added.push(super::PaneRequest::Open(Box::new(copy)));
            ui.close();
        }
    }
    fn on_close(&mut self, p: &mut Pane) -> OnCloseResponse {
        if p.kind == PaneKind::Stream {
            if self.session.stream.recording() {
                self.session.notice = "Stop the recording before closing the Stream pane".into();
                return OnCloseResponse::Ignore;
            }
            self.session.stream.stop();
            return OnCloseResponse::Close;
        }
        if p.kind == PaneKind::Dashboard && widgets::unsaved(p, self.profile) {
            self.session.notice =
                "Save or Revert the dashboard changes before closing the pane".into();
            return OnCloseResponse::Ignore;
        }
        if p.kind == PaneKind::MapEditor
            && p.draft
                .as_ref()
                .is_some_and(|d| d.maps_differ(self.profile))
        {
            self.session.notice =
                "Save or Revert the Map Editor changes before closing the pane".into();
            OnCloseResponse::Ignore
        } else {
            OnCloseResponse::Close
        }
    }
    fn scroll_bars(&self, _: &Pane) -> [bool; 2] {
        [false, false]
    }
}
impl Viewer<'_> {
    fn content(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        match p.kind {
            PaneKind::Overview => self.overview(ui),
            PaneKind::Registers => self.entries(ui, p, Space::Register),
            PaneKind::Parameters => self.entries(ui, p, Space::Parameter),
            PaneKind::System => self.entries(ui, p, Space::SysRegister),
            PaneKind::Commands => self.commands(ui, p),
            PaneKind::Inspector => self.inspector(ui, p),
            PaneKind::Log => self.logs(ui, p),
            PaneKind::Plot => self.plot(ui, p),
            PaneKind::Dashboard => {
                widgets::dashboard(ui, p, self.session, self.profile, self.prefs)
            }
            PaneKind::MapEditor => self.editor(ui, p),
            PaneKind::Stream => super::stream_pane::show(ui, p, self.session, self.profile),
        }
    }
    fn overview(&mut self, ui: &mut egui::Ui) {
        let palette = theme::of(ui);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(theme::caption(ui, "Device"));
            let device = self
                .session
                .connection
                .as_ref()
                .and_then(|c| self.session.devices.iter().find(|d| d.ip_address == c.ip));
            egui::Grid::new("overview-device")
                .num_columns(2)
                .spacing([16., 5.])
                .show(ui, |ui| {
                    let (role, state) = match &self.session.connection {
                        Some(c) if c.reconnecting => (Role::Warn, "Reconnecting"),
                        _ if self.session.busy => (Role::Info, "Connecting"),
                        Some(_) if self.session.connected() => (Role::Ok, "Connected"),
                        _ => (Role::Idle, "Not connected"),
                    };
                    key(ui, "State");
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(colors::mark(role)).color(colors::role(ui, role)));
                        fit(ui, state);
                    });
                    ui.end_row();
                    if let Some(c) = &self.session.connection {
                        if let Some(name) = c.device_name.as_ref().or(device.map(|d| &d.board_name))
                        {
                            key(ui, "Name");
                            fit(ui, name.as_str());
                            ui.end_row();
                        }
                        key(ui, "Address");
                        fit(
                            ui,
                            RichText::new(format!("{}:{}", c.ip, c.port)).monospace(),
                        );
                        ui.end_row();
                        key(ui, "Transport");
                        fit(ui, format!("{:?}", c.interface_type).to_uppercase());
                        ui.end_row();
                        key(ui, "Control");
                        if self.session.controlled() {
                            fit(
                                ui,
                                RichText::new("Held by this session")
                                    .color(colors::role(ui, Role::Accent)),
                            );
                        } else {
                            fit(
                                ui,
                                RichText::new(format!(
                                    "Held by {}",
                                    super::session::control_interface_name(c.control_state as i32)
                                ))
                                .color(colors::role(ui, Role::Warn)),
                            );
                        }
                        ui.end_row();
                    }
                    if let Some(d) = device {
                        key(ui, "Board");
                        fit(ui, self.profile.board_type_name(d.board_type));
                        ui.end_row();
                        key(ui, "Firmware");
                        ui.monospace(format!("0x{:04X}", d.firmware_version));
                        ui.end_row();
                        key(ui, "Device ID");
                        ui.monospace(d.device_id.to_string());
                        ui.end_row();
                        key(ui, "MAC");
                        fit(ui, RichText::new(&d.mac_address).monospace());
                        ui.end_row();
                    }
                });
            if self.session.connection.is_none() {
                ui.label(
                    RichText::new("Open the device menu in the toolbar to scan or connect.")
                        .color(palette.text_weak),
                );
            }
            ui.add_space(10.);
            ui.label(theme::caption(ui, "System registers"));
            let parsed = self.profile.parsed(Space::SysRegister);
            egui::Grid::new("overview-system")
                .num_columns(2)
                .spacing([16., 5.])
                .show(ui, |ui| {
                    for e in parsed.entries.iter().take(8) {
                        self.session.interest(
                            &Binding::new(Space::SysRegister, e),
                            self.profile,
                            1000,
                        );
                        key(ui, &e.name);
                        let value = self
                            .session
                            .readings
                            .get(&(Space::SysRegister, e.address))
                            .filter(|r| r.valid)
                            .map_or("—".into(), |r| e.format(r.value));
                        fit(ui, RichText::new(value).monospace());
                        ui.end_row();
                    }
                });
            ui.add_space(10.);
            ui.label(theme::caption(ui, "Profile"));
            egui::Grid::new("overview-profile")
                .num_columns(2)
                .spacing([16., 5.])
                .show(ui, |ui| {
                    key(ui, "Name");
                    fit(ui, self.profile.name.as_str());
                    ui.end_row();
                    for s in Space::ALL {
                        key(ui, s.title());
                        ui.monospace(self.profile.parsed(s).entries.len().to_string());
                        ui.end_row();
                    }
                });
            ui.add_space(10.);
            ui.label(theme::caption(ui, "Recent activity"));
            let dark = ui.visuals().dark_mode;
            for l in self.session.logs.iter().rev().take(6) {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(clock::time_of_day(l.timestamp))
                            .monospace()
                            .small()
                            .color(palette.text_weak),
                    );
                    ui.label(RichText::new("●").small().color(log_color(dark, &l.level)));
                    ui.add(egui::Label::new(&l.message).truncate());
                });
            }
        });
    }
    fn entries(&mut self, ui: &mut egui::Ui, p: &mut Pane, s: Space) {
        let palette = theme::of(ui);
        let search = p.search.trim().to_lowercase();
        let parsed = self.profile.parsed(s);
        let entries: Vec<&Entry> = parsed
            .entries
            .iter()
            .filter(|e| {
                search.is_empty()
                    || e.name.to_lowercase().contains(&search)
                    || e.address.to_string() == search
            })
            .collect();
        // A narrow pane (docked beside others or torn off) keeps the filter,
        // Live and the format visible, and moves the file actions to a menu.
        let full_width = if s == Space::SysRegister { 760. } else { 1040. };
        let wide = ui.available_width() >= full_width;
        let connected = self.session.connected();
        let count = RichText::new(format!("{} entries", entries.len()))
            .small()
            .color(palette.text_weak);
        let mut export_csv = false;
        let mut read_all = false;
        let read_all_button = |ui: &mut egui::Ui| {
            ui.add_enabled(connected, egui::Button::new("Read all"))
                .on_hover_text("Read every listed entry once")
                .clicked()
        };
        let toolbar = |ui: &mut egui::Ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut p.search)
                    .hint_text("Filter by name or address  /")
                    .desired_width(200.),
            );
            take_search_focus(&field);
            ui.separator();
            ui.checkbox(&mut p.auto, "Live")
                .on_hover_text("Poll the entries in view at this interval");
            ui.add_enabled(
                p.auto,
                egui::DragValue::new(&mut p.interval)
                    .range(50..=10000)
                    .suffix(" ms"),
            );
            ui.separator();
            controls::segmented(
                ui,
                &mut p.format,
                &[
                    (DisplayFormat::Native, "DEFAULT"),
                    (DisplayFormat::Decimal, "DEC"),
                    (DisplayFormat::Hexadecimal, "HEX"),
                    (DisplayFormat::Binary, "BIN"),
                ],
            );
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Registers and Parameters save and restore their own values.
                    if s != Space::SysRegister {
                        super::values::buttons(ui, self.session, self.profile, p, s);
                    }
                    export_csv |= ui.button("Export CSV").clicked();
                    read_all |= read_all_button(ui);
                    ui.label(count);
                });
            } else {
                ui.separator();
                read_all |= read_all_button(ui);
                ui.menu_button("More", |ui| {
                    if ui.button("Export CSV").clicked() {
                        export_csv = true;
                        ui.close();
                    }
                    if s != Space::SysRegister {
                        super::values::buttons(ui, self.session, self.profile, p, s);
                    }
                })
                .response
                .on_hover_text("Export CSV, save values and restore values");
                ui.label(count);
            }
        };
        if wide {
            ui.horizontal(toolbar);
        } else {
            ui.horizontal_wrapped(toolbar);
        }
        if export_csv {
            let mut text = "address,name,type,value,valid\n".to_string();
            for e in &entries {
                let r = self.session.readings.get(&(s, e.address));
                text.push_str(&format!(
                    "{},{},{},{},{}\n",
                    e.address,
                    csv_cell(&e.name),
                    e.data_type,
                    csv_cell(&r.map(|r| e.format(r.value)).unwrap_or_default()),
                    r.is_some_and(|r| r.valid)
                ));
            }
            self.session.export(text, "entries.csv", "csv");
        }
        if read_all {
            for e in &entries {
                self.session.read(s, e);
            }
        }
        if s != Space::SysRegister {
            super::values::dialog(ui.ctx(), self.session, self.profile, p, s);
        }
        ui.add_space(4.);
        if entries.is_empty() {
            ui.label(
                RichText::new(if parsed.entries.is_empty() {
                    "This Profile defines no entries here. Add them in the Map Editor."
                } else {
                    "No entries match the filter."
                })
                .color(palette.text_weak),
            );
            return;
        }

        let controlled = self.session.connected() && self.session.controlled();
        let connected = self.session.connected();
        let row_height = 24.;
        let mut clicked = None;
        let mut actions: Vec<RowAction> = vec![];
        // Live polls only the rows in view, so a long map costs no more
        // device traffic than a short one.
        let mut visible = vec![];
        // Column fits measure what the column shows for every listed entry,
        // so a double-clicked divider fits rows that are scrolled out of view.
        use egui::TextStyle::{Body, Monospace, Small};
        let values = || {
            entries
                .iter()
                .map(|e| match self.session.readings.get(&(s, e.address)) {
                    Some(r) if r.valid => {
                        p.format
                            .format_with(e, r.value, self.profile.metadata(s, &e.name))
                    }
                    Some(_) => "refused".into(),
                    None => "—".into(),
                })
                .collect::<Vec<String>>()
        };
        let pane_clip = ui.clip_rect();
        let salt = (&p.id, "entries");
        let captions = |title: &str| table_fit::widest(ui, Small, [title.to_uppercase()]);
        let columns = [
            table_fit::column(ui, salt, 0, 52., || {
                table_fit::widest(ui, Monospace, entries.iter().map(|e| e.address.to_string()))
                    .max(captions("Addr"))
            }),
            table_fit::column(ui, salt, 1, 230., || {
                table_fit::widest(ui, Body, entries.iter().map(|e| e.name.as_str()))
            }),
            table_fit::column(ui, salt, 2, 70., || {
                table_fit::widest(ui, Small, entries.iter().map(|e| e.data_type.as_str()))
                    .max(captions("Type"))
            }),
            // The value, then a fixed slot for its status icon.
            table_fit::column(ui, salt, 3, 150., || {
                (table_fit::widest(ui, Monospace, values()) + STATUS_SLOT).max(captions("Value"))
            }),
            table_fit::column(ui, salt, 4, 84., || {
                table_fit::widest(
                    ui,
                    Body,
                    entries.iter().map(|e| {
                        self.profile
                            .metadata(s, &e.name)
                            .map(|m| m.unit.clone())
                            .unwrap_or_default()
                    }),
                )
                .max(captions("Unit"))
            }),
            // Wide enough to type in, however short the values are.
            table_fit::column(ui, salt, 5, 130., || {
                (table_fit::widest(ui, Monospace, values()) + 12.).max(64.)
            }),
        ];
        // Selectable labels would take a click or right-click on a row's text
        // for themselves; the row menu copies names and values instead.
        let selectable_labels = ui.style().interaction.selectable_labels;
        ui.style_mut().interaction.selectable_labels = false;
        let mut table = egui_extras::TableBuilder::new(ui)
            .id_salt(salt)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for column in columns {
            table = table.column(column);
        }
        table
            .column(egui_extras::Column::remainder().at_least(table_fit::MIN_COLUMN))
            .header(22., |mut header| {
                for (title, right) in [
                    ("Addr", true),
                    ("Name", false),
                    ("Type", false),
                    ("Value", true),
                    ("Unit", false),
                    ("Write", true),
                    ("", false),
                ] {
                    header.col(|ui| {
                        let text = theme::caption(ui, title);
                        if right {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(text);
                                },
                            );
                        } else {
                            ui.label(text);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, entries.len(), |mut row| {
                    visible.push(row.index());
                    let e = entries[row.index()];
                    let selected = self
                        .session
                        .selection
                        .as_ref()
                        .is_some_and(|(ss, ee)| *ss == s && ee.address == e.address);
                    row.set_selected(selected);
                    let reading = self.session.readings.get(&(s, e.address)).cloned();
                    let reading = reading.as_ref();
                    let writable = e.writable && s != Space::SysRegister;
                    row.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(e.address.to_string())
                                    .monospace()
                                    .color(palette.text_weak),
                            );
                        });
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&e.name).color(palette.text));
                    });
                    row.col(|ui| {
                        ui.label(
                            RichText::new(e.data_type.as_str())
                                .small()
                                .color(palette.text_weak),
                        );
                    });
                    row.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let text = match reading {
                                Some(r) if r.valid => p.format.format_with(
                                    e,
                                    r.value,
                                    self.profile.metadata(s, &e.name),
                                ),
                                Some(_) => "refused".into(),
                                None => "—".into(),
                            };
                            let color = match reading {
                                Some(r) if !r.valid => colors::role(ui, Role::Error),
                                Some(_) => palette.text,
                                None => palette.text_weak,
                            };
                            // A fixed slot keeps every number in line,
                            // with or without a mark.
                            let status = colors::value_status(
                                connected,
                                reading,
                                p.auto.then_some(p.interval),
                                self.session.writes.get(&(s, e.address)),
                            );
                            let (slot, _) = ui.allocate_exact_size(
                                egui::vec2(STATUS_SLOT, ui.spacing().interact_size.y),
                                egui::Sense::hover(),
                            );
                            let value = ui.label(RichText::new(text).monospace().color(color));
                            if let Some((role, icon, problem)) = status {
                                let mark = ui.put(
                                    slot,
                                    egui::Label::new(
                                        RichText::new(icon).color(colors::role(ui, role)),
                                    ),
                                );
                                mark.on_hover_text(&problem);
                                value.on_hover_text(problem);
                            }
                        });
                    });
                    row.col(|ui| {
                        if let Some(m) = self.profile.metadata(s, &e.name) {
                            ui.label(RichText::new(&m.unit).color(palette.text_weak));
                        }
                    });
                    // Only read/write entries get a field; Enter sends it.
                    row.col(|ui| {
                        if writable {
                            let blocked = if !connected {
                                Some("Connect to a device first")
                            } else if !controlled {
                                Some("Take Control to write")
                            } else {
                                None
                            };
                            write_field::show(
                                ui,
                                self.session,
                                egui::Id::unique(("pane-write", &p.id, s, e.address)),
                                write_field::Target {
                                    space: s,
                                    entry: e,
                                    meta: self.profile.metadata(s, &e.name),
                                    format: p.format,
                                    confirm: false,
                                    initial: "",
                                },
                                blocked,
                                ui.available_width(),
                            );
                        }
                    });
                    row.col(|ui| {
                        let hovered =
                            ui.rect_contains_pointer(ui.max_rect().expand2(egui::vec2(2000., 0.)));
                        if !(hovered || selected) {
                            return;
                        }
                        if ui
                            .add_enabled(connected, egui::Button::new("Read").small())
                            .clicked()
                        {
                            actions.push(RowAction::Read(e.clone()));
                        }
                        if ui.small_button("Plot").clicked() {
                            actions.push(RowAction::Plot(e.clone()));
                        }
                    });
                    let response = row.response();
                    let i = row.index();
                    if s == Space::Register && i > 0 && e.writable && !entries[i - 1].writable {
                        // Clip to the pane: a row can be wider than the
                        // pane, and the line must not cross a neighbour.
                        let rect = response.rect;
                        let clip = rect.expand(1.).intersect(pane_clip);
                        let painter =
                            egui::Painter::new(response.ctx.clone(), response.layer_id, clip);
                        controls::access_boundary(&painter, &palette, clip.x_range(), rect.top());
                    }
                    if response.clicked() {
                        clicked = Some(e.clone());
                    }
                    // Right-click offers the row's actions even where the
                    // hover buttons are out of view in a narrow pane.
                    response.context_menu(|ui| {
                        if ui
                            .add_enabled(connected, egui::Button::new("Read"))
                            .on_disabled_hover_text("Connect to a device first")
                            .clicked()
                        {
                            actions.push(RowAction::Read(e.clone()));
                            ui.close();
                        }
                        if ui.button("Plot").clicked() {
                            actions.push(RowAction::Plot(e.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Copy name").clicked() {
                            ui.ctx().copy_text(e.name.clone());
                            ui.close();
                        }
                        let value = reading.filter(|r| r.valid).map(|r| {
                            p.format
                                .format_with(e, r.value, self.profile.metadata(s, &e.name))
                        });
                        if ui
                            .add_enabled(value.is_some(), egui::Button::new("Copy value"))
                            .on_disabled_hover_text("No valid reading yet")
                            .clicked()
                        {
                            ui.ctx().copy_text(value.unwrap_or_default());
                            ui.close();
                        }
                    });
                });
            });
        ui.style_mut().interaction.selectable_labels = selectable_labels;
        // A new connection reads the rows in view once, so the table is not
        // a column of "Unread" until Live or Read all is found.
        let epoch_id = ui.scope_id().with((&p.id, "read-epoch"));
        let seen = ui.ctx().data(|d| d.get_temp::<u64>(epoch_id));
        if connected && seen != Some(self.session.connection_epoch) {
            ui.ctx()
                .data_mut(|d| d.insert_temp(epoch_id, self.session.connection_epoch));
            if !p.auto {
                for &i in &visible {
                    self.session.read(s, entries[i]);
                }
            }
        }
        if p.auto {
            for i in visible {
                self.session
                    .interest(&Binding::new(s, entries[i]), self.profile, p.interval);
            }
        }
        for action in actions {
            match action {
                RowAction::Read(e) => self.session.read(s, &e),
                RowAction::Plot(e) => self.add_series(s, &e),
            }
        }
        if let Some(e) = clicked {
            self.session.read(s, &e);
            self.session.selection = Some((s, e));
        }
    }
    /// Plots a recording: its samples become histories, each track becomes a
    /// trace in this pane, and the view freezes at the recording's end.
    fn replay(&mut self, p: &mut Pane, text: &str) {
        let tracks = self.session.replay(text, self.prefs);
        let mut end = f64::NEG_INFINITY;
        for (s, address, name) in tracks {
            let parsed = self.profile.parsed(s);
            let entry = parsed
                .named(&name)
                .or_else(|| parsed.at(address))
                .filter(|e| e.address == address)
                .cloned();
            let Some(e) = entry else {
                self.session.notice = format!("{name} is not in this Profile's maps; not plotted");
                continue;
            };
            if let Some(last) = self
                .session
                .histories
                .get(&(s, address))
                .and_then(|h| h.back())
            {
                end = end.max(last[0]);
            }
            let binding = Binding::new(s, &e);
            let id = match self.series.iter().find(|series| series.binding == binding) {
                Some(series) => series.id.clone(),
                None => {
                    let id = unique_id();
                    self.series.push(PlotSeries {
                        id: id.clone(),
                        binding,
                        enabled: true,
                    });
                    id
                }
            };
            if !p.plot_series.contains(&id) {
                p.plot_series.push(id);
            }
        }
        if end.is_finite() {
            p.frozen = Some(end);
            p.auto = false;
        }
    }
    fn add_series(&mut self, s: Space, e: &Entry) {
        let binding = Binding::new(s, e);
        let id = if let Some(series) = self.series.iter().find(|series| series.binding == binding) {
            series.id.clone()
        } else {
            let id = unique_id();
            self.series.push(PlotSeries {
                id: id.clone(),
                binding,
                enabled: true,
            });
            id
        };
        self.added.push(super::PaneRequest::Plot(id));
    }
    fn commands(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        let palette = theme::of(ui);
        let controlled = self.session.controlled();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut p.search)
                    .hint_text("Filter by name or code")
                    .desired_width(200.),
            );
            ui.separator();
            ui.label("Argument");
            ui.add(
                egui::TextEdit::singleline(&mut p.input)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(90.),
            )
            .on_hover_text("Signed 32-bit value sent with each command");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(controlled, egui::Button::new("Send code"))
                    .on_disabled_hover_text("Take Control to send commands")
                    .clicked()
                {
                    if p.address >= 65000 {
                        self.session.notice =
                            "Codes 65000 and above are library commands; use the list".into();
                    } else if let Ok(value) = p.input.trim().parse() {
                        let info = self.profile.command(p.address);
                        self.session.command(p.address, value, info.as_ref(), true);
                    } else {
                        self.session.notice = "The argument must be a signed 32-bit integer".into();
                    }
                }
                ui.add(
                    super::widgets::typed(egui::DragValue::new(&mut p.address)).range(0..=64999),
                );
                ui.label(RichText::new("Other code").color(palette.text_weak));
            });
        });
        ui.add_space(4.);
        let search = p.search.trim().to_lowercase();
        let mut commands: Vec<SysCommand> = self
            .profile
            .commands()
            .into_iter()
            .filter(|c| {
                search.is_empty()
                    || c.name.to_lowercase().contains(&search)
                    || c.code.to_string().contains(&search)
            })
            .collect();
        // The Profile's own commands come first; the library's flash and
        // reset commands sit below them, away from everyday use.
        commands.sort_by_key(|c| (65000..=65002).contains(&c.code));
        let argument = p.input.trim().to_string();
        let warn = colors::role(ui, Role::Warn);
        let mut send = None;
        use egui::TextStyle::{Body, Monospace, Small};
        let salt = (&p.id, "commands");
        let columns = [
            table_fit::column(ui, salt, 0, 60., || {
                table_fit::widest(ui, Monospace, commands.iter().map(|c| c.code.to_string()))
                    .max(table_fit::widest(ui, Small, ["CODE"]))
            }),
            // A critical mark, the name, and a "library" tag.
            table_fit::column(ui, salt, 1, 200., || {
                commands
                    .iter()
                    .map(|c| {
                        let library = (65000..=65002).contains(&c.code);
                        table_fit::widest(ui, Body, [c.name.as_str()])
                            + if c.critical { 22. } else { 0. }
                            + if library {
                                8. + table_fit::widest(ui, Small, ["library"])
                            } else {
                                0.
                            }
                    })
                    .fold(0., f32::max)
            }),
            table_fit::column(ui, salt, 2, 260., || {
                table_fit::widest(ui, Body, commands.iter().map(|c| c.description.as_str()))
            }),
        ];
        let mut table = egui_extras::TableBuilder::new(ui)
            .id_salt(salt)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for column in columns {
            table = table.column(column);
        }
        table
            .column(egui_extras::Column::remainder().at_least(table_fit::MIN_COLUMN))
            .header(22., |mut header| {
                for title in ["Code", "Command", "Description", ""] {
                    header.col(|ui| {
                        ui.label(theme::caption(ui, title));
                    });
                }
            })
            .body(|body| {
                body.rows(26., commands.len(), |mut row| {
                    let c = &commands[row.index()];
                    let library = (65000..=65002).contains(&c.code);
                    row.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(c.code.to_string())
                                    .monospace()
                                    .color(palette.text_weak),
                            );
                        });
                    });
                    row.col(|ui| {
                        if c.critical {
                            ui.label(RichText::new(super::icons::WARNING).color(warn))
                                .on_hover_text("Critical: asks for press-and-hold before sending");
                        }
                        ui.label(&c.name);
                        if library {
                            ui.label(RichText::new("library").small().color(palette.text_weak));
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&c.description).color(palette.text_weak));
                    });
                    row.col(|ui| {
                        let label = if c.critical {
                            RichText::new("Send").color(warn)
                        } else {
                            RichText::new("Send")
                        };
                        if ui
                            .add_enabled(controlled, egui::Button::new(label).small())
                            .on_hover_text(format!("Send {} with argument {argument}", c.name))
                            .on_disabled_hover_text("Take Control to send commands")
                            .clicked()
                        {
                            send = Some(c.code);
                        }
                        // The last send's outcome beside its button: a
                        // problem in its colour, a confirmed send as a
                        // plain tick. The words are on hover.
                        if let Some(outcome) = self.session.commands.get(&c.code) {
                            let (icon, color) =
                                match colors::value_status(true, None, None, Some(outcome)) {
                                    Some((role, icon, _))
                                        if outcome.status
                                            != super::session::OutcomeStatus::Confirmed =>
                                    {
                                        (icon, colors::role(ui, role))
                                    }
                                    _ => (super::icons::CHECK, palette.text_weak),
                                };
                            ui.label(RichText::new(icon).color(color))
                                .on_hover_text(outcome.label());
                        }
                    });
                });
            });
        if let Some(code) = send {
            match p.input.trim().parse::<i32>() {
                Ok(v) => {
                    let info = self.profile.command(code);
                    self.session.command(code, v, info.as_ref(), true)
                }
                Err(_) => {
                    self.session.notice = "The argument must be a signed 32-bit integer".into()
                }
            }
        }
    }
    fn inspector(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        let palette = theme::of(ui);
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some((s, e)) = self.session.selection.clone() {
                self.inspect(ui, p, s, &e);
            } else {
                ui.label(
                    RichText::new("Select an entry in a data pane to inspect it.")
                        .color(palette.text_weak),
                );
            }
            ui.add_space(10.);
            egui::CollapsingHeader::new(theme::caption(ui, "Read any address")).show(ui, |ui| {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("rawspace")
                        .selected_text(p.space.title())
                        .show_ui(ui, |ui| {
                            for s in Space::ALL {
                                ui.selectable_value(&mut p.space, s, s.title());
                            }
                        });
                    ui.add(
                        super::widgets::typed(egui::DragValue::new(&mut p.address))
                            .prefix("address "),
                    );
                    if ui
                        .add_enabled(self.session.connected(), egui::Button::new("Read"))
                        .clicked()
                    {
                        let e = self.profile.entry_at(p.space, p.address).unwrap_or(Entry {
                            address: p.address,
                            name: format!("ADDRESS_{}", p.address),
                            data_type: DataType::Int32,
                            writable: false,
                            array_size: None,
                        });
                        self.session.selection = Some((p.space, e));
                        self.session.raw_read(p.space, p.address);
                    }
                });
            });
        });
    }
    fn inspect(&mut self, ui: &mut egui::Ui, p: &mut Pane, s: Space, e: &Entry) {
        let palette = theme::of(ui);
        let writable = e.writable && s != Space::SysRegister;
        ui.label(
            RichText::new(&e.name)
                .family(egui::FontFamily::Name(super::fonts::SEMIBOLD.into()))
                .size(15.),
        );
        ui.label(theme::caption(
            ui,
            &format!(
                "{} · address {} · {} · {}",
                s.title(),
                e.address,
                e.data_type,
                if writable { "read/write" } else { "read-only" }
            ),
        ));
        self.session
            .interest(&Binding::new(s, e), self.profile, 250);
        let reading = self.session.readings.get(&(s, e.address)).cloned();
        let unit = self
            .profile
            .metadata(s, &e.name)
            .map(|m| m.unit.clone())
            .unwrap_or_default();
        ui.add_space(6.);
        // A value list from the metadata names the current value, if it matches.
        let state = reading.as_ref().filter(|r| r.valid).and_then(|r| {
            self.profile.metadata(s, &e.name).and_then(|m| {
                m.value_list
                    .iter()
                    .find(|v| v.value.trim().parse::<f64>().ok() == Some(e.decode(r.value)))
                    .map(|v| v.label.clone())
            })
        });
        ui.horizontal(|ui| {
            let text = reading
                .as_ref()
                .filter(|r| r.valid)
                .map_or("—".into(), |r| {
                    DisplayFormat::Native.format_with(e, r.value, self.profile.metadata(s, &e.name))
                });
            ui.label(RichText::new(text).monospace().size(26.));
            if !unit.is_empty() {
                ui.label(RichText::new(&unit).color(palette.text_weak));
            }
            if let Some(state) = state {
                ui.label(RichText::new(state).color(palette.accent));
            }
        });
        let (role, label) = colors::reading(self.session.connected(), reading.as_ref(), Some(250));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(colors::mark(role))
                    .small()
                    .color(colors::role(ui, role)),
            );
            ui.label(RichText::new(label).small().color(palette.text_weak));
            if let Some(r) = &reading {
                ui.label(
                    RichText::new(clock::time_of_day(r.timestamp))
                        .small()
                        .monospace()
                        .color(palette.text_weak),
                );
            }
        });
        if let Some(r) = reading.filter(|r| r.valid) {
            ui.add_space(8.);
            ui.label(theme::caption(ui, "Decoded"));
            let bits = format!("{:032b}", r.value as u32);
            let grouped = bits
                .as_bytes()
                .chunks(4)
                .map(|c| std::str::from_utf8(c).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" ");
            egui::Grid::new("inspector-decoded")
                .num_columns(2)
                .spacing([16., 4.])
                .show(ui, |ui| {
                    let meta = self.profile.metadata(s, &e.name);
                    if let Some((scale, offset)) = meta.and_then(Metadata::scaling) {
                        key(ui, "Raw");
                        ui.monospace(e.format(r.value));
                        ui.end_row();
                        key(ui, "Scaling");
                        ui.monospace(format!(
                            "× {} + {}",
                            format_number(scale),
                            format_number(offset)
                        ));
                        ui.end_row();
                    }
                    for (name, value) in [
                        ("Signed", r.value.to_string()),
                        ("Unsigned", (r.value as u32).to_string()),
                        ("Hex", format!("0x{:08X}", r.value as u32)),
                        ("Float", format_float(f32::from_bits(r.value as u32))),
                        ("Binary", grouped),
                    ] {
                        key(ui, name);
                        ui.add(egui::Label::new(RichText::new(value).monospace()).selectable(true));
                        ui.end_row();
                    }
                });
        }
        if let Some(m) = self.profile.metadata(s, &e.name).cloned() {
            if !m.description.is_empty() || !m.value_list.is_empty() {
                ui.add_space(8.);
                ui.label(theme::caption(ui, "Description"));
                if !m.description.is_empty() {
                    ui.label(&m.description);
                }
                egui::Grid::new("inspector-values")
                    .num_columns(2)
                    .spacing([16., 4.])
                    .show(ui, |ui| {
                        for v in &m.value_list {
                            ui.monospace(&v.value);
                            ui.label(&v.label);
                            ui.end_row();
                        }
                    });
            }
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui.button("Add to Plot").clicked() {
                self.add_series(s, e);
            }
            if ui
                .add_enabled(self.session.connected(), egui::Button::new("Read"))
                .clicked()
            {
                self.session.read(s, e);
            }
        });
        if writable {
            ui.add_space(6.);
            ui.label(theme::caption(ui, "Write"));
            ui.horizontal(|ui| {
                let blocked = if !self.session.connected() {
                    Some("Connect to a device first")
                } else if !self.session.controlled() {
                    Some("Take Control to write")
                } else {
                    None
                };
                write_field::show(
                    ui,
                    self.session,
                    egui::Id::unique(("inspector-write", &p.id, s, e.address)),
                    write_field::Target {
                        space: s,
                        entry: e,
                        meta: self.profile.metadata(s, &e.name),
                        format: DisplayFormat::Native,
                        confirm: false,
                        initial: "",
                    },
                    blocked,
                    140.,
                );
                if let Some(outcome) = self.session.writes.get(&(s, e.address)) {
                    colors::outcome_inline(ui, outcome);
                }
            });
        }
    }
    fn logs(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        let palette = theme::of(ui);
        let frozen_id = egui::Id::unique((&p.id, "log-frozen"));
        let frozen = ui.data(|d| d.get_temp::<Arc<VecDeque<LogEntry>>>(frozen_id));
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut p.search)
                    .hint_text("Filter messages  /")
                    .desired_width(220.),
            );
            take_search_focus(&field);
            controls::segmented(
                ui,
                &mut p.min_level,
                &[(0, "All"), (1, "Warnings"), (2, "Errors")],
            );
            egui::ComboBox::from_id_salt((&p.id, "source"))
                .width(110.)
                .selected_text(match p.log_source {
                    0 => "All sources",
                    n => LOG_SOURCES
                        .get(n as usize - 1)
                        .map_or("All sources", |(_, name)| *name),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.log_source, 0, "All sources");
                    for (i, (_, name)) in LOG_SOURCES.iter().enumerate() {
                        ui.selectable_value(&mut p.log_source, i as u8 + 1, *name);
                    }
                });
            // Pausing keeps the entries shown at that moment; new activity is
            // still collected and appears when the pause is released.
            let mut paused = frozen.is_some();
            if ui
                .toggle_value(&mut paused, "Pause")
                .on_hover_text("Stop adding new entries to this view")
                .changed()
            {
                ui.data_mut(|d| {
                    if paused {
                        d.insert_temp(frozen_id, Arc::new(self.session.logs.clone()));
                    } else {
                        d.remove_temp::<Arc<VecDeque<LogEntry>>>(frozen_id);
                    }
                });
            }
            if let Some(frozen) = &frozen {
                let since = frozen.back().map_or(f64::NEG_INFINITY, |l| l.timestamp);
                let new = self
                    .session
                    .logs
                    .iter()
                    .rev()
                    .take_while(|l| l.timestamp > since)
                    .count();
                ui.label(
                    RichText::new(format!("Paused · {new} new"))
                        .small()
                        .color(colors::role(ui, Role::Warn)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Export").clicked() {
                    let text = self
                        .session
                        .logs
                        .iter()
                        .map(|l| {
                            format!(
                                "{}\t{:?}\t{:?}\t{}",
                                clock::full(l.timestamp),
                                l.level,
                                l.category,
                                l.message
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.session.export(text, "activity.txt", "txt");
                }
                if controls::confirm_button(ui, ("clear-log", &p.id), "Clear") {
                    self.session.logs.clear();
                }
                ui.label(
                    RichText::new(format!("{} entries", self.session.logs.len()))
                        .small()
                        .color(palette.text_weak),
                );
            });
        });
        ui.add_space(4.);
        let severity = |level: &LogLevel| match level {
            LogLevel::Error => 2,
            LogLevel::Warning => 1,
            _ => 0,
        };
        let query = p.search.trim().to_lowercase();
        let shown = frozen.as_deref().unwrap_or(&self.session.logs);
        let rows: Vec<&LogEntry> = shown
            .iter()
            .filter(|l| severity(&l.level) >= p.min_level)
            .filter(|l| p.log_source == 0 || source_index(&l.category) + 1 == p.log_source as usize)
            .filter(|l| {
                query.is_empty()
                    || contains_ignore_case(&l.message, &query)
                    || l.packet_data
                        .as_ref()
                        .is_some_and(|d| contains_ignore_case(&d.analysis, &query))
            })
            .collect();
        if rows.is_empty() {
            ui.label(RichText::new("No activity to show.").color(palette.text_weak));
            return;
        }
        // A selected packet opens the inspector: bytes and decoded fields.
        let selected_id = egui::Id::unique((&p.id, "log-selected"));
        let selected = ui.data(|d| d.get_temp::<(f64, String)>(selected_id));
        if let Some(packet) = selected.as_ref().and_then(|(time, message)| {
            rows.iter()
                .find(|l| l.timestamp == *time && &l.message == message)
                .and_then(|l| l.packet_data.as_ref())
        }) {
            if packet_inspector(ui, packet) {
                ui.data_mut(|d| d.remove_temp::<(f64, String)>(selected_id));
            }
            ui.add_space(6.);
        }
        // One line per entry so only visible rows are laid out, however long
        // the log grows; packet details stay on the same line.
        let dark = ui.visuals().dark_mode;
        let mut clicked = None;
        egui_extras::TableBuilder::new(ui)
            .id_salt((&p.id, "log"))
            .striped(true)
            .sense(egui::Sense::click())
            .stick_to_bottom(frozen.is_none())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(egui_extras::Column::exact(96.))
            .column(egui_extras::Column::exact(78.))
            .column(egui_extras::Column::initial(92.).clip(true))
            .column(egui_extras::Column::remainder().clip(true))
            .header(22., |mut header| {
                for title in ["Time", "Level", "Source", "Message"] {
                    header.col(|ui| {
                        ui.label(theme::caption(ui, title));
                    });
                }
            })
            .body(|body| {
                body.rows(22., rows.len(), |mut row| {
                    let l = rows[row.index()];
                    let color = log_color(dark, &l.level);
                    row.set_selected(
                        selected
                            .as_ref()
                            .is_some_and(|(t, m)| *t == l.timestamp && m == &l.message),
                    );
                    row.col(|ui| {
                        ui.label(
                            RichText::new(clock::time_of_day(l.timestamp))
                                .monospace()
                                .color(palette.text_weak),
                        )
                        .on_hover_text(clock::full(l.timestamp));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new("●").small().color(color));
                        ui.label(RichText::new(log_level_name(&l.level)).small().color(color));
                    });
                    row.col(|ui| {
                        ui.label(
                            RichText::new(log_category_name(&l.category))
                                .small()
                                .color(palette.text_weak),
                        );
                    });
                    row.col(|ui| {
                        let message = ui.label(RichText::new(&l.message).color(palette.text));
                        if let Some(packet) = &l.packet_data {
                            message.on_hover_text(format!(
                                "{}\n{}\n→ {}",
                                packet.hex_data, packet.analysis, packet.destination
                            ));
                            ui.label(
                                RichText::new(&packet.hex_data)
                                    .monospace()
                                    .color(palette.text_weak),
                            );
                        }
                    });
                    if row.response().clicked() && l.packet_data.is_some() {
                        clicked = Some((l.timestamp, l.message.clone()));
                    }
                });
            });
        if let Some(selection) = clicked {
            ui.data_mut(|d| d.insert_temp(selected_id, selection));
        }
    }
    fn plot(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        let pass = ui.ctx().cumulative_pass_nr();
        // A linked Plot takes the group's time settings before drawing them.
        let shared = PlotLink::load(ui.ctx(), pass);
        if p.plot_linked {
            if let Some(link) = &shared {
                link.apply(p);
            }
        }
        let before = (p.plot_linked, p.auto, p.frozen, p.plot_span, p.cursors);
        let range_id = egui::Id::unique((&p.id, "visible-range"));
        // Wraps in a narrow pane instead of running past its edge.
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut p.plot_linked, "Link time").on_hover_text(
                "Share the time axis, window, Pause, Follow live and crosshair with every \
                 other linked Plot",
            );
            ui.checkbox(&mut p.auto, "Follow live");
            // Pausing freezes this pane's view; recording continues.
            let mut paused = p.frozen.is_some();
            if ui
                .checkbox(&mut paused, "Pause")
                .on_hover_text("Freeze this plot, or every linked Plot. Data keeps recording.")
                .changed()
            {
                p.frozen = paused.then(|| crate::communicator::now_ms() / 1000.);
            }
            if ui
                .button("Clear data")
                .on_hover_text("Remove every plot's samples; the notice offers Undo")
                .clicked()
            {
                self.session.clear_histories();
            }
            egui::ComboBox::from_id_salt((&p.id, "window"))
                .selected_text(if p.plot_span > 0. {
                    span_label(p.plot_span)
                } else {
                    format!("Window: {}", span_label(self.prefs.time_span))
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.plot_span, 0., "Preferences default");
                    for seconds in [10., 30., 60., 300., 900., 3600.] {
                        ui.selectable_value(&mut p.plot_span, seconds, span_label(seconds));
                    }
                })
                .response
                .on_hover_text("How much time this plot shows");
            // This Plot's sampling time, or the Preferences one.
            egui::ComboBox::from_id_salt((&p.id, "sampling"))
                .selected_text(if p.plot_poll_ms > 0 {
                    format!("Sampling: {} ms", p.plot_poll_ms)
                } else {
                    format!("Sampling: {} ms", self.prefs.plot_poll_ms)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut p.plot_poll_ms,
                        0,
                        format!("Preferences ({} ms)", self.prefs.plot_poll_ms),
                    );
                    for ms in [50, 100, 200, 250, 500, 1000, 2000, 5000] {
                        ui.selectable_value(&mut p.plot_poll_ms, ms, format!("{ms} ms"));
                    }
                })
                .response
                .on_hover_text(
                    "How often this Plot's traces are read. A trace shown in several Plots \
                     is read as often as the fastest of them asks.",
                );
            // Says so when the device answers less often than this Plot asks.
            let asked = if p.plot_poll_ms > 0 {
                p.plot_poll_ms
            } else {
                self.prefs.plot_poll_ms
            };
            let now = crate::communicator::now_ms() / 1000.;
            let slowest = self
                .series
                .iter()
                .filter(|s| p.plot_series.contains(&s.id))
                .filter_map(|s| {
                    let h = self
                        .session
                        .histories
                        .get(&(s.binding.space, s.binding.address))?;
                    recent_spacing(h, now)
                })
                .fold(None, |slowest: Option<f64>, dt| {
                    Some(slowest.map_or(dt, |s| s.max(dt)))
                });
            if let Some(got) = slowest.filter(|_| self.session.connected() && p.frozen.is_none()) {
                let got_ms = got * 1000.;
                if got_ms > asked as f64 * 1.5 {
                    ui.label(
                        RichText::new(format!("{} ≈ {got_ms:.0} ms", super::icons::WARNING))
                            .color(colors::role(ui, Role::Warn)),
                    )
                    .on_hover_text(format!(
                        "This Plot asks for a sample every {asked} ms, but the slowest trace \
                         gets one about every {got_ms:.0} ms. The device or the link answers \
                         fewer requests than all polling asks for; the status bar shows the \
                         request rate."
                    ));
                }
            }
            // Any other window, typed: "45 min", "2 h", "1 h 30 min", "90 s".
            let custom = egui::Id::unique((&p.id, "custom-window"));
            let mut text = ui
                .data(|d| d.get_temp::<String>(custom))
                .unwrap_or_default();
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("Custom")
                        .desired_width(80.),
                )
                .on_hover_text(
                    "Type a window and press Enter: 45 min, 2 h, 1 h 30 min, 90 s. \
                     A bare number is seconds; up to 7 days.",
                );
            // Read after the field takes this frame's typing.
            let parsed = parse_span(&text);
            if !text.trim().is_empty() && parsed.is_none() {
                super::write_field::outline(ui, field.rect, Role::Warn);
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(seconds) = parsed {
                    p.plot_span = seconds;
                    text.clear();
                }
            }
            ui.data_mut(|d| d.insert_temp(custom, text));
            // Display options sit in one menu; its label counts those on, so
            // a changed view is never hidden.
            let on = [p.normalise, p.plot_stats, p.cursors.is_some(), p.show_raw]
                .iter()
                .filter(|&&on| on)
                .count();
            let view = if on == 0 {
                "View".to_string()
            } else {
                format!("View · {on} on")
            };
            ui.menu_button(view, |ui| {
                ui.checkbox(&mut p.normalise, "Normalise").on_hover_text(
                    "Draw each trace as 0–100 % of its own range, so values of very different \
                     size share the plot. The read-out still shows real values.",
                );
                if p.trace_average.values().any(|&n| n > 1) {
                    ui.checkbox(&mut p.show_raw, "Show raw")
                        .on_hover_text("Also draw each averaged trace's raw samples, faintly");
                }
                ui.checkbox(&mut p.plot_stats, "Stats").on_hover_text(
                    "Current, minimum, maximum, mean, peak-to-peak and standard deviation of \
                     each trace over the visible time, or between the cursors",
                );
                let mut cursors = p.cursors.is_some();
                if ui
                    .checkbox(&mut cursors, "Cursors")
                    .on_hover_text("Two cursors, A and B, to drag over a span of time")
                    .changed()
                {
                    p.cursors = cursors.then(|| {
                        // A third and two thirds of the way across the view.
                        let [from, to] = ui
                            .ctx()
                            .data(|d| d.get_temp::<[f64; 2]>(range_id))
                            .unwrap_or_else(|| {
                                let now = crate::communicator::now_ms() / 1000.;
                                [now - 60., now]
                            });
                        let third = (to - from) / 3.;
                        [from + third, to - third]
                    });
                }
            })
            .response
            .on_hover_text("Normalise, statistics and cursors");
            ui.separator();
            let recording = self.session.recording.as_ref().map(|r| {
                let seconds = (crate::communicator::now_ms() - r.started) / 1000.;
                format!("Stop · {} samples · {:.0} s", r.samples, seconds)
            });
            let record = match &recording {
                Some(text) => ui.add(
                    egui::Button::new(
                        RichText::new(format!("● {text}")).color(colors::role(ui, Role::Error)),
                    )
                    .selected(true),
                ),
                None => ui.button("● Record"),
            };
            if record
                .on_hover_text("Record every reading to a CSV file for later replay")
                .clicked()
            {
                self.session.toggle_recording();
            }
            if recording.is_some() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
            let replay = ImportTarget::Recording { pane: p.id.clone() };
            if ui
                .button("Replay…")
                .on_hover_text("Load a recording into this plot")
                .clicked()
            {
                self.session
                    .pick_file(replay.clone(), "DSHub recording", &["csv"]);
            }
            if let Some(import) = self.session.take_import(&replay) {
                match import {
                    Ok(text) => self.replay(p, &text),
                    Err(e) => self.session.notice = e,
                }
            }
            ui.menu_button("Export", |ui| {
                if ui
                    .button("Export PNG")
                    .on_hover_text("Save an image of this plot")
                    .clicked()
                {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::unique((&p.id, "png")), true));
                    ui.close();
                }
                if ui.button("Export CSV").clicked() {
                    let mut csv = "series,time,value\n".to_string();
                    for s in self.series.iter().filter(|s| p.plot_series.contains(&s.id)) {
                        if let Some(h) = self
                            .session
                            .histories
                            .get(&(s.binding.space, s.binding.address))
                        {
                            for point in h {
                                csv.push_str(&format!(
                                    "{},{:.3},{}\n",
                                    csv_cell(&s.binding.name),
                                    point[0],
                                    point[1]
                                ));
                            }
                        }
                    }
                    self.session.export(csv, "plot.csv", "csv");
                    ui.close();
                }
            });
        });
        // This Plot's own traces; others in the Profile are offered by Add
        // trace. Removing one takes it from this Plot alone.
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (index, s) in self.series.iter_mut().enumerate() {
                let Some(position) = p.plot_series.iter().position(|id| id == &s.id) else {
                    continue;
                };
                ui.label(RichText::new(&s.binding.name).monospace());
                if !s.binding.matches(self.profile) {
                    ui.colored_label(colors::role(ui, Role::Warn), "Needs review");
                    if let Some(e) = self.profile.resolve(&s.binding) {
                        if ui.small_button("Follow entry").clicked() {
                            s.binding = Binding::new(s.binding.space, &e);
                        }
                    }
                }
                // Avg: a moving average over this trace's samples.
                let average = p.trace_average.get(&s.id).copied().filter(|&n| n > 1);
                let spacing = self
                    .session
                    .histories
                    .get(&(s.binding.space, s.binding.address))
                    .and_then(sample_spacing);
                let label = match average {
                    Some(n) => {
                        RichText::new(format!("avg {n}")).color(colors::role(ui, Role::Accent))
                    }
                    None => RichText::new("Avg").color(theme::of(ui).text_weak),
                };
                ui.menu_button(label, |ui| {
                    ui.label(RichText::new("Moving average").strong());
                    let mut n = average.unwrap_or(16);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut n)
                                .range(2..=10_000)
                                .suffix(" samples"),
                        );
                        if let Some(dt) = spacing {
                            ui.label(
                                RichText::new(format!("≈ {}", duration_label(dt * n as f64)))
                                    .color(theme::of(ui).text_weak),
                            );
                        }
                    });
                    if average.is_some() || ui.button("Average").clicked() {
                        p.trace_average.insert(s.id.clone(), n);
                    }
                    if average.is_some() && ui.button("Off").clicked() {
                        p.trace_average.remove(&s.id);
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Draw a moving average of this trace");
                // Σ: whether this trace has a row in the statistics table.
                if p.plot_stats {
                    let shown = !p.stats_hidden.contains(&s.id);
                    let label = RichText::new("Σ").color(if shown {
                        colors::role(ui, Role::Accent)
                    } else {
                        theme::of(ui).text_weak
                    });
                    if ui
                        .add(egui::Button::new(label).small().selected(shown))
                        .on_hover_text(if shown {
                            "Hide this trace's statistics"
                        } else {
                            "Show this trace's statistics"
                        })
                        .clicked()
                    {
                        if shown {
                            p.stats_hidden.push(s.id.clone());
                        } else {
                            p.stats_hidden.retain(|id| id != &s.id);
                        }
                    }
                }
                if ui
                    .small_button(super::icons::CLOSE)
                    .on_hover_text("Remove this trace from this Plot")
                    .clicked()
                {
                    remove = Some((index, position));
                }
                ui.add_space(6.);
            }
            let others: Vec<(String, String)> = self
                .series
                .iter()
                .filter(|s| !p.plot_series.contains(&s.id))
                .map(|s| (s.id.clone(), s.binding.name.clone()))
                .collect();
            if !others.is_empty() {
                ui.menu_button("Add trace…", |ui| {
                    for (id, name) in others {
                        if ui.button(RichText::new(name).monospace()).clicked() {
                            p.plot_series.push(id);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Add a trace another Plot in this Profile uses");
            }
        });
        if let Some((index, position)) = remove {
            let id = p.plot_series.remove(position);
            if let Some(series) = self.series.iter().find(|s| s.id == id) {
                self.session.removed(
                    format!("Removed trace {}", series.binding.name),
                    super::session::Undo::Trace {
                        index,
                        series: series.clone(),
                        pane: p.id.clone(),
                        position,
                    },
                );
            }
        }
        if p.plot_series.is_empty() {
            ui.label("Click Plot beside an entry to add a trace.");
        }
        let mut link = p.plot_linked.then(|| {
            let newly = !before.0;
            match shared {
                // Joining a group adopts its settings.
                Some(link) if newly => {
                    link.apply(p);
                    link
                }
                Some(mut link) => {
                    if (p.auto, p.frozen, p.plot_span, p.cursors)
                        != (before.1, before.2, before.3, before.4)
                    {
                        link.auto = p.auto;
                        link.frozen = p.frozen;
                        link.span = p.plot_span;
                        link.cursors = p.cursors;
                    }
                    link
                }
                None => PlotLink {
                    auto: p.auto,
                    frozen: p.frozen,
                    span: p.plot_span,
                    cursors: p.cursors,
                    now: 0.,
                    now_pass: 0,
                    pass,
                    pointer: None,
                    pointer_owner: String::new(),
                },
            }
        });
        if let Some(link) = &mut link {
            link.pass = pass;
            // One "now" per frame, so every linked Plot ends at the same time.
            if link.now_pass != pass {
                link.now = crate::communicator::now_ms() / 1000.;
                link.now_pass = pass;
            }
        }
        let linked_end = link.as_ref().map(|l| p.frozen.unwrap_or(l.now));
        let span_changed = p.plot_span != before.3;
        let span = if p.plot_span > 0. {
            p.plot_span
        } else {
            self.prefs.time_span
        };
        // Each drawn line, and what its statistics row needs. An averaged
        // trace draws its average, and its raw samples too with Show raw.
        // A view that is not following live shows the range the user zoomed
        // or moved to. Only that range, with a margin, is drawn: a line far
        // outside the view still costs time, and a dashed line costs one
        // shape for each dash along all of its length.
        let visible = (!p.auto)
            .then(|| ui.ctx().data(|d| d.get_temp::<[f64; 2]>(range_id)))
            .flatten();
        let view = visible.map(|[from, to]| {
            let margin = (to - from) * 0.25;
            [from - margin, to + margin]
        });
        // Thinning columns of at most one pixel, at fixed times.
        let column = column_width(
            visible.map_or(span, |[from, to]| to - from),
            ui.available_width(),
        );
        let mut sources: Vec<StatSource> = vec![];
        let mut traces: Vec<(String, Vec<[f64; 2]>)> = vec![];
        // For each trace, the index where each line after the first starts.
        let mut breaks: Vec<Vec<usize>> = vec![];
        let mut drawn = 0;
        for s in self
            .series
            .iter()
            .filter(|s| p.plot_series.contains(&s.id) && s.binding.matches(self.profile))
        {
            let key = (s.binding.space, s.binding.address);
            let Some(h) = self.session.histories.get(&key) else {
                continue;
            };
            let Some(end) = linked_end
                .or(p.frozen)
                .or_else(|| h.back().map(|last| last[0]))
            else {
                continue;
            };
            // Plot in engineering units, as tables and widgets show them.
            let scaling = self
                .profile
                .metadata(s.binding.space, &s.binding.name)
                .and_then(Metadata::scaling);
            let average = p.trace_average.get(&s.id).copied().filter(|&n| n > 1);
            let [from, to] = view.unwrap_or([end - span, end]);
            let source = |average: Option<usize>| StatSource {
                id: s.id.clone(),
                key,
                scaling,
                average,
                colour: drawn,
                faint: average.is_none() && p.trace_average.get(&s.id).is_some_and(|&n| n > 1),
            };
            let raw = window(h, from, to);
            let gap = gap_limit(&raw);
            if average.is_none() || p.show_raw {
                let Drawn {
                    mut points,
                    breaks: lines,
                } = thin(&raw, column, gap);
                for point in &mut points {
                    point[1] = scaled(point[1], scaling);
                }
                let name = if average.is_some() {
                    format!("{} · raw", s.binding.name)
                } else {
                    s.binding.name.clone()
                };
                sources.push(source(None));
                traces.push((name, points));
                breaks.push(lines);
            }
            if let Some(n) = average {
                let Drawn {
                    points,
                    breaks: lines,
                } = thin(&averaged(h, from, to, n, scaling), column, gap);
                sources.push(source(Some(n)));
                traces.push((format!("{} · avg {n}", s.binding.name), points));
                breaks.push(lines);
            }
            drawn += 1;
        }
        if traces.iter().all(|(_, points)| points.is_empty()) {
            ui.add_space(24.);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if p.plot_series.is_empty() {
                        "Add a trace above, or choose Plot on an entry."
                    } else if self.session.connected() {
                        "Waiting for samples…"
                    } else {
                        "Connect to a device to record samples."
                    })
                    .color(theme::of(ui).text_weak),
                );
            });
            return;
        }
        // Normalised: each trace becomes a percentage of its own range, shared
        // by its raw and averaged lines so they stay on top of each other. The
        // (minimum, range) pairs turn read-out values back into real ones.
        let ranges: Vec<Option<(f64, f64)>> = {
            let mut bounds: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
            for (source, (_, points)) in sources.iter().zip(&traces) {
                let b = bounds
                    .entry(source.colour)
                    .or_insert((f64::INFINITY, f64::NEG_INFINITY));
                for p in points {
                    *b = (b.0.min(p[1]), b.1.max(p[1]));
                }
            }
            sources
                .iter()
                .zip(traces.iter_mut())
                .map(|(source, (_, points))| {
                    let (low, high) = bounds[&source.colour];
                    if !p.normalise || !low.is_finite() {
                        return None;
                    }
                    let range = if high > low { high - low } else { 1. };
                    for point in points.iter_mut() {
                        point[1] = (point[1] - low) / range * 100.;
                    }
                    Some((low, range))
                })
                .collect()
        };
        let newest = linked_end.unwrap_or_else(|| {
            traces
                .iter()
                .filter_map(|(_, points)| points.last().map(|p| p[0]))
                .fold(f64::NEG_INFINITY, f64::max)
        });
        // Room under the chart for the cursor line and the statistics table.
        let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let caption = if p.plot_stats || p.cursors.is_some() {
            row + 4.
        } else {
            0.
        };
        let with_stats = sources
            .iter()
            .filter(|s| !p.stats_hidden.contains(&s.id))
            .count();
        let table = if p.plot_stats {
            ((with_stats.max(1) + 1) as f32 * row + 8.).min(ui.available_height() * 0.4)
        } else {
            0.
        };
        let names: Vec<String> = traces.iter().map(|(name, _)| name.clone()).collect();
        let drag_id = egui::Id::unique((&p.id, "cursor-drag"));
        let near_id = egui::Id::unique((&p.id, "cursor-near"));
        let dragging = ui.ctx().data(|d| d.get_temp::<usize>(drag_id));
        let near = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(near_id))
            .unwrap_or(false);
        // The traces hidden in the legend do not set the vertical range. A
        // fixed plot id lets DSHub read them from the plot's memory.
        let plot_id = egui::Id::unique((&p.id, "plot-chart"));
        let hidden = egui_plot::PlotMemory::load(ui.ctx(), plot_id)
            .map(|m| m.hidden_items)
            .unwrap_or_default();
        let shown: Vec<bool> = traces
            .iter()
            .map(|(name, _)| !hidden.contains(&egui_plot::ItemId::new(name)))
            .collect();
        // Hiding or showing a trace fits the vertical range to the visible
        // traces again, also when the Plot does not follow the live data.
        let hidden_key: Vec<u64> = {
            let mut key: Vec<u64> = hidden.iter().map(|id| id.value()).collect();
            key.sort_unstable();
            key
        };
        let hidden_id = egui::Id::unique((&p.id, "hidden-traces"));
        let hidden_changed = ui
            .ctx()
            .data_mut(|d| d.get_temp::<Vec<u64>>(hidden_id))
            .is_some_and(|before| before != hidden_key);
        ui.ctx().data_mut(|d| d.insert_temp(hidden_id, hidden_key));
        let mut plot = egui_plot::Plot::new((&p.id, "chart"))
            .id(plot_id)
            .legend(egui_plot::Legend::default().position(egui_plot::Corner::LeftTop))
            .height((ui.available_height() - 8. - caption - table).max(100.))
            .x_axis_formatter(|mark, _| clock::short_time(mark.value * 1000.))
            // No grid lines closer than 24 px: dense minor lines are noise.
            .grid_spacing(24.0..=300.0)
            .y_axis_formatter(|mark, range| {
                // A label at the bottom edge would collide with the time
                // labels under the plot, so it is left out.
                let span = range.end() - range.start();
                if span > 0. && mark.value - range.start() < span * 0.03 {
                    String::new()
                } else {
                    // egui_plot's own precision: one decimal per tenth of a step.
                    let decimals = -mark.step_size.log10().round() as usize;
                    egui::emath::format_with_decimals_in_range(mark.value, decimals..=decimals)
                }
            })
            // The crosshair read-out below lists every trace at once.
            .label_formatter(|_| None)
            .show_x(false)
            .show_y(false);
        // Pressing on a cursor drags the cursor, not the view.
        // Ctrl+scroll and pinch zoom the whole interface, never the Plot;
        // a plain scroll zooms the Plot (below).
        plot = plot
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_drag(dragging.is_none() && !near);
        if link.is_some() {
            plot = plot.link_axis(egui::Id::unique("linked-plot-time-axis"), [true, false]);
        }
        // The pointer's time in another linked Plot, shown here as well.
        let elsewhere = link
            .as_ref()
            .filter(|l| l.pointer_owner != p.id)
            .and_then(|l| l.pointer);
        let crosshair = theme::of(ui).text_weak.gamma_multiply(0.6);

        let response = theme::plot_tone(ui, |ui| {
            plot.show(ui, |plot_ui| {
                // Scroll zooms the time axis around the pointer; Shift+scroll
                // zooms the value axis. A Plot that follows live keeps
                // following with the new window width.
                if plot_ui.response().hovered() {
                    let (delta, shift) = plot_ui
                        .ctx()
                        .input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
                    // egui turns Shift+wheel into a horizontal scroll.
                    let amount = delta.x + delta.y;
                    if amount != 0. {
                        plot_ui
                            .ctx()
                            .input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
                        let factor = (amount / 200.).exp();
                        if shift {
                            // The value axis is fitted while following, so a
                            // value zoom stops following.
                            p.auto = false;
                            plot_ui.zoom_bounds_around_hovered(egui::vec2(1., factor));
                        } else if p.auto {
                            p.plot_span = (span / f64::from(factor)).clamp(0.1, 7. * 86_400.);
                        } else {
                            plot_ui.zoom_bounds_around_hovered(egui::vec2(factor, 1.));
                        }
                    }
                }
                // A newly chosen window applies to the view even when it is
                // not following, ending at the newest sample shown.
                if !p.auto && span_changed && newest.is_finite() {
                    plot_ui.set_plot_bounds_x(newest - span..=newest);
                }
                let visible_traces: Vec<&[[f64; 2]]> = traces
                    .iter()
                    .zip(&shown)
                    .filter(|(_, shown)| **shown)
                    .map(|((_, points), _)| points.as_slice())
                    .collect();
                if p.auto && newest.is_finite() {
                    // Follow the newest sample and fit Y to the visible traces.
                    let [low, high] = fit_range(&visible_traces, f64::NEG_INFINITY, f64::INFINITY);
                    plot_ui.set_plot_bounds(egui_plot::PlotBounds::from_min_max(
                        [newest - span, low],
                        [newest, high],
                    ));
                } else if hidden_changed {
                    // Not following: keep the time range, fit Y to the
                    // visible traces in it.
                    let bounds = plot_ui.plot_bounds();
                    let (from, to) = (bounds.min()[0], bounds.max()[0]);
                    let in_view = visible_traces
                        .iter()
                        .any(|t| t.iter().any(|p| (from..=to).contains(&p[0])));
                    if in_view {
                        let [low, high] = fit_range(&visible_traces, from, to);
                        plot_ui.set_plot_bounds_y(low..=high);
                    } else if newest.is_finite() {
                        // With every trace hidden, the plot had no item and
                        // lost its time range. Show the window again.
                        let [low, high] = fit_range(&visible_traces, newest - span, newest);
                        plot_ui.set_plot_bounds(egui_plot::PlotBounds::from_min_max(
                            [newest - span, low],
                            [newest, high],
                        ));
                    }
                }
                // Crosshair: each trace's sample nearest the pointer's time.
                // It is painted over the plot afterwards, not added as a plot
                // item, so it never takes part in automatic bounds.
                let own = plot_ui
                    .pointer_coordinate()
                    .filter(|_| plot_ui.response().contains_pointer())
                    .map(|pointer| pointer.x);
                let time = own.or(elsewhere);
                let x = time.map(|t| plot_ui.screen_from_plot(egui_plot::PlotPoint::new(t, 0.)).x);
                let readout: Vec<(String, [f64; 2])> = time
                    .map(|time| {
                        traces
                            .iter()
                            .zip(&ranges)
                            .filter_map(|((name, points), range)| {
                                nearest(points, time).map(|mut point| {
                                    if let Some((low, range)) = range {
                                        point[1] = point[1] / 100. * range + low;
                                    }
                                    (name.clone(), point)
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let dark = plot_ui.ctx().global_style().visuals.dark_mode;
                for ((source, (name, points)), breaks) in sources.iter().zip(traces).zip(breaks) {
                    // Theme colours, and dashes past the fourth trace, so
                    // traces are told apart without relying on hue alone. Raw
                    // samples behind an average are faint.
                    let (mut colour, dashed) = theme::trace(dark, source.colour);
                    if source.faint {
                        colour = colour.gamma_multiply(0.35);
                    }
                    // A dashed line costs one shape for each dash along its
                    // length on the screen. Noisy data, or a zoomed view, can
                    // make that length enormous, and then the dashes are not
                    // visible: such a line is drawn solid.
                    let dashed = dashed
                        && !source.faint
                        && screen_length(plot_ui, &points) <= MAX_DASHED_LENGTH;
                    // Each part between two gaps is a separate line, with the
                    // same name, so the legend shows the trace once. egui_plot
                    // must not change dense lines into filled bands: the
                    // thinning above already keeps the top and the bottom of
                    // each pixel column.
                    let drawn = Drawn { points, breaks };
                    for part in drawn.lines() {
                        let mut line = egui_plot::Line::new(name.clone(), part.to_vec())
                            .color(colour)
                            .allow_band(false);
                        if dashed {
                            line = line.style(egui_plot::LineStyle::dashed_dense());
                        }
                        plot_ui.line(line);
                    }
                }
                (own, time, x, readout)
            })
        });
        let rect = response.response.rect;
        let transform = response.transform;
        let bounds = transform.bounds();
        let visible = [bounds.min()[0], bounds.max()[0]];
        ui.ctx().data_mut(|d| d.insert_temp(range_id, visible));
        // Cursors: drawn over the chart and dragged by their line.
        let mut moved_cursor = false;
        if let Some(cursors) = &mut p.cursors {
            let pointer = ui.ctx().pointer_latest_pos();
            let xs = cursors.map(|t| transform.position_from_point_x(t));
            let hovered = pointer.filter(|pos| rect.contains(*pos)).and_then(|pos| {
                (0..2)
                    .filter(|&i| (xs[i] - pos.x).abs() <= 6.)
                    .min_by(|&a, &b| (xs[a] - pos.x).abs().total_cmp(&(xs[b] - pos.x).abs()))
            });
            let (pressed, down) =
                ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
            let mut drag = dragging.filter(|_| down);
            if pressed && drag.is_none() {
                drag = hovered;
            }
            if let (Some(i), Some(pos)) = (drag, pointer) {
                let t = transform.value_from_position(pos).x;
                if t != cursors[i] {
                    cursors[i] = t;
                    moved_cursor = true;
                }
            }
            ui.ctx().data_mut(|d| {
                match drag {
                    Some(i) => {
                        d.insert_temp(drag_id, i);
                    }
                    None => {
                        d.remove_temp::<usize>(drag_id);
                    }
                }
                d.insert_temp(near_id, hovered.is_some());
            });
            if hovered.is_some() || drag.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            let accent = colors::role(ui, Role::Accent);
            let painter = ui.painter_at(rect);
            for (i, t) in cursors.iter().enumerate() {
                let x = transform.position_from_point_x(*t);
                if !(rect.left()..=rect.right()).contains(&x) {
                    continue;
                }
                let width = if drag == Some(i) || hovered == Some(i) {
                    2.
                } else {
                    1.
                };
                painter.vline(x, rect.y_range(), egui::Stroke::new(width, accent));
                painter.text(
                    egui::pos2(x + 4., rect.bottom() - 4.),
                    egui::Align2::LEFT_BOTTOM,
                    ["A", "B"][i],
                    egui::FontId::monospace(12.),
                    accent,
                );
            }
        } else {
            ui.ctx().data_mut(|d| {
                d.remove_temp::<usize>(drag_id);
                d.remove_temp::<bool>(near_id);
            });
        }
        let (own, time, x, readout) = &response.inner;
        if let Some(link) = &mut link {
            if moved_cursor {
                link.cursors = p.cursors;
            }
            let pointer = match own {
                Some(t) => Some(*t),
                None if link.pointer_owner == p.id => None,
                None => link.pointer,
            };
            if pointer != link.pointer {
                link.pointer = pointer;
                link.pointer_owner = p.id.clone();
                // Other linked Plots draw the crosshair on their next pass.
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            link.store(ui.ctx());
        }
        if let (Some(time), Some(x)) = (time, x) {
            let x = x.clamp(rect.left(), rect.right());
            let painter = ui.painter_at(rect);
            let stroke = egui::Stroke::new(1_f32, crosshair);
            painter.vline(x, rect.y_range(), stroke);
            // The hovered Plot also marks the pointer's height. A linked Plot
            // showing only the time has no height of its own to mark.
            if own.is_some() {
                if let Some(pos) = ui.ctx().pointer_latest_pos().filter(|p| rect.contains(*p)) {
                    painter.hline(rect.x_range(), pos.y, stroke);
                }
            }
            // Shown directly rather than as a hover tooltip, which egui hides
            // while the pointer moves.
            let time = clock::time_of_day(time * 1000.);
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique((&p.id, "crosshair")),
                if own.is_some() {
                    egui::PopupAnchor::Pointer
                } else {
                    egui::PopupAnchor::Position(egui::pos2(x + 12., rect.top() + 12.))
                },
            )
            .show(|ui| {
                ui.label(RichText::new(time).color(theme::of(ui).text_weak));
                // Values are right-aligned in a column as wide as the widest
                // one; a right-to-left layout would stretch the read-out to
                // the widest a tooltip may be.
                let values: Vec<String> = readout
                    .iter()
                    .map(|(_, point)| format_float(point[1] as f32))
                    .collect();
                let width = table_fit::widest(ui, egui::TextStyle::Monospace, values.clone());
                let height = ui.text_style_height(&egui::TextStyle::Body);
                egui::Grid::new("crosshair")
                    .num_columns(2)
                    .spacing([16., 2.])
                    .show(ui, |ui| {
                        for ((name, _), value) in readout.iter().zip(values) {
                            ui.label(name);
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, height),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.monospace(value);
                                },
                            );
                            ui.end_row();
                        }
                    });
            });
        }
        let png = egui::Id::unique((&p.id, "png"));
        if ui.ctx().data_mut(|d| d.remove_temp::<bool>(png)).is_some() {
            // The image arrives in a callback after the frame is drawn; it
            // waits in temporary memory until `save_plot_shots` saves it.
            let ctx = ui.ctx().clone();
            let rect = response.response.rect;
            let scale = ui.ctx().pixels_per_point();
            ui.ctx().request_screenshot(move |image| {
                ctx.data_mut(|d| {
                    let mut shots = d
                        .get_temp::<Vec<PlotShot>>(egui::Id::unique(PLOT_SHOTS))
                        .unwrap_or_default();
                    shots.push(PlotShot { rect, scale, image });
                    d.insert_temp(egui::Id::unique(PLOT_SHOTS), shots);
                });
                ctx.request_repaint();
            });
        }
        // The span the numbers cover: between the cursors, or what is visible.
        if let Some([a, b]) = p.cursors {
            ui.horizontal(|ui| {
                let accent = colors::role(ui, Role::Accent);
                ui.label(RichText::new("Cursors").color(accent));
                ui.monospace(format!(
                    "A {}   B {}   Δt {}",
                    clock::time_of_day(a * 1000.),
                    clock::time_of_day(b * 1000.),
                    duration_label(b - a)
                ));
            });
        } else if p.plot_stats {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Visible").color(theme::of(ui).text_weak));
                ui.monospace(format!(
                    "{} → {}",
                    clock::time_of_day(visible[0] * 1000.),
                    clock::time_of_day(visible[1] * 1000.)
                ));
            });
        }
        if p.plot_stats {
            let [from, to] = match p.cursors {
                Some([a, b]) => [a.min(b), a.max(b)],
                None => visible,
            };
            let dark = ui.visuals().dark_mode;
            // A row for each drawn line: raw, averaged, or both.
            let rows: Vec<StatRow> = sources
                .iter()
                .zip(names)
                .filter(|(source, _)| !p.stats_hidden.contains(&source.id))
                .map(|(source, name)| {
                    let history = self.session.histories.get(&source.key);
                    let (stats, at) = match (history, source.average) {
                        (None, _) => (None, p.cursors.map(|_| [None, None])),
                        (Some(h), None) => {
                            let value_at =
                                |t: f64| sample_at(h, t).map(|v| scaled(v, source.scaling));
                            (
                                stats(h, from, to, source.scaling),
                                p.cursors.map(|[a, b]| [value_at(a), value_at(b)]),
                            )
                        }
                        (Some(h), Some(n)) => {
                            let points = averaged(h, from, to, n, source.scaling);
                            let value_at = |t: f64| nearest(&points, t).map(|p| p[1]);
                            (
                                stats_of(points.iter().map(|p| p[1])),
                                p.cursors.map(|[a, b]| [value_at(a), value_at(b)]),
                            )
                        }
                    };
                    let mut colour = theme::trace(dark, source.colour).0;
                    if source.faint {
                        colour = colour.gamma_multiply(0.35);
                    }
                    StatRow {
                        name,
                        colour,
                        stats,
                        at,
                    }
                })
                .collect();
            if rows.is_empty() {
                ui.label(
                    RichText::new("Turn on Σ beside a trace to show its statistics.")
                        .color(theme::of(ui).text_weak),
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt((&p.id, "stats"))
                    .max_height(table)
                    .show(ui, |ui| {
                        stats_table(ui, &p.id, &rows, self.prefs.stats_decimals)
                    });
            }
        }
    }
    fn editor(&mut self, ui: &mut egui::Ui, p: &mut Pane) {
        if p.draft.as_ref().is_none_or(|d| d.id != self.profile.id) {
            p.draft = Some(self.profile.clone());
            p.map_rows.clear();
        }
        let draft = p.draft.as_mut().unwrap();
        let dirty = draft.maps_differ(self.profile);
        // The open tab lives in temporary memory; the Pane's saved fields
        // give the first tab after a restart.
        let tab_id = ui.scope_id().with((&p.id, "map-tab"));
        let mut tab = ui
            .data(|d| d.get_temp::<MapTab>(tab_id))
            .unwrap_or(if p.editing {
                MapTab::Commands
            } else {
                MapTab::Entries(p.map_space)
            });
        ui.horizontal(|ui| {
            let mut chosen = tab;
            controls::segmented(
                ui,
                &mut chosen,
                &[
                    (MapTab::Entries(Space::Register), "Registers"),
                    (MapTab::Entries(Space::Parameter), "Parameters"),
                    (MapTab::Entries(Space::SysRegister), "System Registers"),
                    (MapTab::Commands, "Commands"),
                    (MapTab::BoardTypes, "Board types"),
                ],
            );
            if chosen != tab {
                tab = chosen;
                ui.data_mut(|d| d.insert_temp(tab_id, tab));
                // The Pane keeps its existing fields: the space shown, and
                // whether a non-map tab is open.
                match tab {
                    MapTab::Entries(space) => {
                        p.map_space = space;
                        p.editing = false;
                    }
                    MapTab::Commands | MapTab::BoardTypes => p.editing = true,
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = if dirty {
                    ui.add(controls::primary(ui, "Save Profile"))
                } else {
                    ui.button("Save Profile")
                };
                if save.clicked() || (dirty && super::save_requested(ui.ctx())) {
                    let errors: Vec<_> = Space::ALL
                        .into_iter()
                        .flat_map(|s| parse_map(draft.map(s), s).err().unwrap_or_default())
                        .collect();
                    if errors.is_empty() {
                        self.profile.apply_map_draft(draft);
                        self.session.confirm = None;
                        self.session.readings.clear();
                        self.session.histories.clear();
                        self.session.toast(
                            Role::Info,
                            "Profile saved. Review affected bindings before using them.",
                        );
                    } else {
                        self.session.notice = errors.join(" · ");
                    }
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    *draft = self.profile.clone();
                    p.map_rows.clear();
                }
                if dirty {
                    ui.label(
                        RichText::new("● Unsaved changes")
                            .small()
                            .color(colors::role(ui, Role::Warn)),
                    );
                }
            });
        });
        ui.add_space(4.);
        if tab == MapTab::Entries(Space::SysRegister) {
            super::map_table::show_system(ui, self.profile);
            return;
        }
        // Fields that differ from the saved Profile are outlined until saved.
        let saved = &*self.profile;
        if tab == MapTab::BoardTypes {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.weak(
                    "One board type on each line: BOARD_TYPE_NAME = ID, \"Display name\". \
                     The display name is optional.",
                );
                let field = ui.add(
                    egui::TextEdit::multiline(&mut draft.board_types_map)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(16),
                );
                controls::mark_unsaved(ui, field, draft.board_types_map != saved.board_types_map);
            });
            return;
        }
        if tab == MapTab::Commands {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let target = ImportTarget::CommandMap { pane: p.id.clone() };
                if let Some(import) = self.session.take_import(&target) {
                    match import.and_then(|text| crate::map_files::parse_commands(&text)) {
                        Ok(mut commands) => {
                            commands.extend(
                                draft
                                    .sys_commands
                                    .iter()
                                    .filter(|c| (65000..=65002).contains(&c.code))
                                    .cloned(),
                            );
                            draft.sys_commands = commands;
                        }
                        Err(error) => self.session.notice = error,
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Import command map").clicked() {
                        self.session
                            .pick_file(target.clone(), "Command map", &["map", "txt"]);
                    }
                    if ui.button("Export command map").clicked() {
                        self.session.export(
                            crate::map_files::commands_map(&draft.sys_commands),
                            "commands.map",
                            "map",
                        );
                    }
                    if ui.button("Export command header").clicked() {
                        self.session.export(
                            crate::map_files::commands_header(&draft.sys_commands),
                            "ds_sys_commands.h",
                            "h",
                        );
                    }
                });
                let mut remove = None;
                for (i, c) in draft
                    .sys_commands
                    .iter_mut()
                    .enumerate()
                    .filter(|(_, c)| !(65000..=65002).contains(&c.code))
                {
                    let before = saved.sys_commands.iter().find(|s| s.code == c.code);
                    let differs = |f: &dyn Fn(&SysCommand) -> bool| before.is_none_or(f);
                    ui.horizontal(|ui| {
                        let code = ui.add(super::widgets::typed(egui::DragValue::new(&mut c.code)));
                        controls::mark_unsaved(ui, code, before.is_none());
                        let name = ui.text_edit_singleline(&mut c.name);
                        controls::mark_unsaved(ui, name, differs(&|s| s.name != c.name));
                        let description = ui.text_edit_singleline(&mut c.description);
                        controls::mark_unsaved(
                            ui,
                            description,
                            differs(&|s| s.description != c.description),
                        );
                        let critical = ui.checkbox(&mut c.critical, "Critical").on_hover_text(
                            "Always confirm, with a press-and-hold, wherever this command is sent",
                        );
                        controls::mark_unsaved(
                            ui,
                            critical,
                            differs(&|s| s.critical != c.critical),
                        );
                        if ui.small_button(super::icons::CLOSE).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    draft.sys_commands.remove(i);
                }
                if ui.button("Add command").clicked() {
                    draft.sys_commands.push(SysCommand {
                        code: 100,
                        name: "NEW_COMMAND".into(),
                        description: String::new(),
                        critical: false,
                    });
                }
            });
            return;
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = p.map_rows.entry(p.map_space) {
            match super::map_table::rows(draft.map(p.map_space), p.map_space) {
                Ok(rows) => {
                    entry.insert(rows);
                }
                Err(errors) => {
                    for error in errors {
                        ui.colored_label(colors::role(ui, Role::Error), error);
                    }
                    return;
                }
            }
        }
        super::map_table::show(
            ui,
            p.map_rows.get_mut(&p.map_space).unwrap(),
            draft,
            p.map_space,
            self.session,
            &p.id,
            self.profile,
        );
    }
}
/// A value in a key/value grid that fits the pane: text too long for the
/// width ends in "…" and shows in full on hover.
fn fit(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).truncate())
}

/// The width of the status icon slot after a table value.
const STATUS_SLOT: f32 = 18.;

/// The Map Editor's tabs.
#[derive(Debug, Clone, Copy, PartialEq)]
enum MapTab {
    Entries(Space),
    Commands,
    BoardTypes,
}

/// Case-insensitive substring test; `needle` must already be lowercase.
/// Avoids allocating a lowercase copy of every log line on every frame.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        true
    } else if needle.is_ascii() {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

/// Where plot images wait between their screenshot and being saved.
const PLOT_SHOTS: &str = "plot-shots";

/// A screenshot taken for Export PNG, and the plot's area in it.
#[derive(Clone)]
struct PlotShot {
    rect: egui::Rect,
    scale: f32,
    image: std::sync::Arc<egui::ColorImage>,
}

/// Saves the plot images requested with Export PNG once their screenshots
/// have arrived. Call once per frame in every viewport.
pub fn save_plot_shots(ctx: &egui::Context, session: &Session) {
    let shots = ctx
        .data_mut(|d| d.remove_temp::<Vec<PlotShot>>(egui::Id::unique(PLOT_SHOTS)))
        .unwrap_or_default();
    for PlotShot { rect, scale, image } in shots {
        let region = image.region(&rect, Some(scale));
        let bytes: Vec<u8> = region.pixels().iter().flat_map(|p| p.to_array()).collect();
        let mut png = vec![];
        let encoded = image::codecs::png::PngEncoder::new(&mut png);
        if image::ImageEncoder::write_image(
            encoded,
            &bytes,
            region.width() as u32,
            region.height() as u32,
            image::ExtendedColorType::Rgba8,
        )
        .is_ok()
        {
            session.export(png, "plot.png", "png");
        }
    }
}

/// The sample nearest `x` in a time-sorted trace.
fn nearest(points: &[[f64; 2]], x: f64) -> Option<[f64; 2]> {
    let i = points.partition_point(|p| p[0] < x);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|i| points.get(i).copied())
        .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()))
}

/// The samples of a time-sorted history within `from..=to`, and the sample
/// on each side of it, so that the line goes to the edges of the range.
pub(super) fn window(h: &VecDeque<[f64; 2]>, from: f64, to: f64) -> Vec<[f64; 2]> {
    let start = h.partition_point(|p| p[0] < from).saturating_sub(1);
    let end = (h.partition_point(|p| p[0] <= to) + 1)
        .min(h.len())
        .max(start);
    h.range(start..end).copied().collect()
}

/// The time width of a thinning column for `span` seconds on `pixels`
/// pixels: a power of two, not more than one pixel. The columns have fixed
/// positions in time (multiples of this width), so they do not move when
/// the view moves, and small changes of the span do not change them.
pub(super) fn column_width(span: f64, pixels: f32) -> f64 {
    let per_pixel = span / f64::from(pixels.max(1.));
    if per_pixel.is_finite() && per_pixel > 0. {
        per_pixel.log2().floor().exp2()
    } else {
        1.
    }
}

/// The longest time between two samples that the line joins: 5 times the
/// typical (median) time between the samples. A longer time is a gap, and
/// the line stops there.
pub(super) fn gap_limit(points: &[[f64; 2]]) -> f64 {
    let mut steps: Vec<f64> = points.windows(2).map(|p| p[1][0] - p[0][0]).collect();
    if steps.len() < 2 {
        return f64::INFINITY;
    }
    let middle = steps.len() / 2;
    let median = *steps.select_nth_unstable_by(middle, f64::total_cmp).1;
    if median > 0. {
        median * 5.
    } else {
        f64::INFINITY
    }
}

/// A trace ready to draw: its points, and the index of the first point of
/// each line after the first line.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Drawn {
    pub points: Vec<[f64; 2]>,
    pub breaks: Vec<usize>,
}
impl Drawn {
    /// The separate lines of the trace.
    pub fn lines(&self) -> impl Iterator<Item = &[[f64; 2]]> {
        let starts = std::iter::once(0).chain(self.breaks.iter().copied());
        let ends = self
            .breaks
            .iter()
            .copied()
            .chain(std::iter::once(self.points.len()));
        starts.zip(ends).map(|(a, b)| &self.points[a..b])
    }
}

/// Time-sorted samples, prepared to draw: the line stops at each gap longer
/// than `gap` seconds, and each column of `column` seconds keeps only its
/// first, lowest, highest and last sample. The drawn line then has the same
/// top and bottom in each column as a line through all the samples, and the
/// columns do not move with the view.
pub(super) fn thin(points: &[[f64; 2]], column: f64, gap: f64) -> Drawn {
    let mut out = Drawn {
        points: Vec::with_capacity(points.len().min(4096)),
        breaks: vec![],
    };
    let mut i = 0;
    while i < points.len() {
        // One column of one line.
        let cell = (points[i][0] / column).floor();
        let mut end = i + 1;
        while end < points.len()
            && points[end][0] - points[end - 1][0] <= gap
            && (points[end][0] / column).floor() == cell
        {
            end += 1;
        }
        let group = &points[i..end];
        if group.len() <= 4 {
            out.points.extend_from_slice(group);
        } else {
            let (mut lo, mut hi) = (0, 0);
            for (k, p) in group.iter().enumerate() {
                if p[1] < group[lo][1] {
                    lo = k;
                }
                if p[1] > group[hi][1] {
                    hi = k;
                }
            }
            let mut keep = [0, lo.min(hi), lo.max(hi), group.len() - 1];
            keep.sort_unstable();
            let mut last = None;
            for k in keep {
                if last != Some(k) {
                    out.points.push(group[k]);
                    last = Some(k);
                }
            }
        }
        if end < points.len() && points[end][0] - points[end - 1][0] > gap {
            out.breaks.push(out.points.len());
        }
        i = end;
    }
    out
}

/// A text cell for a CSV export: quoted, with embedded quotes doubled. Text
/// a spreadsheet would run as a formula is prefixed with an apostrophe;
/// plain numbers, including negative ones, are left alone.
pub(super) fn csv_cell(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@']) && text.parse::<f64>().is_err();
    format!(
        "\"{}{}\"",
        if formula { "'" } else { "" },
        text.replace('"', "\"\"")
    )
}

/// A time window as "30 s", "5 min" or "1 h".
/// The longest Plot window: seven days.
pub const MAX_SPAN: f64 = 7. * 24. * 3600.;
/// A window as text in hours, minutes and seconds: "1 h 30 min", "45 s".
fn span_label(seconds: f64) -> String {
    let total = seconds.round().max(1.) as u64;
    let parts: Vec<String> = [
        (total / 3600, "h"),
        (total % 3600 / 60, "min"),
        (total % 60, "s"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, unit)| format!("{n} {unit}"))
    .collect();
    parts.join(" ")
}
/// A typed window in seconds: numbers each followed by an optional unit
/// (h, min or m, s; a bare number is seconds), added up. None if the text
/// does not read as one, or lies outside 1 s to 7 days.
pub(super) fn parse_span(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    let mut total = 0.;
    let mut rest = text.as_str();
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let digits = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let number: f64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let unit = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let scale = match &rest[..unit] {
            "" | "s" | "sec" | "secs" | "second" | "seconds" => 1.,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.,
            "d" | "day" | "days" => 86400.,
            _ => return None,
        };
        total += number * scale;
        rest = &rest[unit..];
    }
    (1.0..=MAX_SPAN).contains(&total).then_some(total)
}

/// A key in a key/value grid.
fn key(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::of(ui).text_weak));
}

/// What a table row asked for this frame, applied after the table is drawn.
enum RowAction {
    Read(Entry),
    Plot(Entry),
}

/// Focuses `field` if `/` was pressed this frame and no other field took it.
fn take_search_focus(field: &egui::Response) {
    let key = egui::Id::unique(super::FOCUS_SEARCH);
    if field.ctx.data_mut(|d| d.remove_temp::<bool>(key)).is_some() {
        field.request_focus();
    }
}
/// Activity log sources, in filter order.
pub const LOG_SOURCES: [(LogCategory, &str); 6] = [
    (LogCategory::Connection, "Connection"),
    (LogCategory::Register, "Register"),
    (LogCategory::Parameter, "Parameter"),
    (LogCategory::AutoRefresh, "Polling"),
    (LogCategory::Plotting, "Plot"),
    (LogCategory::Packet, "Packet"),
];
fn source_index(category: &LogCategory) -> usize {
    LOG_SOURCES
        .iter()
        .position(|(c, _)| std::mem::discriminant(c) == std::mem::discriminant(category))
        .unwrap_or(0)
}
/// The fields of an 8-byte frame (PROTOCOL.md): requests carry type,
/// address and value; responses carry status, address and value.
pub fn packet_fields(bytes: &[u8], request: bool) -> Vec<(&'static str, String, String)> {
    if bytes.len() != 8 {
        return vec![];
    }
    let hex = |range: std::ops::Range<usize>| {
        bytes[range]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let value = i32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let first = if request {
        ("Type", hex(0..2), u16_at(0).to_string())
    } else {
        let status = u16_at(0) as i16;
        (
            "Status",
            hex(0..2),
            format!("{status} ({})", crate::communicator::status_name(status)),
        )
    };
    vec![
        first,
        ("Address", hex(2..4), u16_at(2).to_string()),
        (
            "Value",
            hex(4..8),
            format!(
                "{value} · 0x{:08X} · {}",
                value as u32,
                format_float(f32::from_bits(value as u32))
            ),
        ),
    ]
}
/// The packet inspector; returns true when closed.
fn packet_inspector(ui: &mut egui::Ui, packet: &crate::types::PacketInfo) -> bool {
    let palette = theme::of(ui);
    let bytes: Vec<u8> = packet
        .hex_data
        .split_whitespace()
        .filter_map(|b| u8::from_str_radix(b, 16).ok())
        .collect();
    let mut close = false;
    egui::Frame::new()
        .fill(palette.raised)
        .corner_radius(3)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::caption(ui, &format!("{} packet", packet.direction)));
                ui.label(
                    RichText::new(format!(
                        "{} → {}{}",
                        packet.interface,
                        packet.destination,
                        packet
                            .response_time
                            .map(|t| format!(" · {t} ms"))
                            .unwrap_or_default()
                    ))
                    .small()
                    .color(palette.text_weak),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui
                        .small_button(super::icons::CLOSE)
                        .on_hover_text("Close inspector")
                        .clicked();
                });
            });
            egui::Grid::new("packet-fields")
                .num_columns(3)
                .spacing([16., 4.])
                .show(ui, |ui| {
                    for (name, hex, decoded) in packet_fields(&bytes, packet.direction == "TX") {
                        key(ui, name);
                        ui.monospace(hex);
                        ui.add(
                            egui::Label::new(RichText::new(decoded).monospace()).selectable(true),
                        );
                        ui.end_row();
                    }
                });
            if !packet.analysis.is_empty() {
                ui.label(
                    RichText::new(&packet.analysis)
                        .small()
                        .color(palette.text_weak),
                );
            }
        });
    close
}
fn log_level_name(level: &LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "Error",
        LogLevel::Warning => "Warning",
        LogLevel::Success => "OK",
        LogLevel::Packet => "Packet",
        LogLevel::Info => "Info",
    }
}
fn log_category_name(category: &LogCategory) -> &'static str {
    match category {
        LogCategory::Connection => "Connection",
        LogCategory::Register => "Register",
        LogCategory::Parameter => "Parameter",
        LogCategory::Packet => "Packet",
        LogCategory::AutoRefresh => "Polling",
        LogCategory::Plotting => "Plot",
    }
}
pub fn log_color(dark: bool, l: &LogLevel) -> Color32 {
    colors::rgb(
        dark,
        match l {
            LogLevel::Error => Role::Error,
            LogLevel::Warning => Role::Warn,
            LogLevel::Success => Role::Ok,
            LogLevel::Packet => Role::Info,
            _ => Role::Idle,
        },
    )
}

#[cfg(test)]
mod crosshair_tests {
    use super::{csv_cell, nearest};

    #[test]
    fn csv_cells_are_quoted_and_never_formulas() {
        assert_eq!(csv_cell("SPEED"), "\"SPEED\"");
        assert_eq!(csv_cell("a \"b\""), "\"a \"\"b\"\"\"");
        assert_eq!(csv_cell("=SUM(A1)"), "\"'=SUM(A1)\"");
        assert_eq!(csv_cell("-12.5"), "\"-12.5\"", "a negative number is data");
    }

    #[test]
    fn crosshair_picks_the_sample_closest_in_time() {
        let points = [[1., 10.], [2., 20.], [4., 40.]];
        assert_eq!(nearest(&points, 2.9), Some([2., 20.]));
        assert_eq!(nearest(&points, 3.1), Some([4., 40.]));
        assert_eq!(nearest(&points, 0.), Some([1., 10.]));
        assert_eq!(nearest(&points, 9.), Some([4., 40.]));
        assert_eq!(nearest(&[], 1.), None);
    }
}

#[cfg(test)]
mod packet_tests {
    #[test]
    fn packet_fields_decode_requests_and_responses() {
        let request = [0x02, 0x00, 0x05, 0x00, 0x2A, 0x00, 0x00, 0x00];
        let fields = super::packet_fields(&request, true);
        assert_eq!(fields[0], ("Type", "02 00".into(), "2".into()));
        assert_eq!(fields[1].2, "5");
        assert!(fields[2].2.starts_with("42 · 0x0000002A"));
        let refused = [0xFE, 0xFF, 0x05, 0x00, 0, 0, 0, 0];
        assert!(super::packet_fields(&refused, false)[0]
            .2
            .starts_with("-2 ("));
        assert!(super::packet_fields(&request[..4], true).is_empty());
    }
}

/// Time settings every linked Plot shares, kept in egui memory for the
/// running session; each Plot also keeps its own copy in its layout.
#[derive(Clone)]
struct PlotLink {
    auto: bool,
    frozen: Option<f64>,
    span: f64,
    cursors: Option<[f64; 2]>,
    /// The common right-hand edge while following, taken once per pass.
    now: f64,
    now_pass: u64,
    /// The last pass a linked Plot was drawn in.
    pass: u64,
    /// The pointer's time in the hovered linked Plot, and which Plot that is.
    pointer: Option<f64>,
    pointer_owner: String,
}
impl PlotLink {
    const ID: &str = "linked-plot-time";
    /// The group's settings, unless no linked Plot was drawn lately.
    fn load(ctx: &egui::Context, pass: u64) -> Option<Self> {
        ctx.data(|d| d.get_temp::<Self>(egui::Id::unique(Self::ID)))
            .filter(|l| pass.saturating_sub(l.pass) <= 2)
    }
    fn store(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(Self::ID), self.clone()));
    }
    fn apply(&self, p: &mut Pane) {
        p.auto = self.auto;
        p.frozen = self.frozen;
        p.plot_span = self.span;
        p.cursors = self.cursors;
    }
}

/// Statistics of one trace over a span of time, in engineering units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stats {
    pub count: usize,
    /// The last sample in the span.
    pub last: f64,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    /// Population standard deviation.
    pub std_dev: f64,
}
/// `v` in engineering units.
fn scaled(v: f64, scaling: Option<(f64, f64)>) -> f64 {
    scaling.map_or(v, |(scale, offset)| v * scale + offset)
}
/// Statistics of the samples of a time-sorted history within `from..=to`.
/// Every recorded sample counts, not the thinned points a chart draws.
pub(super) fn stats(
    h: &VecDeque<[f64; 2]>,
    from: f64,
    to: f64,
    scaling: Option<(f64, f64)>,
) -> Option<Stats> {
    let start = h.partition_point(|p| p[0] < from);
    let end = h.partition_point(|p| p[0] <= to);
    stats_of(
        h.range(start..end.max(start))
            .map(|point| scaled(point[1], scaling)),
    )
}
/// Statistics of a sequence of values, in order.
pub(super) fn stats_of(values: impl Iterator<Item = f64>) -> Option<Stats> {
    let mut out: Option<Stats> = None;
    // Welford's running mean and variance stay exact for small spreads
    // around large values, where a sum of squares would cancel.
    let mut m2 = 0.;
    for v in values {
        let s = out.get_or_insert(Stats {
            count: 0,
            last: v,
            min: v,
            max: v,
            mean: 0.,
            std_dev: 0.,
        });
        s.count += 1;
        s.last = v;
        s.min = s.min.min(v);
        s.max = s.max.max(v);
        let delta = v - s.mean;
        s.mean += delta / s.count as f64;
        m2 += delta * (v - s.mean);
    }
    out.map(|mut s| {
        s.std_dev = (m2 / s.count as f64).sqrt();
        s
    })
}
/// The recorded value nearest time `t`.
fn sample_at(h: &VecDeque<[f64; 2]>, t: f64) -> Option<f64> {
    let i = h.partition_point(|p| p[0] < t);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|i| h.get(i))
        .min_by(|a, b| (a[0] - t).abs().total_cmp(&(b[0] - t).abs()))
        .map(|p| p[1])
}
/// A span of time as text, in seconds or minutes.
fn duration_label(seconds: f64) -> String {
    if seconds.abs() < 60. {
        format!("{seconds:.3} s")
    } else {
        format!("{:.0} min {:.3} s", (seconds / 60.).trunc(), seconds % 60.)
    }
}
/// A drawn line: its trace's id, history key and engineering scaling, its
/// moving-average window if averaged, its colour slot and whether it is the
/// faint raw line behind an average.
struct StatSource {
    id: String,
    key: (Space, u16),
    scaling: Option<(f64, f64)>,
    average: Option<usize>,
    colour: usize,
    faint: bool,
}
/// The moving average over `n` samples of a history within `from..=to`, in
/// engineering units, one point per recorded sample. Each point averages it
/// and the `n - 1` samples before it, which may lie before `from`. Samples
/// too early in the history to have a full window give no point, so the
/// line, and statistics taken from it, show only what the filter defines.
pub(super) fn averaged(
    h: &VecDeque<[f64; 2]>,
    from: f64,
    to: f64,
    n: usize,
    scaling: Option<(f64, f64)>,
) -> Vec<[f64; 2]> {
    let n = n.max(1);
    // The first sample with a full window behind it.
    let start = h.partition_point(|p| p[0] < from).max(n - 1);
    let end = h.partition_point(|p| p[0] <= to);
    if start >= end {
        return vec![];
    }
    let first = start + 1 - n;
    let mut sum: f64 = h.range(first..start).map(|p| p[1]).sum();
    let mut out = Vec::with_capacity(end - start);
    for i in start..end {
        sum += h[i][1];
        out.push([h[i][0], scaled(sum / n as f64, scaling)]);
        sum -= h[i + 1 - n][1];
    }
    out
}
/// The median time between a history's last samples, in seconds, while it
/// is still being added to (its newest sample under 3 s old at `now`); None
/// with too few samples to tell.
pub(super) fn recent_spacing(h: &VecDeque<[f64; 2]>, now: f64) -> Option<f64> {
    const SAMPLES: usize = 20;
    let newest = h.back()?[0];
    if h.len() < 6 || now - newest > 3. {
        return None;
    }
    let first = h.len().saturating_sub(SAMPLES);
    let mut gaps: Vec<f64> = h
        .range(first..)
        .zip(h.range(first + 1..))
        .map(|(a, b)| b[0] - a[0])
        .collect();
    gaps.sort_by(f64::total_cmp);
    Some(gaps[gaps.len() / 2])
}
/// The vertical range that shows the values of `traces` between the times
/// `from` and `to`, with a margin of 8 %. 0 to 1 when there is no value.
fn fit_range(traces: &[&[[f64; 2]]], from: f64, to: f64) -> [f64; 2] {
    let (low, high) = traces
        .iter()
        .flat_map(|points| points.iter())
        .filter(|p| (from..=to).contains(&p[0]))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p[1]), hi.max(p[1]))
        });
    if !low.is_finite() {
        return [0., 1.];
    }
    let pad = if high > low {
        (high - low) * 0.08
    } else if high != 0. {
        high.abs() * 0.1
    } else {
        1.
    };
    [low - pad, high + pad]
}
/// The longest dashed line, in screen pixels: about 2000 dashes.
const MAX_DASHED_LENGTH: f32 = 20_000.;
/// The length of a line through `points` on the screen, in pixels. It stops
/// counting past [`MAX_DASHED_LENGTH`].
fn screen_length(plot_ui: &egui_plot::PlotUi, points: &[[f64; 2]]) -> f32 {
    let mut length = 0.;
    let mut last: Option<egui::Pos2> = None;
    for p in points {
        let here = plot_ui.screen_from_plot(egui_plot::PlotPoint::new(p[0], p[1]));
        if let Some(last) = last {
            length += last.distance(here);
            if length > MAX_DASHED_LENGTH {
                break;
            }
        }
        last = Some(here);
    }
    length
}
/// The typical time between samples of a history, in seconds.
fn sample_spacing(h: &VecDeque<[f64; 2]>) -> Option<f64> {
    let (first, last) = (h.front()?, h.back()?);
    (h.len() > 1).then(|| (last[0] - first[0]) / (h.len() - 1) as f64)
}
/// A fixed-width table cell with `text` right-aligned, whatever its length.
fn cell(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    text: &str,
    style: egui::TextStyle,
    colour: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter_at(rect).text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        text,
        style.resolve(ui.style()),
        colour,
    );
}
/// Each row's values as text, with `decimals` places.
fn stats_cells(rows: &[StatRow], decimals: usize) -> Vec<Vec<String>> {
    let number = |v: Option<f64>| v.map_or("—".into(), |v| format!("{v:.decimals$}"));
    rows.iter()
        .map(|r| {
            let s = r.stats;
            let mut c = match r.at {
                Some([a, b]) => vec![number(a), number(b), number(a.zip(b).map(|(a, b)| b - a))],
                None => vec![number(s.map(|s| s.last))],
            };
            c.extend([
                number(s.map(|s| s.min)),
                number(s.map(|s| s.max)),
                number(s.map(|s| s.mean)),
                number(s.map(|s| s.max - s.min)),
                number(s.map(|s| s.std_dev)),
                s.map_or("0".into(), |s| s.count.to_string()),
            ]);
            c
        })
        .collect()
}
struct StatRow {
    name: String,
    colour: Color32,
    stats: Option<Stats>,
    /// The values at cursors A and B, when cursors are shown.
    at: Option<[Option<f64>; 2]>,
}
/// The statistics table: a row for each trace whose Σ is on. It fills the
/// visible width with value columns of equal width, which change only with
/// the pane; values show up to `decimals` places, fewer (down to 2) when they
/// would not fit those columns.
fn stats_table(ui: &mut egui::Ui, id: &str, rows: &[StatRow], decimals: usize) {
    let cursors = rows.iter().any(|r| r.at.is_some());
    let mut headers = vec!["Trace"];
    headers.extend(if cursors {
        ["At A", "At B", "B − A"].as_slice()
    } else {
        ["Current"].as_slice()
    });
    headers.extend(["Min", "Max", "Mean", "Peak-to-peak", "Std dev", "Samples"]);
    let spacing = 18.;
    let columns = headers.len() - 1;
    let name_width = (14.
        + table_fit::widest(
            ui,
            egui::TextStyle::Monospace,
            rows.iter().map(|r| r.name.clone()),
        ))
    .max(table_fit::widest(ui, egui::TextStyle::Small, [headers[0]]));
    // What is visible: a wide toolbar can stretch the layout past the pane.
    let room = ui
        .available_width()
        .min(ui.clip_rect().right() - ui.cursor().left());
    let narrowest = table_fit::widest(ui, egui::TextStyle::Small, headers[1..].to_vec());
    let width = ((room - name_width - spacing * columns as f32) / columns as f32).max(narrowest);
    let fits = |cells: &[Vec<String>], margin: f32| {
        cells.iter().flatten().all(|text| {
            table_fit::widest(ui, egui::TextStyle::Monospace, [text.as_str()]) + margin <= width
        })
    };
    let decimals = decimals.max(2);
    let mut shown = (2..=decimals)
        .rev()
        .find(|&d| fits(&stats_cells(rows, d), 0.))
        .unwrap_or(2);
    // Add a decimal back only with a digit to spare, so a value hovering at
    // a column's edge does not make the decimals flicker.
    let memory = egui::Id::unique((id, "stats-decimals"));
    if let Some(last) = ui.ctx().data(|d| d.get_temp::<usize>(memory)) {
        let digit = table_fit::widest(ui, egui::TextStyle::Monospace, ["0"]);
        if (2..shown).contains(&last) && !fits(&stats_cells(rows, shown), digit) {
            shown = last;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(memory, shown));
    let cells = stats_cells(rows, shown);
    let widths = vec![width; columns];
    let height = ui.spacing().interact_size.y;
    let weak = theme::of(ui).text_weak;
    egui::Grid::new((id, "stats-table"))
        .num_columns(headers.len())
        .spacing([spacing, ui.spacing().item_spacing.y])
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(name_width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(name_width);
                    ui.label(RichText::new(headers[0]).small().color(weak))
                },
            );
            for (header, width) in headers[1..].iter().zip(&widths) {
                cell(ui, *width, height, header, egui::TextStyle::Small, weak);
            }
            ui.end_row();
            for (r, values) in rows.iter().zip(cells) {
                ui.allocate_ui_with_layout(
                    egui::vec2(name_width, height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(name_width);
                        let (swatch, _) =
                            ui.allocate_exact_size(egui::vec2(10., 10.), egui::Sense::hover());
                        ui.painter().rect_filled(swatch, 2., r.colour);
                        ui.label(RichText::new(&r.name).monospace());
                    },
                );
                let text = ui.visuals().text_color();
                for (value, width) in values.iter().zip(&widths) {
                    cell(ui, *width, height, value, egui::TextStyle::Monospace, text);
                }
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod span_tests {
    #[test]
    fn windows_are_labelled_in_hours_minutes_and_seconds() {
        assert_eq!(super::span_label(10.), "10 s");
        assert_eq!(super::span_label(3600.), "1 h");
        assert_eq!(super::span_label(5400.), "1 h 30 min");
        assert_eq!(super::span_label(2700.), "45 min");
        assert_eq!(super::span_label(90.), "1 min 30 s");
    }
}
