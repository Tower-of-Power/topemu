// SPDX-License-Identifier: MPL-2.0
//! The line × position scatter shared by the event viewers: the Mega Drive journal
//! viewer ([`crate::events`]), the Neo Geo family "Events" panel and the SNES
//! "Events" panel. A viewer decides
//! what a mark is and what its horizontal axis counts (master ticks since the line
//! anchor, or dots); this module draws the plot, picks the mark under the pointer and
//! reports a click. Marks are plain data, so the plot knows nothing of a chip.
use egui::{Color32, Pos2, Rect, Response, Ui};

/// Height of the plot widget, in points.
const HEIGHT: f32 = 166.;
/// Squared pick radius, in points.
const PICK_SQ: f32 = 25.;

/// One mark on the plot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    /// The row on the vertical axis, in `first..=last` of the plot.
    pub line: u64,
    /// The position on the horizontal axis, in `0..=width` of the plot.
    pub x: u64,
    pub color: Color32,
    /// Draw the selection ring around it.
    pub selected: bool,
}

/// A plot to draw: the axes' extent, the marks and the captions.
pub(crate) struct LineMap<'a> {
    /// The accessible name of the plot.
    pub name: &'a str,
    /// The first and last row of the vertical axis.
    pub first: u64,
    pub last: u64,
    /// The horizontal extent, which the bottom axis labels as `0`, half and full.
    pub width: u64,
    pub marks: &'a [Mark],
    /// Labels drawn left of the plot at the row they name.
    pub line_labels: [Option<(u64, String)>; 2],
    /// The caption under the plot.
    pub footer: String,
}

/// What the pointer did on the plot.
pub(crate) struct Shown {
    pub response: Response,
    /// The index in [`LineMap::marks`] of the mark under the pointer.
    pub hit: Option<usize>,
    pub clicked: bool,
}

impl LineMap<'_> {
    #[allow(clippy::cast_precision_loss)]
    fn point(&self, rect: Rect, line: u64, x: u64) -> Pos2 {
        egui::pos2(
            rect.left() + rect.width() * (x as f32 / self.width.max(1) as f32),
            rect.top()
                + rect.height() * (line.saturating_sub(self.first) as f32 + 0.5)
                    / ((self.last.saturating_sub(self.first)) as f32 + 1.),
        )
    }

    fn hit(&self, rect: Rect, pointer: Pos2) -> Option<usize> {
        self.marks
            .iter()
            .enumerate()
            .filter_map(|(i, mark)| {
                let d = self.point(rect, mark.line, mark.x).distance_sq(pointer);
                (d <= PICK_SQ).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Draw the plot and its caption.
    pub(crate) fn show(&self, ui: &mut Ui) -> Shown {
        self.show_with_height(ui, HEIGHT)
    }

    /// Draw a taller plot for rasters with more scanlines.
    pub(crate) fn show_with_height(&self, ui: &mut Ui, height: f32) -> Shown {
        self.show_with_band(ui, height, None)
    }

    /// Shade a raster interval behind the marks.
    pub(crate) fn show_with_band(
        &self,
        ui: &mut Ui,
        height: f32,
        band: Option<(u64, Color32)>,
    ) -> Shown {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        let name = self.name;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
        let painter = ui.painter();
        painter.rect_filled(rect, 4., Color32::from_rgb(21, 27, 34));
        let plot = Rect::from_min_max(
            rect.min + egui::vec2(46., 9.),
            rect.max - egui::vec2(22., 22.),
        );
        if let Some((start, color)) = band {
            let left = self.point(plot, self.first, start).x;
            painter.rect_filled(
                Rect::from_min_max(egui::pos2(left, plot.top()), plot.right_bottom()),
                0.,
                color,
            );
        }
        let ink = Color32::from_gray(174);
        let font = egui::FontId::monospace(10.);
        for (fraction, label) in [(0., 0), (0.5, self.width / 2), (1., self.width)] {
            let at = egui::pos2(egui::lerp(plot.x_range(), fraction), plot.bottom() + 4.);
            painter.text(
                at,
                egui::Align2::CENTER_TOP,
                label.to_string(),
                font.clone(),
                ink,
            );
        }
        for (line, text) in self.line_labels.iter().flatten() {
            let at = self.point(plot, *line, 0);
            painter.text(
                egui::pos2(plot.left() - 6., at.y),
                egui::Align2::RIGHT_CENTER,
                text,
                font.clone(),
                ink,
            );
        }
        for fraction in [0.25, 0.5, 0.75] {
            let x = egui::lerp(plot.x_range(), fraction);
            painter.vline(x, plot.y_range(), (1., Color32::from_gray(52)));
        }
        let mut selected = None;
        for mark in self.marks {
            let at = self.point(plot, mark.line, mark.x);
            painter.circle_filled(at, 1.8, mark.color);
            if mark.selected {
                selected = Some(at);
            }
        }
        if let Some(at) = selected {
            painter.circle_stroke(at, 5.5, (2., ui.visuals().strong_text_color()));
        }
        let hit = response.hover_pos().and_then(|at| self.hit(plot, at));
        let clicked = response.clicked();
        ui.small(&self.footer);
        Shown {
            response,
            hit,
            clicked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(marks: &[Mark]) -> LineMap<'_> {
        LineMap {
            name: "test",
            first: 10,
            last: 13,
            width: 100,
            marks,
            line_labels: [None, None],
            footer: String::new(),
        }
    }

    fn mark(line: u64, x: u64) -> Mark {
        Mark {
            line,
            x,
            color: Color32::WHITE,
            selected: false,
        }
    }

    #[test]
    fn a_mark_lands_on_the_middle_of_its_row_and_its_share_of_the_width() {
        let marks = [];
        let map = map(&marks);
        let rect = Rect::from_min_size(egui::pos2(0., 0.), egui::vec2(100., 40.));
        // Four rows of ten points: row 11 is the second, its middle at y = 15.
        assert_eq!(map.point(rect, 11, 25), egui::pos2(25., 15.));
        assert_eq!(map.point(rect, 13, 100), egui::pos2(100., 35.));
    }

    #[test]
    fn the_nearest_mark_within_the_radius_is_picked() {
        let marks = [mark(10, 0), mark(11, 25), mark(11, 27)];
        let map = map(&marks);
        let rect = Rect::from_min_size(egui::pos2(0., 0.), egui::vec2(100., 40.));
        assert_eq!(map.hit(rect, egui::pos2(26.9, 15.)), Some(2));
        assert_eq!(map.hit(rect, egui::pos2(25.1, 15.)), Some(1));
        assert_eq!(map.hit(rect, egui::pos2(60., 15.)), None);
    }
}
