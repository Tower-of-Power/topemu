// SPDX-License-Identifier: MPL-2.0
//! The dialog that adjusts one analog control of a device (ADR-0065 §11).
//!
//! # Rules
//!
//! 1. The host owns the values and stores them. The dialog reports a slider
//!    when it is let go, not at every step of a drag.
//! 2. The bar shows where the stick or trigger puts the control now, with the
//!    stored values.
//! 3. The left stick also moves the focus. While the control's own stick is
//!    away from its rest it only moves the bar, so that it can be tried.
//!
//! # References
//!
//! * `docs/adr/0065-controls-pointers-and-vibration.md` §4 and §11.

use egui::{
    FocusDirection, Id, Key, Modifiers, Response, Role, Sense, Slider, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use top_i18n::t;

use crate::design::{self, Button, DARK, Dialog, radius, space, stroke, text};

/// The range of the sensitivity, in percent.
const SENSITIVITY: std::ops::RangeInclusive<u16> = 10..=400;
/// The range of the dead zone, in percent of the travel.
const DEAD_ZONE: std::ops::RangeInclusive<u8> = 0..=90;
/// The height of the bar.
const BAR: f32 = 20.;

/// What the host tells the dialog each pass.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)] // Independent facts of one control.
pub struct AdjustModel<'a> {
    /// The control and its port.
    pub name: &'a str,
    /// Where the sticks and triggers put the control now, from -1 to 1.
    /// `None` when none drives it.
    pub place: Option<f32>,
    /// The control rests at its low end, so the bar starts there.
    pub one_way: bool,
    /// The control's own stick is away from its rest.
    pub moving: bool,
    pub sensitivity: u16,
    /// `None` when no stick or trigger drives the control.
    pub dead_zone: Option<u8>,
    /// Whether the stick turns the control. `None` when there is no choice.
    pub turn: Option<bool>,
    /// The control of a running game can be put in its middle.
    pub center: bool,
    /// A stick drives it, whose travel can be recorded.
    pub calibrate: bool,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdjustAction {
    Sensitivity(u16),
    DeadZone(u8),
    Turn(bool),
    Reverse,
    Center,
    Calibrate,
    Done,
}

/// The dialog's own state: the sliders that the pointer holds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Adjust {
    sensitivity: Option<u16>,
    dead_zone: Option<u8>,
}

/// The value to report: the one that a slider was left at.
pub(crate) fn settled<T: Copy>(response: &Response, value: T, held: &mut Option<T>) -> Option<T> {
    if response.changed() {
        *held = Some(value);
    }
    if response.dragged() {
        None
    } else {
        held.take()
    }
}

impl Adjust {
    /// Draw the dialog and return what the player asked for this pass.
    pub fn show(&mut self, ui: &Ui, model: &AdjustModel<'_>) -> Vec<AdjustAction> {
        let mut actions = Vec::new();
        if model.place.is_some() {
            // The stick moves without an interface event.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        if model.moving {
            keep_focus(ui);
        }
        let title = t!("adjust-title", control = model.name);
        let shown = Dialog::new(Id::unique("adjust control"), &title).show(
            ui.ctx(),
            |ui| {
                if let Some(place) = model.place {
                    ui.label(text::help(t!("adjust-place")));
                    bar(ui, place, model.one_way);
                    ui.add_space(space::SM);
                }
                self.values(ui, model, &mut actions);
                ui.add_space(space::SM);
                ui.horizontal_wrapped(|ui| {
                    let mut offer = |shown: bool, label: String, action| {
                        if !shown {
                            return;
                        }
                        let button = ui.add(Button::secondary(&label));
                        if button.clicked() {
                            actions.push(action);
                        }
                    };
                    offer(true, t!("adjust-reverse"), AdjustAction::Reverse);
                    offer(model.center, t!("adjust-center"), AdjustAction::Center);
                    offer(
                        model.calibrate,
                        t!("adjust-calibrate"),
                        AdjustAction::Calibrate,
                    );
                });
            },
            |ui| {
                Dialog::focus_first(ui);
                ui.add(Button::primary(&t!("adjust-done"))).clicked()
            },
        );
        if shown.actions || shown.should_close {
            actions.push(AdjustAction::Done);
        }
        actions
    }

    fn values(&mut self, ui: &mut Ui, model: &AdjustModel<'_>, actions: &mut Vec<AdjustAction>) {
        if let Some(turn) = model.turn {
            ui.horizontal_wrapped(|ui| {
                for (value, label) in [(false, t!("adjust-follow")), (true, t!("adjust-turn"))] {
                    let choice = ui.radio(turn == value, label);
                    design::focus_ring(ui, &choice);
                    if choice.clicked() && turn != value {
                        actions.push(AdjustAction::Turn(value));
                    }
                }
            });
        }
        let mut value = self.sensitivity.unwrap_or(model.sensitivity);
        let slider = Slider::new(&mut value, SENSITIVITY)
            .suffix(" %")
            .text(t!("adjust-sensitivity"));
        let response = design::slider(ui, slider);
        actions.extend(
            settled(&response, value, &mut self.sensitivity).map(AdjustAction::Sensitivity),
        );
        if let Some(dead_zone) = model.dead_zone {
            let mut value = self.dead_zone.unwrap_or(dead_zone);
            let slider = Slider::new(&mut value, DEAD_ZONE)
                .suffix(" %")
                .text(t!("adjust-dead-zone"));
            let response = design::slider(ui, slider);
            actions
                .extend(settled(&response, value, &mut self.dead_zone).map(AdjustAction::DeadZone));
        }
    }
}

/// Take the arrow keys that a moving stick sends to the interface.
fn keep_focus(ui: &Ui) {
    ui.input_mut(|input| {
        for key in [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ] {
            input.consume_key(Modifiers::NONE, key);
        }
    });
    ui.memory_mut(|memory| memory.move_focus(FocusDirection::None));
}

/// The control's range, filled from its rest to where it is.
fn bar(ui: &mut Ui, place: f32, one_way: bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, t!("adjust-place")));
    let place = place.clamp(-1., 1.);
    let share = if one_way {
        place.abs()
    } else {
        f32::midpoint(place, 1.)
    };
    let origin = if one_way { 0. } else { 0.5 };
    let at = |share: f32| egui::lerp(rect.x_range(), share);
    let painter = ui.painter();
    painter.rect(
        rect,
        radius::SM,
        DARK.raised,
        Stroke::new(stroke::HAIRLINE, DARK.border),
        StrokeKind::Inside,
    );
    let ends = [at(share.min(origin)), at(share.max(origin))];
    painter.rect_filled(
        egui::Rect::from_min_max(pos2(ends[0], rect.top()), pos2(ends[1], rect.bottom())),
        radius::SM,
        DARK.accent,
    );
    painter.vline(
        at(share),
        rect.y_range(),
        Stroke::new(stroke::FOCUS, DARK.strong),
    );
}
