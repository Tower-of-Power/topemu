// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use super::{DARK, stroke};

/// Five rising bars, as on a signal meter: a level read by counting, with
/// the colour only added on top. `None` is the meter drawn hollow, for a
/// level nobody has measured.
#[must_use = "draw it with `paint`"]
#[derive(Clone, Copy, Debug)]
pub struct Meter {
    level: Option<u8>,
    color: Color32,
}

impl Meter {
    pub const BARS: u8 = 5;
    /// The meter's width and height, in points.
    pub const SIZE: [f32; 2] = [23., 12.];
    const BAR: f32 = 3.;
    const GAP: f32 = 2.;

    /// `level` bars of [`BARS`](Self::BARS) filled with `color`.
    pub const fn new(level: Option<u8>, color: Color32) -> Self {
        Self { level, color }
    }

    /// Paints the meter with its left edge's middle at `at` and returns
    /// its layout rectangle, [`SIZE`](Self::SIZE) at `at`, for placing a
    /// label after it. A level of zero is struck through, so that
    /// "measured, and nothing" does not look like "not measured"; the
    /// stroke reaches about a point beyond the rectangle's corners.
    #[allow(clippy::must_use_candidate)] // Only a caller placing a label after it needs it.
    pub fn paint(self, painter: &Painter, at: Pos2) -> Rect {
        let rect = Rect::from_min_size(at - vec2(0., Self::SIZE[1] / 2.), Self::SIZE.into());
        for bar in 0..Self::BARS {
            let step = f32::from(bar);
            let height = 4. + 2. * step;
            let left = rect.left() + step * (Self::BAR + Self::GAP);
            let shape = Rect::from_min_max(
                pos2(left, rect.bottom() - height),
                pos2(left + Self::BAR, rect.bottom()),
            );
            match self.level {
                Some(level) if bar < level => painter.rect_filled(shape, 1, self.color),
                Some(_) => painter.rect_filled(shape, 1, DARK.border),
                None => painter.rect_stroke(
                    shape,
                    1,
                    Stroke::new(stroke::HAIRLINE, DARK.border_strong),
                    StrokeKind::Inside,
                ),
            };
        }
        if self.level == Some(0) {
            painter.line_segment(
                [
                    rect.left_bottom() + vec2(-1., 1.),
                    rect.right_top() + vec2(1., -1.),
                ],
                Stroke::new(1.5, self.color),
            );
        }
        rect
    }
}
