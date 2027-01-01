//! Small reusable controls.
use super::colors;
use crate::model::Role;
use eframe::egui;

/// How long an armed destructive button waits for its confirming click.
const ARM_SECONDS: f64 = 4.;

/// A destructive button that needs two clicks: the first arms it (it then reads
/// "Confirm …?" in the error colour), the second within a few seconds performs
/// the action. Returns true on the confirming click.
pub fn confirm_button(ui: &mut egui::Ui, id: impl egui::AsIdSalt, label: &str) -> bool {
    let id = ui.scope_id().with(("confirm-button", id));
    let now = ui.input(|i| i.time);
    let armed = ui
        .ctx()
        .data_mut(|d| d.get_temp::<f64>(id))
        .is_some_and(|at| now - at < ARM_SECONDS);
    if armed {
        let text = egui::RichText::new(format!("Confirm {}?", label.to_lowercase()))
            .color(colors::role(ui, Role::Error));
        let clicked = ui
            .small_button(text)
            .on_hover_text("Click again to confirm. This cannot be undone.")
            .clicked();
        if clicked {
            ui.ctx().data_mut(|d| d.remove::<f64>(id));
        } else {
            // Repaint when the arm expires so the label reverts on its own.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(ARM_SECONDS));
        }
        clicked
    } else {
        if ui.small_button(label).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(id, now));
        }
        false
    }
}

/// The emphasised action of a view: accent fill, dark text.
pub fn primary(ui: &egui::Ui, text: &str) -> egui::Button<'static> {
    let accent = super::theme::of(ui).accent;
    let text_color = if ui.visuals().dark_mode {
        super::theme::DARK.well
    } else {
        egui::Color32::WHITE
    };
    egui::Button::new(egui::RichText::new(text).color(text_color)).fill(accent)
}

pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let button = primary(ui, text);
    ui.add(button)
}

/// A compact segmented choice between a few values.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    let palette = super::theme::of(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        for (option, label) in options {
            let selected = *value == *option;
            let text = egui::RichText::new(*label);
            // The chosen segment is filled; the others are only outlined, so
            // the group reads as one choice and not as a row of buttons.
            let button = if selected {
                egui::Button::new(text.color(palette.accent).strong())
                    .fill(palette.accent.gamma_multiply(if ui.visuals().dark_mode {
                        0.38
                    } else {
                        0.24
                    }))
                    .stroke(egui::Stroke::new(1_f32, palette.accent))
            } else {
                // The theme's own outline, which brightens on hover.
                egui::Button::new(text.color(palette.text_weak)).fill(egui::Color32::TRANSPARENT)
            }
            // Reported to assistive technology as the chosen segment.
            .selected(selected);
            let response = ui.add(button);
            if selected {
                // An underline as well as colour marks the choice.
                let rect = response.rect;
                ui.painter().hline(
                    rect.x_range().shrink(3.),
                    rect.bottom() - 1.5,
                    egui::Stroke::new(2_f32, palette.accent),
                );
            }
            if response.clicked() {
                *value = *option;
            }
        }
    });
}

/// A button that fires only after being held for `seconds` (pointer, or
/// Space/Enter while focused); the fill shows progress, and releasing early
/// cancels.
pub fn hold_button(ui: &mut egui::Ui, label: &str, seconds: f64) -> bool {
    let warn = colors::role(ui, Role::Warn);
    // egui stops treating a press as a click after 0.8 s; sensing drags too
    // keeps the button pressed for as long as it is held.
    let response = ui.add(
        egui::Button::new(egui::RichText::new(label).color(warn))
            .min_size(egui::vec2(140., 0.))
            .sense(egui::Sense::click_and_drag()),
    );
    // Held with the pointer, or with Space or Enter while focused.
    let keyed = response.has_focus()
        && ui.input(|i| i.key_down(egui::Key::Space) || i.key_down(egui::Key::Enter));
    let held = response.is_pointer_button_down_on() || keyed;
    // The same dialog is drawn in every native window, with the same ids;
    // each window times its own hold, or one not being pressed would reset
    // the other's every frame.
    let key = response.id.with(("hold", ui.ctx().viewport_id()));
    let now = ui.input(|i| i.time);
    let Some(progress) = hold_progress(ui.ctx(), key, held, now, seconds) else {
        return false;
    };
    let mut fill = response.rect;
    fill.set_width(fill.width() * progress);
    ui.painter().rect_filled(
        fill,
        ui.visuals().widgets.active.corner_radius,
        warn.gamma_multiply(0.3),
    );
    if progress >= 1. {
        return true;
    }
    ui.ctx().request_repaint();
    false
}
/// How far a hold timed under `key` has come (0–1), or None when not held.
/// Reaching 1 ends the hold, so the next press starts again from 0.
pub(super) fn hold_progress(
    ctx: &egui::Context,
    key: egui::Id,
    held: bool,
    now: f64,
    seconds: f64,
) -> Option<f32> {
    if !held {
        ctx.data_mut(|d| d.remove_temp::<f64>(key));
        return None;
    }
    let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    let progress = ((now - start) / seconds).clamp(0., 1.) as f32;
    if progress >= 1. {
        ctx.data_mut(|d| d.remove_temp::<f64>(key));
    }
    Some(progress)
}

/// The toolbar's connection summary: status dot, device and transport, and
/// whether this session holds Control.
pub fn device_chip(ui: &egui::Ui, session: &super::session::Session) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let palette = super::theme::of(ui);
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    let (role, state) = match &session.connection {
        Some(c) if c.reconnecting => (Role::Warn, "Reconnecting"),
        _ if session.busy => (Role::Info, "Connecting"),
        Some(_) if session.connected() => (Role::Ok, ""),
        _ => (Role::Idle, "Offline"),
    };
    let mut job = LayoutJob::default();
    job.append(
        "● ",
        0.,
        TextFormat::simple(body.clone(), colors::role(ui, role)),
    );
    match session.connection.as_ref().filter(|_| state.is_empty()) {
        Some(c) => {
            if let Some(name) = &c.device_name {
                job.append(name, 0., TextFormat::simple(body.clone(), palette.text));
                job.append("  ", 0., TextFormat::simple(body.clone(), palette.text));
            }
            job.append(
                &format!("{}:{}", c.ip, c.port),
                0.,
                TextFormat::simple(mono, palette.text),
            );
            job.append(
                &format!("  {:?}", c.interface_type).to_uppercase(),
                0.,
                TextFormat::simple(small.clone(), palette.text_weak),
            );
            // Control has its own segment beside the chip (`control_segment`).
            if session.exposure().is_some() {
                job.append(
                    "  UNSECURED",
                    0.,
                    TextFormat::simple(small, colors::role(ui, Role::Warn)),
                );
            }
        }
        None => job.append(state, 0., TextFormat::simple(body, palette.text)),
    }
    job
}

/// The Control state: a lock and the interface that has Control, so the
/// permission to write is clear from across the room in both themes.
pub fn control_segment(ui: &mut egui::Ui, session: &super::session::Session) -> egui::Response {
    let (role, icon, text, hover) = if session.controlled() {
        let (text, hover) = if session.shares_control() {
            (
                "Control held (shared on UDP)".to_string(),
                "This session may write values and send commands. So can each other UDP \
                 client of this device: the device knows only the transport.",
            )
        } else {
            (
                "Control held".to_string(),
                "This session may write values and send commands",
            )
        };
        (
            Role::Accent,
            super::icons::UNLOCKED,
            text,
            hover.to_string(),
        )
    } else {
        let owner = session.control_owner();
        let hover = match owner {
            0 => "No interface has Control. Writes and commands are blocked until you take it."
                .to_string(),
            owner => format!(
                "Now {} has Control. This session did not take it, so writes and commands are \
                 blocked.",
                super::session::control_interface_name(owner)
            ),
        };
        let name = super::session::control_interface_short(owner);
        (
            Role::Warn,
            super::icons::LOCKED,
            format!("Control: {name}"),
            hover,
        )
    };
    let color = colors::role(ui, role);
    ui.label(egui::RichText::new(format!("{icon} {text}")).color(color))
        .on_hover_text(hover)
}

/// Counts of write and command outcomes that need attention, each in its
/// role colour with its shape; a count of zero is not shown. Returns true
/// when a count was clicked.
pub fn outcome_counts(ui: &mut egui::Ui, session: &super::session::Session) -> bool {
    use super::session::OutcomeStatus;
    let mut counts = [0_usize; 3];
    for outcome in session.writes.values().chain(session.commands.values()) {
        match outcome.status {
            OutcomeStatus::Sending => counts[0] += 1,
            OutcomeStatus::Unknown => counts[1] += 1,
            OutcomeStatus::Refused => counts[2] += 1,
            OutcomeStatus::Confirmed => {}
        }
    }
    let mut clicked = false;
    let kinds = [
        (
            Role::Info,
            "writing",
            "Writes or commands sent and waiting for the device to reply",
        ),
        (
            Role::Warn,
            "no ack",
            "Writes or commands with no acknowledgement: the outcome is unknown",
        ),
        (
            Role::Error,
            "refused",
            "Writes or commands the device refused",
        ),
    ];
    for (count, (role, word, hover)) in counts.into_iter().zip(kinds) {
        if count == 0 {
            continue;
        }
        let text = egui::RichText::new(format!("{} {count} {word}", colors::mark(role)))
            .color(colors::role(ui, role));
        clicked |= ui
            .add(egui::Button::new(text).frame(false))
            .on_hover_text(format!("{hover}. Click to open the Activity Log."))
            .clicked();
    }
    clicked
}

/// Outlines a field whose value is changed but not yet saved or sent;
/// `changed` false leaves it unmarked. Returns the response for chaining.
pub fn mark_unsaved(ui: &egui::Ui, response: egui::Response, changed: bool) -> egui::Response {
    // Drawn inside the field, so table rows and cards never clip it.
    if changed {
        super::write_field::outline(ui, response.rect, Role::Warn);
    }
    response
}

/// The line between read-only and read/write registers: subtle, but visible
/// in both themes.
pub fn access_boundary(
    painter: &egui::Painter,
    palette: &super::theme::Palette,
    x: egui::Rangef,
    y: f32,
) {
    painter.hline(
        x,
        y,
        egui::Stroke::new(1_f32, palette.text_weak.gamma_multiply(0.45)),
    );
}
