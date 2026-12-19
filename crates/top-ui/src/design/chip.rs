// SPDX-License-Identifier: MPL-2.0
use std::sync::Arc;

use egui::{Galley, Painter, Pos2, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, vec2};

use super::{DARK, Tone, radius, size, space, text};

/// A short reading in a pill: a status bar entry, a scope, a tag in a
/// table row. Its tone tints the pill and colours the text; the words
/// still carry the meaning, so a tone is never the only signal.
#[must_use = "draw it with `show` or `paint`"]
pub struct Chip<'a> {
    label: &'a str,
    tone: Tone,
    small: bool,
}

/// A chip with its text laid out: what a caller keeps when it needs the
/// size before it draws, so the text is laid out once.
#[derive(Clone)]
pub struct LaidChip {
    galley: Arc<Galley>,
    size: Vec2,
    tone: Tone,
}

impl<'a> Chip<'a> {
    pub const fn new(label: &'a str, tone: Tone) -> Self {
        Self {
            label,
            tone,
            small: false,
        }
    }

    /// [`size::CHIP_SM`] high, for a tag inside a row.
    pub const fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Lay the text out, once. Everything else works from the result.
    #[must_use]
    pub fn layout(&self, painter: &Painter) -> LaidChip {
        let (font, pad, height) = if self.small {
            (text::XS, space::SM, size::CHIP_SM)
        } else {
            (text::SM, space::MD + 1., size::CHIP)
        };
        let ink = DARK.tone(self.tone).0;
        let galley = painter.layout_no_wrap(self.label.to_owned(), text::regular(font), ink);
        LaidChip {
            size: vec2(galley.size().x + 2. * pad, height),
            galley,
            tone: self.tone,
        }
    }

    /// Paints the chip with its left edge's middle at `at`, for a row that
    /// draws its own cells. It adds no widget: the row says the text.
    pub fn paint(&self, painter: &Painter, at: Pos2) {
        self.layout(painter).paint(painter, at);
    }

    /// Draws the chip: a `Role::Label` that says the text.
    pub fn show(self, ui: &mut Ui) -> Response {
        self.layout(ui.painter()).show(ui, self.label)
    }
}

impl LaidChip {
    /// Keep the text and height intact when a status row needs less padding.
    pub(crate) fn tighten(&mut self) {
        self.size.x = self.galley.size().x + 2. * space::XS;
    }

    #[must_use]
    pub const fn size(&self) -> Vec2 {
        self.size
    }

    /// Paints the chip with its left edge's middle at `at` and returns
    /// the rectangle it covers.
    #[allow(clippy::must_use_candidate)] // Only a caller placing the next tag needs it.
    pub fn paint(&self, painter: &Painter, at: Pos2) -> Rect {
        let rect = Rect::from_min_size(at - vec2(0., self.size.y / 2.), self.size);
        let (ink, fill) = DARK.tone(self.tone);
        painter.rect_filled(rect, radius::FULL, fill);
        let text = rect.center() - self.galley.size() / 2.;
        painter.galley(text, Arc::clone(&self.galley), ink);
        rect
    }

    /// Draws the chip as a `Role::Label` that says `label`. Like egui's
    /// own label, it can take the focus while a screen reader is on, and
    /// only then.
    pub fn show(&self, ui: &mut Ui, label: &str) -> Response {
        let sense = if ui.memory(|memory| memory.options.screen_reader) {
            Sense::focusable_noninteractive()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(self.size, sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        if ui.is_rect_visible(rect) {
            self.paint(ui.painter(), rect.left_center());
            super::focus_ring_at_if(ui, &response, rect, radius::FULL);
        }
        response
    }

    /// Draws the chip as a clickable `Role::Button` that says `label`.
    pub fn show_button(&self, ui: &mut Ui, label: &str) -> Response {
        let (rect, response) = ui.allocate_exact_size(self.size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        if ui.is_rect_visible(rect) {
            self.paint(ui.painter(), rect.left_center());
            if response.hovered() {
                ui.painter().rect_stroke(
                    rect,
                    radius::FULL,
                    egui::Stroke::new(super::stroke::HAIRLINE, DARK.border_strong),
                    egui::StrokeKind::Inside,
                );
            }
            super::focus_ring_at_if(ui, &response, rect, radius::FULL);
        }
        response
    }
}
