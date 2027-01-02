// SPDX-License-Identifier: MPL-2.0
use std::{f32::consts::TAU, time::Duration};

use egui::{Color32, Rect, Response, Role, Sense, Ui, Vec2, Widget, WidgetInfo};

use super::DARK;

/// A ring of dots with one bright dot that goes around: something is on its
/// way and nobody knows how long it takes.
///
/// It moves ten times a second and asks for no frame between two steps. The
/// spinner of egui asks for every frame the display can show, and then a wait
/// for a file draws the whole window without pause.
#[must_use = "add it with `ui.add`, or draw it with `paint_at`"]
#[derive(Clone, Copy, Debug)]
pub struct Spinner {
    size: f32,
    color: Color32,
}

impl Spinner {
    /// How long one picture of the ring stays.
    pub const STEP: Duration = Duration::from_millis(100);
    const DOTS: u8 = 10;

    pub const fn new(size: f32) -> Self {
        Self {
            size,
            color: DARK.accent_text,
        }
    }

    /// The dot that is bright at `seconds` on the UI clock.
    fn lead(seconds: f64) -> u8 {
        let dots = f64::from(Self::DOTS);
        let step = (seconds / Self::STEP.as_secs_f64()).floor();
        // In `0..DOTS`; a clock that is not a number gives the first dot.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let lead = step.rem_euclid(dots) as u8;
        lead
    }

    /// Draw the ring in `rect` and ask for the frame of its next step.
    pub fn paint_at(self, ui: &Ui, rect: Rect) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        ui.ctx().request_repaint_after(Self::STEP);
        let lead = Self::lead(ui.input(|input| input.time));
        let outer = rect.width().min(rect.height()) / 2.;
        let dot = outer / 5.;
        for index in 0..Self::DOTS {
            let angle = TAU * f32::from(index) / f32::from(Self::DOTS);
            // The dots behind the bright one fade with their distance.
            let behind = (lead + Self::DOTS - index) % Self::DOTS;
            let strength = 1. - 0.85 * f32::from(behind) / f32::from(Self::DOTS - 1);
            ui.painter().circle_filled(
                rect.center() + Vec2::angled(angle) * (outer - dot),
                dot,
                self.color.gamma_multiply(strength),
            );
        }
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        response.widget_info(|| WidgetInfo::new(Role::ProgressIndicator));
        self.paint_at(ui, rect);
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_takes_one_step_at_a_time_and_goes_around() {
        let leads: Vec<_> = (0..11_u8)
            .map(|step| Spinner::lead(f64::from(step).mul_add(0.1, 0.05)))
            .collect();
        assert_eq!(leads, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0]);
        assert_eq!(Spinner::lead(f64::NAN), 0);
    }

    #[test]
    fn a_spinner_waits_for_its_next_step_and_does_not_ask_for_every_frame() {
        let context = egui::Context::default();
        let mut delay = Duration::ZERO;
        // The first passes of a context ask for another at once.
        for pass in 0..4_u8 {
            let input = egui::RawInput {
                time: Some(f64::from(pass)),
                ..egui::RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                ui.add(Spinner::new(20.));
            });
            output.textures_delta.clear();
            delay = output
                .viewport_output
                .values()
                .map(|viewport| viewport.repaint_delay)
                .min()
                .unwrap();
        }
        assert!(
            delay > Duration::from_millis(50) && delay <= Spinner::STEP,
            "{delay:?}"
        );
    }
}
