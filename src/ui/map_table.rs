use super::{
    colors,
    controls::{self, mark_unsaved},
    session::{ImportTarget, Session},
};
use crate::model::*;
use eframe::egui;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    name: String,
    data_type: DataType,
    array: bool,
    count: usize,
    writable: bool,
}
pub fn rows(text: &str, space: Space) -> Result<Vec<Row>, Vec<String>> {
    Ok(parse_map(text, space)?
        .into_iter()
        .filter(|e| e.array_size.is_none() || e.name.ends_with("[0]"))
        .map(|e| Row {
            name: e.name.split('[').next().unwrap().into(),
            data_type: e.data_type,
            array: e.array_size.is_some(),
            count: e.array_size.unwrap_or(1),
            writable: e.writable,
        })
        .collect())
}
pub fn generate(rows: &[Row], space: Space) -> String {
    let mut text = String::new();
    let mut boundary = false;
    for row in rows {
        if space == Space::Register && row.writable && !boundary {
            text.push_str("// Read/Write\n");
            boundary = true;
        }
        text.push_str(&format!(
            "{} {}{};\n",
            row.data_type,
            row.name,
            if row.array {
                format!("[{}]", row.count)
            } else {
                String::new()
            }
        ));
    }
    text
}
pub fn show(
    ui: &mut egui::Ui,
    rows: &mut Vec<Row>,
    draft: &mut Profile,
    space: Space,
    session: &mut Session,
    pane: &str,
    saved: &Profile,
) {
    // The saved rows, by name, with their addresses: fields that differ from
    // them are outlined until the Profile is saved.
    let mut saved_rows = std::collections::HashMap::new();
    let mut saved_address = 0usize;
    for row in self::rows(saved.map(space), space).unwrap_or_default() {
        let size = if row.array { row.count } else { 1 };
        saved_rows.insert(row.name.clone(), (saved_address, row));
        saved_address += size;
    }
    let saved_meta = match space {
        Space::Register => Some(&saved.registers_metadata),
        Space::Parameter => Some(&saved.parameters_metadata),
        Space::SysRegister => None,
    };
    let target = ImportTarget::Map {
        pane: pane.to_string(),
        space,
    };
    // Compared at the end: the draft's map text is regenerated only when the
    // rows change, so it always describes the rows shown.
    let original = rows.clone();
    if let Some(import) = session.take_import(&target) {
        match import
            .map_err(|e| vec![e])
            .and_then(|text| self::rows(&text, space))
        {
            Ok(imported) => *rows = imported,
            Err(errors) => session.notice = errors.join(" · "),
        }
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add entry").clicked() {
            let mut n = 1;
            while rows.iter().any(|r| r.name == format!("NEW_ENTRY_{n}")) {
                n += 1;
            }
            rows.push(Row {
                name: format!("NEW_ENTRY_{n}"),
                data_type: DataType::Uint32,
                array: false,
                count: 1,
                writable: space == Space::Parameter
                    || (space == Space::Register && rows.last().is_some_and(|r| r.writable)),
            });
        }
        if ui.button("Import map / header").clicked() {
            session.pick_file(target.clone(), "Map or header", &["map", "h", "txt"]);
        }
        let parsed = draft.parsed(space);
        let valid = parsed.errors.is_empty();
        if ui
            .add_enabled(valid, egui::Button::new("Export map"))
            .clicked()
        {
            session.export(draft.map(space).to_string(), "entries.map", "map");
        }
        if ui
            .add_enabled(valid, egui::Button::new("Export C header"))
            .clicked()
        {
            session.export(
                crate::map_files::header(&parsed.entries, space),
                "dshub_map.h",
                "h",
            );
        }
    });
    let expanded_id = egui::Id::unique(("map-expanded", pane, space));
    let mut expanded: std::collections::HashSet<String> =
        ui.data(|d| d.get_temp(expanded_id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.weak(
            "Addresses follow row order and array length. \
             Read-only registers precede writable registers.",
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Collapse all").clicked() {
                expanded.clear();
            }
            if ui.button("Expand all").clicked() {
                expanded = rows.iter().map(|r| r.name.clone()).collect();
            }
        });
    });
    let mut remove = None;
    let mut movement = None;
    // The name field to focus after a keyboard move, so the moved row keeps it.
    let mut focus_after_move = None;
    let mut address = 0usize;
    let len = rows.len();
    let palette = super::theme::of(ui);
    egui::ScrollArea::both()
        .id_salt("map-table")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.horizontal(|ui| {
                for (label, width) in COLUMNS {
                    cell(ui, width, |ui| {
                        ui.label(super::theme::caption(ui, label));
                    });
                }
            });
            let mut previous_writable = None;
            let list_id = ui.scope_id();
            for (index, row) in rows.iter_mut().enumerate() {
                let before = saved_rows.get(&row.name);
                let differs = |f: &dyn Fn(&Row) -> bool| before.is_none_or(|(_, r)| f(r));
                let moved = before.is_none_or(|(a, _)| *a != address);
                let row_address = address;
                address += if row.array { row.count } else { 1 };
                let old_name = row.name.clone();
                let open = expanded.contains(&row.name);
                let metadata = match space {
                    Space::Register => Some(&mut draft.registers_metadata),
                    Space::Parameter => Some(&mut draft.parameters_metadata),
                    Space::SysRegister => None,
                };
                let has_details = metadata
                    .as_ref()
                    .is_some_and(|m| m.get(&row.name).is_some_and(|m| *m != Metadata::default()));
                let details_changed = match (&metadata, saved_meta) {
                    (Some(m), Some(saved)) => {
                        let set = |m: &std::collections::BTreeMap<String, Metadata>| {
                            m.get(&row.name)
                                .filter(|m| **m != Metadata::default())
                                .cloned()
                        };
                        set(m) != set(saved)
                    }
                    _ => false,
                };
                let line = ui.horizontal(|ui| {
                    cell(ui, COLUMNS[0].1, |ui| {
                        let icon = if open {
                            super::icons::COLLAPSE
                        } else {
                            super::icons::EXPAND
                        };
                        let text = if has_details {
                            egui::RichText::new(format!("{icon}•")).color(palette.accent)
                        } else {
                            egui::RichText::new(icon).color(palette.text_weak)
                        };
                        let toggle =
                            ui.add(egui::Button::new(text).frame(false))
                                .on_hover_text(if open {
                                    "Hide the details"
                                } else if has_details {
                                    "Show the details (unit, description, scaling, labels)"
                                } else {
                                    "Add details (unit, description, scaling, labels)"
                                });
                        if toggle.clicked() {
                            if open {
                                expanded.remove(&row.name);
                            } else {
                                expanded.insert(row.name.clone());
                            }
                        }
                        mark_unsaved(ui, toggle, details_changed);
                    });
                    cell(ui, COLUMNS[1].1, |ui| {
                        let handle = ui
                            .dnd_drag_source(list_id.with(("map-row", index)), index, |ui| {
                                ui.monospace(format!("{} {row_address}", super::icons::DRAG));
                            })
                            .response
                            .on_hover_text("Drag to move this row");
                        mark_unsaved(ui, handle, moved);
                    });
                    cell(ui, COLUMNS[2].1, |ui| {
                        let name_id = |i: usize| list_id.with(("map-name", i));
                        let name = ui.add(
                            egui::TextEdit::singleline(&mut row.name)
                                .id(name_id(index))
                                .desired_width(COLUMNS[2].1 - 4.),
                        );
                        // Alt+Up and Alt+Down move the row whose name has focus.
                        if name.has_focus() {
                            let (up, down) = ui.input_mut(|i| {
                                (
                                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp),
                                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown),
                                )
                            });
                            let to = if up && index > 0 {
                                Some(index - 1)
                            } else if down && index + 1 < len {
                                Some(index + 1)
                            } else {
                                None
                            };
                            if let Some(to) = to {
                                movement = Some((index, to));
                                focus_after_move = Some(name_id(to));
                            }
                        }
                        let name = name.on_hover_text("Alt+Up and Alt+Down move this row");
                        mark_unsaved(ui, name, before.is_none());
                    });
                    cell(ui, COLUMNS[3].1, |ui| {
                        let ty = egui::ComboBox::from_id_salt(("type", index))
                            .width(COLUMNS[3].1 - 8.)
                            .selected_text(row.data_type.as_str())
                            .show_ui(ui, |ui| {
                                for ty in DataType::DECLARABLE {
                                    ui.selectable_value(&mut row.data_type, ty, ty.as_str());
                                }
                            })
                            .response;
                        mark_unsaved(ui, ty, differs(&|r| r.data_type != row.data_type));
                    });
                    cell(ui, COLUMNS[4].1, |ui| {
                        let array = ui.checkbox(&mut row.array, "");
                        mark_unsaved(ui, array, differs(&|r| r.array != row.array));
                    });
                    cell(ui, COLUMNS[5].1, |ui| {
                        let count = ui.add_enabled(
                            row.array,
                            super::widgets::typed(egui::DragValue::new(&mut row.count))
                                .range(1..=65536),
                        );
                        mark_unsaved(ui, count, row.array && differs(&|r| r.count != row.count));
                    });
                    cell(ui, COLUMNS[6].1, |ui| {
                        if space == Space::Register {
                            let writable = row.writable;
                            let access = egui::ComboBox::from_id_salt(("access", index))
                                .width(COLUMNS[6].1 - 8.)
                                .selected_text(if row.writable {
                                    "Read/write"
                                } else {
                                    "Read-only"
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut row.writable, false, "Read-only");
                                    ui.selectable_value(&mut row.writable, true, "Read/write");
                                })
                                .response;
                            mark_unsaved(ui, access, differs(&|r| r.writable != writable));
                        } else {
                            ui.label("Read/write");
                        }
                    });
                    cell(ui, COLUMNS[7].1, |ui| {
                        // Moves stay inside the row's access group.
                        let up = index > 0
                            && original
                                .get(index - 1)
                                .is_some_and(|r| r.writable == row.writable);
                        let down = original
                            .get(index + 1)
                            .is_some_and(|r| r.writable == row.writable);
                        if ui
                            .add_enabled(up, egui::Button::new(super::icons::MOVE_UP))
                            .on_hover_text("Move up (Alt+Up)")
                            .clicked()
                        {
                            movement = Some((index, index - 1));
                        }
                        if ui
                            .add_enabled(down, egui::Button::new(super::icons::MOVE_DOWN))
                            .on_hover_text("Move down (Alt+Down)")
                            .clicked()
                        {
                            movement = Some((index, index + 1));
                        }
                        let trash = egui::RichText::new(super::icons::REMOVE)
                            .color(colors::role(ui, Role::Error));
                        if ui
                            .button(trash)
                            .on_hover_text("Remove this row. Revert undoes it until you save.")
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                });
                let row_rect = line.response.rect;
                if space == Space::Register && previous_writable == Some(false) && row.writable {
                    controls::access_boundary(
                        ui.painter(),
                        &palette,
                        row_rect.x_range(),
                        row_rect.top() - ui.spacing().item_spacing.y / 2.,
                    );
                }
                previous_writable = Some(row.writable);
                // A renamed row keeps its details and its open state.
                if old_name != row.name {
                    if let Some(metadata) = metadata {
                        if !metadata.contains_key(&row.name) {
                            if let Some(value) = metadata.remove(&old_name) {
                                metadata.insert(row.name.clone(), value);
                            }
                        }
                    }
                    if expanded.remove(&old_name) {
                        expanded.insert(row.name.clone());
                    }
                }
                let response = ui.interact(
                    row_rect,
                    list_id.with(("row-drop", index)),
                    egui::Sense::hover(),
                );
                if let Some(source) = response.dnd_hover_payload::<usize>() {
                    if *source < original.len()
                        && original[*source].writable == row.writable
                        && *source != index
                    {
                        let y = if *source < index {
                            row_rect.bottom()
                        } else {
                            row_rect.top()
                        };
                        ui.painter().hline(
                            row_rect.x_range(),
                            y,
                            egui::Stroke::new(2_f32, colors::role(ui, Role::Accent)),
                        );
                        if response.dnd_release_payload::<usize>().is_some() {
                            movement = Some((*source, index));
                        }
                    }
                }
                if expanded.contains(&row.name) {
                    let metadata = match space {
                        Space::Register => Some(&mut draft.registers_metadata),
                        Space::Parameter => Some(&mut draft.parameters_metadata),
                        Space::SysRegister => None,
                    };
                    if let (Some(metadata), Some(saved)) = (metadata, saved_meta) {
                        ui.push_id(("details", index), |ui| {
                            details_panel(ui, metadata, saved, &row.name);
                        });
                    }
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(expanded_id, expanded));
    if let Some(i) = remove {
        rows.remove(i);
    }
    if let Some((a, b)) = movement {
        move_row(rows, a, b);
    }
    if let Some(id) = focus_after_move {
        ui.memory_mut(|m| m.request_focus(id));
    }
    if space == Space::Register {
        rows.sort_by_key(|r| r.writable);
    }
    if *rows != original {
        *draft.map_mut(space) = generate(rows, space);
    }
    let parsed = draft.parsed(space);
    if parsed.errors.is_empty() {
        ui.weak(format!(
            "{} rows · {} addresses",
            rows.len(),
            parsed.entries.len()
        ));
    }
    for error in &parsed.errors {
        ui.colored_label(colors::role(ui, Role::Error), error);
    }
}

/// The Map Editor's columns: caption and width. Rows and the header share
/// them, so every field lines up.
const COLUMNS: [(&str, f32); 8] = [
    ("", 26.),
    ("Address", 64.),
    ("Name", 230.),
    ("Type", 108.),
    ("Array", 44.),
    ("Length", 72.),
    ("Access", 116.),
    ("Row", 118.),
];
const ROW_HEIGHT: f32 = 26.;

/// One fixed-width cell of a row, so columns line up whatever they hold.
fn cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            ui.set_min_height(ROW_HEIGHT);
            add(ui)
        },
    )
    .inner
}

/// The details of one entry, below its row: unit, description, scaling,
/// write limits, value labels and bit names. A copy is edited, so opening
/// the panel never adds an empty entry that would mark the draft changed.
fn details_panel(
    ui: &mut egui::Ui,
    metadata: &mut std::collections::BTreeMap<String, Metadata>,
    saved: &std::collections::BTreeMap<String, Metadata>,
    name: &str,
) {
    let palette = super::theme::of(ui);
    let before = saved.get(name).cloned().unwrap_or_default();
    let mut edited = metadata.get(name).cloned().unwrap_or_default();
    let m = &mut edited;
    egui::Frame::new()
        .fill(palette.raised)
        .stroke(egui::Stroke::new(1_f32, palette.ghost_strong))
        .corner_radius(super::theme::RADIUS_CARD)
        .inner_margin(egui::Margin::same(10))
        .outer_margin(egui::Margin {
            left: COLUMNS[0].1 as i8,
            right: 0,
            top: 2,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                group(ui, "General", 260., |ui| {
                    ui.label("Unit");
                    let unit = ui.add(egui::TextEdit::singleline(&mut m.unit).desired_width(240.));
                    mark_unsaved(ui, unit, m.unit != before.unit);
                    ui.label("Description");
                    let description = ui.add(
                        egui::TextEdit::multiline(&mut m.description)
                            .desired_rows(3)
                            .desired_width(240.),
                    );
                    mark_unsaved(ui, description, m.description != before.description);
                });
                group(ui, "Engineering", 220., |ui| {
                    egui::Grid::new("engineering")
                        .num_columns(2)
                        .spacing(egui::vec2(8., 6.))
                        .show(ui, |ui| {
                            for (label, hint, field, was) in [
                                (
                                    "Scale",
                                    "Engineering value = value × scale + offset",
                                    &mut m.scale,
                                    before.scale,
                                ),
                                (
                                    "Offset",
                                    "Added after scaling",
                                    &mut m.offset,
                                    before.offset,
                                ),
                                (
                                    "Minimum",
                                    "Writes below this engineering value are refused",
                                    &mut m.min,
                                    before.min,
                                ),
                                (
                                    "Maximum",
                                    "Writes above this engineering value are refused",
                                    &mut m.max,
                                    before.max,
                                ),
                            ] {
                                ui.label(label).on_hover_text(hint);
                                let response = optional_number(ui, label, field);
                                mark_unsaved(ui, response, *field != was);
                                ui.end_row();
                            }
                        });
                    ui.weak("value × scale + offset");
                });
                group(ui, "Value labels", 250., |ui| {
                    let mut remove = None;
                    for (i, v) in m.value_list.iter_mut().enumerate() {
                        let was = before.value_list.get(i);
                        ui.horizontal(|ui| {
                            let value = ui.add(
                                egui::TextEdit::singleline(&mut v.value)
                                    .desired_width(60.)
                                    .hint_text("Value"),
                            );
                            mark_unsaved(ui, value, was.is_none_or(|w| w.value != v.value));
                            let label = ui.add(
                                egui::TextEdit::singleline(&mut v.label)
                                    .desired_width(130.)
                                    .hint_text("Label"),
                            );
                            mark_unsaved(ui, label, was.is_none_or(|w| w.label != v.label));
                            if ui
                                .small_button(super::icons::CLOSE)
                                .on_hover_text("Remove this label")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        m.value_list.remove(i);
                    }
                    if ui.button("Add value label").clicked() {
                        m.value_list.push(ValueLabel {
                            value: "0".into(),
                            label: "State".into(),
                        });
                    }
                });
                // Bit names label Status Matrix cells.
                group(ui, "Bit names", BIT_GROUP_WIDTH, |ui| {
                    bit_names(ui, m, &before)
                });
            });
        });
    if edited == Metadata::default() {
        metadata.remove(name);
    } else if metadata.get(name) != Some(&edited) {
        metadata.insert(name.to_string(), edited);
    }
}

const BIT_GROUP_WIDTH: f32 = 290.;
const BIT_FIELD_WIDTH: f32 = 44.;

/// The rows of the bit names table in bit order; equal bits keep their
/// stored order.
fn bit_order(bits: &[BitLabel]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..bits.len()).collect();
    order.sort_by_key(|&i| bits[i].bit);
    order
}

/// Whether more than one name is given to `bit`.
fn named_twice(bits: &[BitLabel], bit: u8) -> bool {
    bits.iter().filter(|b| b.bit == bit).count() > 1
}

/// The bit names table: Bit | Name | remove, in fixed columns and in bit
/// order. The order is kept while a field is in use, so a row never moves
/// under the pointer or the caret.
fn bit_names(ui: &mut egui::Ui, m: &mut Metadata, before: &Metadata) {
    let order_id = ui.scope_id().with("bit-order");
    let busy = ui.ctx().dragged_id().is_some() || ui.memory(|mem| mem.focused().is_some());
    let order = ui
        .data(|d| d.get_temp::<Vec<usize>>(order_id))
        .filter(|kept| busy && kept.len() == m.bits.len())
        .unwrap_or_else(|| bit_order(&m.bits));
    ui.data_mut(|d| d.insert_temp(order_id, order.clone()));
    let spacing = ui.spacing().item_spacing.x;
    let close_width = ui.spacing().interact_size.y;
    let name_width = BIT_GROUP_WIDTH - BIT_FIELD_WIDTH - close_width - 2. * spacing - 22.;
    if !m.bits.is_empty() {
        ui.horizontal(|ui| {
            let weak = super::theme::of(ui).text_weak;
            ui.allocate_ui_with_layout(
                egui::vec2(BIT_FIELD_WIDTH, 14.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_width(BIT_FIELD_WIDTH);
                    ui.label(egui::RichText::new("Bit").small().color(weak));
                },
            );
            ui.label(egui::RichText::new("Name").small().color(weak));
        });
    }
    let mut remove = None;
    for i in order {
        let was = before.bits.get(i);
        let twice = named_twice(&m.bits, m.bits[i].bit);
        let b = &mut m.bits[i];
        ui.push_id(("bit-name", i), |ui| {
            ui.horizontal(|ui| {
                let bit = ui.add_sized(
                    [BIT_FIELD_WIDTH, ui.spacing().interact_size.y],
                    egui::DragValue::new(&mut b.bit).range(0..=31),
                );
                mark_unsaved(ui, bit, was.is_none_or(|w| w.bit != b.bit));
                let label =
                    ui.add(egui::TextEdit::singleline(&mut b.label).desired_width(name_width));
                mark_unsaved(ui, label, was.is_none_or(|w| w.label != b.label));
                if ui
                    .small_button(super::icons::CLOSE)
                    .on_hover_text("Remove this bit name")
                    .clicked()
                {
                    remove = Some(i);
                }
                if twice {
                    ui.label(
                        egui::RichText::new(super::icons::WARNING)
                            .color(colors::role(ui, Role::Warn)),
                    )
                    .on_hover_text(format!("Bit {} has more than one name", b.bit));
                }
            });
        });
    }
    if let Some(i) = remove {
        m.bits.remove(i);
    }
    if ui.button("Add bit name").clicked() {
        let bit = (0..32)
            .find(|n| !m.bits.iter().any(|b| b.bit == *n))
            .unwrap_or(0);
        m.bits.push(BitLabel {
            bit,
            label: format!("BIT_{bit}"),
        });
    }
}

/// A titled column of the details panel.
fn group(ui: &mut egui::Ui, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.label(super::theme::caption(ui, title));
        add(ui);
    });
}

/// An optional number field: empty means none. The typed text is kept while
/// the field has focus, so a half-typed number is not reformatted.
pub(super) fn optional_number(
    ui: &mut egui::Ui,
    salt: &str,
    value: &mut Option<f64>,
) -> egui::Response {
    let id = ui.scope_id().with(salt);
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.map(format_number).unwrap_or_default());
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .hint_text("none")
            .desired_width(120.),
    );
    if response.changed() {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            *value = None;
        } else if let Ok(v) = trimmed.parse::<f64>() {
            *value = v.is_finite().then_some(v);
        }
    }
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove_temp::<String>(id));
    }
    response
}

/// What each protocol-defined system register holds (PROTOCOL.md).
fn system_purpose(name: &str) -> &'static str {
    match name {
        "DS_PACKET_COUNT" => "Data frames received with a valid CRC.",
        "DS_ERROR_COUNT" => "Responses with a negative status.",
        "CONTROL_INTERFACE" => "The transport that holds Control.",
        "COUNTER_1HZ" => "A 1 Hz counter. The firmware must advance it; the library does not.",
        _ => "Defined by the datastream library.",
    }
}

/// The System Registers tab: the protocol's registers, read-only. Each row
/// expands to show what the register holds.
pub fn show_system(ui: &mut egui::Ui, profile: &Profile) {
    ui.weak("System registers are preset by the datastream library and cannot be edited.");
    let expanded_id = egui::Id::unique("map-system-expanded");
    let mut expanded: std::collections::HashSet<String> =
        ui.data(|d| d.get_temp(expanded_id)).unwrap_or_default();
    let palette = super::theme::of(ui);
    egui::ScrollArea::both()
        .id_salt("system-map-reference")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            let columns = [
                ("", COLUMNS[0].1),
                ("Address", COLUMNS[1].1),
                ("Name", COLUMNS[2].1),
                ("Type", COLUMNS[3].1),
                ("Access", COLUMNS[6].1),
            ];
            ui.horizontal(|ui| {
                for (label, width) in columns {
                    cell(ui, width, |ui| {
                        ui.label(super::theme::caption(ui, label));
                    });
                }
            });
            for entry in profile.entries(Space::SysRegister) {
                let open = expanded.contains(&entry.name);
                ui.horizontal(|ui| {
                    cell(ui, columns[0].1, |ui| {
                        let icon = if open {
                            super::icons::COLLAPSE
                        } else {
                            super::icons::EXPAND
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(icon).color(palette.text_weak),
                                )
                                .frame(false),
                            )
                            .on_hover_text(if open {
                                "Hide the details"
                            } else {
                                "Show the details"
                            })
                            .clicked()
                        {
                            if open {
                                expanded.remove(&entry.name);
                            } else {
                                expanded.insert(entry.name.clone());
                            }
                        }
                    });
                    cell(ui, columns[1].1, |ui| {
                        ui.monospace(entry.address.to_string());
                    });
                    cell(ui, columns[2].1, |ui| {
                        ui.label(&entry.name);
                    });
                    cell(ui, columns[3].1, |ui| {
                        ui.monospace(entry.data_type.as_str());
                    });
                    cell(ui, columns[4].1, |ui| {
                        ui.weak("Read-only");
                    });
                });
                if open {
                    egui::Frame::new()
                        .fill(palette.raised)
                        .stroke(egui::Stroke::new(1_f32, palette.ghost_strong))
                        .corner_radius(super::theme::RADIUS_CARD)
                        .inner_margin(egui::Margin::same(10))
                        .outer_margin(egui::Margin {
                            left: COLUMNS[0].1 as i8,
                            right: 0,
                            top: 2,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.label(system_purpose(&entry.name));
                            ui.weak(format!(
                                "Address {} · {} · read-only · defined by the protocol",
                                entry.address,
                                entry.data_type.as_str()
                            ));
                        });
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(expanded_id, expanded));
}

fn move_row(rows: &mut Vec<Row>, from: usize, to: usize) {
    if from < rows.len() && to < rows.len() && rows[from].writable == rows[to].writable {
        let row = rows.remove(from);
        rows.insert(to, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_edits_generate_maps_and_headers_with_arrays_and_access() {
        let mut table = rows(
            "uint32_t FLAGS;\n// Read/Write\nfloat AXIS[3];",
            Space::Register,
        )
        .unwrap();
        assert_eq!(table.len(), 2);
        table[1].name = "POSITION".into();
        table[1].count = 4;
        table[0].data_type = DataType::Int32;
        let map = generate(&table, Space::Register);
        let entries = parse_map(&map, Space::Register).unwrap();
        assert_eq!(entries.len(), 5);
        assert!(!entries[0].writable);
        assert!(entries[1].writable);
        assert_eq!(entries[4].name, "POSITION[3]");
        assert_eq!(entries[4].address, 4);
        let header = crate::map_files::header(&entries, Space::Register);
        assert!(header.contains("float POSITION[4];"));
        assert_eq!(parse_map(&header, Space::Register).unwrap().len(), 5);
        table[1].name = "FLAGS".into();
        assert!(parse_map(&generate(&table, Space::Register), Space::Register).is_err());
    }
}

#[cfg(test)]
mod reorder_tests {
    use super::*;
    #[test]
    fn refinement_map_reordering_cannot_cross_access_boundary() {
        let mut table = rows(
            "uint32_t INPUT;\n// Read/Write\nuint32_t OUTPUT;",
            Space::Register,
        )
        .unwrap();
        let before = generate(&table, Space::Register);
        move_row(&mut table, 0, 1);
        assert_eq!(generate(&table, Space::Register), before);
    }
}

#[cfg(test)]
mod bit_name_tests {
    use super::*;
    fn bits(numbers: &[u8]) -> Vec<BitLabel> {
        numbers
            .iter()
            .map(|&bit| BitLabel {
                bit,
                label: format!("B{bit}"),
            })
            .collect()
    }
    #[test]
    fn bit_names_show_in_bit_order_and_flag_a_bit_named_twice() {
        let list = bits(&[12, 0, 15, 3, 3]);
        let order: Vec<u8> = bit_order(&list).iter().map(|&i| list[i].bit).collect();
        assert_eq!(order, [0, 3, 3, 12, 15]);
        // Equal bits keep their stored order.
        assert_eq!(bit_order(&list)[1..3], [3, 4]);
        assert!(named_twice(&list, 3));
        assert!(!named_twice(&list, 12));
    }
}
