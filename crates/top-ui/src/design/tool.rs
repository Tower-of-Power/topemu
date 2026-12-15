// SPDX-License-Identifier: MPL-2.0
use egui::{Align2, Color32, Pos2, Response, Sense, Ui, pos2, vec2};

use super::{DARK, focus_ring_at, radius, size, space, text};

/// A toolbar command: an icon over its name. The caller gives the widget
/// its accessible name and role, since a toolbar's spoken names can differ
/// from the short ones it draws ("Open settings" for "Settings").
#[must_use = "draw it with `show`"]
pub struct ToolButton<'a> {
    title: &'a str,
    sense: Sense,
    selected: bool,
    compact: bool,
}

impl<'a> ToolButton<'a> {
    /// How far the icon's centre sits above the button's.
    pub const ICON_RISE: f32 = 8.;
    const LABEL_DROP: f32 = 14.;

    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            sense: Sense::click(),
            selected: false,
            compact: false,
        }
    }

    pub const fn sense(mut self, sense: Sense) -> Self {
        self.sense = sense;
        self
    }

    /// A command that is on: rewinding, fast-forwarding.
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(crate) const COMPACT_SIZE: f32 = 36.;

    pub(crate) const fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    fn label(&self, ui: &Ui) -> std::sync::Arc<egui::Galley> {
        ui.painter().layout_no_wrap(
            self.title.to_owned(),
            text::regular(text::XS),
            Color32::PLACEHOLDER,
        )
    }

    pub(crate) fn labeled_width(&self, ui: &Ui) -> f32 {
        Self::width(&self.label(ui))
    }

    fn width(label: &egui::Galley) -> f32 {
        (label.size().x + 2. * space::SM).max(size::TOOL[0])
    }

    /// `icon` paints at the centre and in the colour it is given.
    pub fn show(self, ui: &mut Ui, icon: impl FnOnce(&Ui, Pos2, Color32)) -> Response {
        let label = (!self.compact).then(|| self.label(ui));
        let size = label.as_ref().map_or_else(
            || egui::Vec2::splat(Self::COMPACT_SIZE),
            |galley| vec2(Self::width(galley), size::TOOL[1]),
        );
        let (rect, response) = ui.allocate_exact_size(size, self.sense);
        if ui.is_rect_visible(rect) {
            let pressed = response.is_pointer_button_down_on();
            let lit = response.hovered() || response.has_focus();
            let fill = if self.selected {
                DARK.accent_subtle
            } else if pressed {
                DARK.pressed
            } else if lit {
                DARK.hover
            } else {
                Color32::TRANSPARENT
            };
            let (mark, name) = if self.selected {
                (DARK.accent_text, DARK.accent_text)
            } else if lit || pressed {
                (DARK.strong, DARK.strong)
            } else {
                (DARK.text, DARK.muted)
            };
            ui.painter().rect_filled(rect, radius::MD, fill);
            let center = rect.center();
            if let Some(galley) = label {
                icon(ui, pos2(center.x, center.y - Self::ICON_RISE), mark);
                let at = Align2::CENTER_CENTER
                    .anchor_size(pos2(center.x, center.y + Self::LABEL_DROP), galley.size())
                    .min;
                ui.painter().galley(at, galley, name);
            } else {
                icon(ui, center, mark);
            }
            if response.has_focus() {
                focus_ring_at(ui, rect, radius::MD);
            }
        }
        response
    }
}
