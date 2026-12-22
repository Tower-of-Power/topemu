// SPDX-License-Identifier: MPL-2.0
//! Recording the travel of a host joystick (ADR-0036 section 6).
//!
//! # Overview
//!
//! Two steps: the player lets go of the stick so that its resting position is
//! read, then circles it so that the ends are read. The host supplies the raw
//! position each pass and stores the result; the dialog only measures.
//!
//! # Input
//!
//! Pointer and keyboard use the buttons. A controller is being measured, so
//! it does not move the focus: South is the leading button and East cancels.
//!
//! # References
//!
//! * `docs/adr/0036-atari-5200-family.md` section 8.

use egui::{Id, Key, Modifiers, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use top_i18n::t;

use crate::design::{Button, DARK, Dialog, radius, space, text};
use crate::pad::{PadAction, pad_actions};

/// The side of the square that shows the stick.
const PLOT: f32 = 160.;

/// The stick's recorded travel, `[x, y]` each.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Travel {
    pub centre: [i16; 2],
    pub min: [i16; 2],
    pub max: [i16; 2],
}

impl Travel {
    fn at(centre: [i16; 2]) -> Self {
        Self {
            centre,
            min: centre,
            max: centre,
        }
    }

    fn include(&mut self, position: [i16; 2]) {
        for (axis, &value) in position.iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }

    /// Whether each axis travelled at least `least` both ways.
    #[must_use]
    pub fn reaches(&self, least: i16) -> bool {
        (0..2).all(|axis| {
            self.min[axis].saturating_add(least) <= self.centre[axis]
                && self.centre[axis].saturating_add(least) <= self.max[axis]
        })
    }
}

/// What the host tells the dialog each pass.
#[derive(Clone, Copy, Debug)]
pub struct CalibrationModel {
    /// The controller port being set up, counted from 0.
    pub port: u8,
    /// The raw stick position.
    pub position: [i16; 2],
    /// The least travel either side of the rest that makes a usable record.
    pub least_travel: i16,
}

/// What the player decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalibrationAction {
    Save(Travel),
    /// Forget what was recorded before.
    UseDefaults,
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Step {
    #[default]
    Rest,
    Circle(Travel),
}

/// The dialog's own state.
#[derive(Debug, Default)]
pub struct Calibration {
    step: Step,
}

/// The buttons a controller or a pointer chose this pass.
#[derive(Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)] // One flag per button.
struct Chosen {
    lead: bool,
    restart: bool,
    defaults: bool,
    cancel: bool,
}

impl Calibration {
    /// Draw the dialog; `Some` once the player is done with it.
    pub fn show(&mut self, ui: &Ui, model: CalibrationModel) -> Option<CalibrationAction> {
        if let Step::Circle(travel) = &mut self.step {
            travel.include(model.position);
        }
        // The stick moves without an interface event.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
        let mut chosen = controller(ui);
        let step = self.step;
        let usable = matches!(step, Step::Circle(travel) if travel.reaches(model.least_travel));
        let port = i64::from(model.port) + 1;
        let title = t!("calibration-title", port = port);
        let shown = Dialog::new(Id::unique("stick calibration"), &title).show(
            ui.ctx(),
            |ui| {
                ui.label(match step {
                    Step::Rest => t!("calibration-rest"),
                    Step::Circle(_) => t!("calibration-circle"),
                });
                ui.add_space(space::SM);
                plot(ui, model.position, step);
                ui.add_space(space::XS);
                ui.label(text::help(t!("calibration-pad-hint")));
            },
            |ui| {
                Dialog::focus_first(ui);
                match step {
                    Step::Rest => {
                        chosen.lead |= ui.add(Button::primary(&t!("calibration-next"))).clicked();
                        chosen.defaults |= ui
                            .add(Button::secondary(&t!("calibration-defaults")))
                            .clicked();
                    }
                    Step::Circle(_) => {
                        chosen.lead |= ui
                            .add_enabled(usable, Button::primary(&t!("calibration-save")))
                            .clicked();
                        chosen.restart |= ui
                            .add(Button::secondary(&t!("calibration-restart")))
                            .clicked();
                    }
                }
                chosen.cancel |= ui.add(Button::ghost(&t!("dialog-cancel"))).clicked();
            },
        );
        let done = if chosen.cancel || shown.should_close {
            Some(CalibrationAction::Cancel)
        } else if chosen.defaults {
            Some(CalibrationAction::UseDefaults)
        } else if chosen.restart {
            self.step = Step::Rest;
            None
        } else if chosen.lead {
            match step {
                Step::Rest => {
                    self.step = Step::Circle(Travel::at(model.position));
                    None
                }
                Step::Circle(travel) => usable.then_some(CalibrationAction::Save(travel)),
            }
        } else {
            None
        };
        if done.is_some() {
            self.step = Step::Rest;
        }
        done
    }
}

/// South and East from a controller. A pad also sends arrow, Enter and Escape
/// keys to the interface; in a pass with a pad press those are taken here.
fn controller(ui: &Ui) -> Chosen {
    let mut chosen = Chosen::default();
    let mut any = false;
    for event in pad_actions(ui.ctx())
        .into_iter()
        .filter(|event| event.pressed)
    {
        any = true;
        match event.action {
            PadAction::Confirm if !event.repeat => chosen.lead = true,
            PadAction::Back if !event.repeat => chosen.cancel = true,
            _ => {}
        }
    }
    if any {
        ui.input_mut(|input| {
            for key in [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Enter,
                Key::Escape,
            ] {
                input.consume_key(Modifiers::NONE, key);
            }
        });
    }
    chosen
}

/// The stick as a dot in a square, with the travel recorded so far.
fn plot(ui: &mut Ui, position: [i16; 2], step: Step) {
    let (rect, response) = ui.allocate_exact_size(vec2(PLOT, PLOT), Sense::hover());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t!("calibration-plot")));
    let at = |[x, y]: [i16; 2]| {
        let share = |value: i16| (f32::from(value) / f32::from(i16::MAX)).clamp(-1.0, 1.0);
        rect.center() + vec2(share(x), share(y)) * (PLOT / 2. - space::SM)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    painter.hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1., DARK.border),
    );
    painter.vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1., DARK.border),
    );
    if let Step::Circle(travel) = step {
        let low = at(travel.min);
        let high = at(travel.max);
        painter.rect_stroke(
            egui::Rect::from_min_max(pos2(low.x, low.y), pos2(high.x, high.y)),
            0,
            Stroke::new(1., DARK.muted),
            StrokeKind::Outside,
        );
    }
    painter.circle_filled(at(position), space::XS + 1., DARK.strong);
}

#[cfg(test)]
mod tests {
    use super::Travel;

    #[test]
    fn travel_is_usable_only_when_every_side_was_reached() {
        let mut travel = Travel::at([100, -100]);
        travel.include([30_000, 30_000]);
        assert!(!travel.reaches(8_000));
        travel.include([-30_000, -30_000]);
        assert!(travel.reaches(8_000));
        assert_eq!(travel.centre, [100, -100]);
        assert_eq!(travel.min, [-30_000, -30_000]);
    }
}
