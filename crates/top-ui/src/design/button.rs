// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, vec2,
};

use super::{DARK, focus_ring_at, radius, size, space, stroke, text};

/// How much a button asks for the eye. A surface has at most one
/// [`Primary`](Self::Primary): the action it leads with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonKind {
    /// The next step. Filled with the accent.
    Primary,
    /// Any other action. A quiet fill and an outline.
    Secondary,
    /// An action inside a row or a toolbar: no fill until it is pointed at.
    Ghost,
    /// An action that destroys something: replace a save, remove a folder.
    Danger,
}

/// A button drawn from the tokens. It is a `Role::Button` named by its
/// label, takes the keyboard like egui's own, and uses one widget id, so
/// `ui.next_auto_id()` before `ui.add` names it.
#[must_use = "add it with `ui.add`"]
pub struct Button<'a> {
    label: &'a str,
    kind: ButtonKind,
    small: bool,
    compact: bool,
    min_width: Option<f32>,
    interaction: Option<(egui::Id, Sense)>,
}

impl<'a> Button<'a> {
    pub const fn new(kind: ButtonKind, label: &'a str) -> Self {
        Self {
            label,
            kind,
            small: false,
            compact: false,
            min_width: None,
            interaction: None,
        }
    }

    pub const fn primary(label: &'a str) -> Self {
        Self::new(ButtonKind::Primary, label)
    }

    pub const fn secondary(label: &'a str) -> Self {
        Self::new(ButtonKind::Secondary, label)
    }

    pub const fn ghost(label: &'a str) -> Self {
        Self::new(ButtonKind::Ghost, label)
    }

    pub const fn danger(label: &'a str) -> Self {
        Self::new(ButtonKind::Danger, label)
    }

    /// [`size::CONTROL_SM`] high, for a toast or a dense row.
    pub const fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Tighter horizontal padding at full [`size::CONTROL`] height, for a dense toolbar row.
    pub(crate) const fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Replace the default minimum width, which keeps "OK" from being a dot.
    pub const fn min_width(mut self, width: f32) -> Self {
        self.min_width = Some(width);
        self
    }

    pub(crate) const fn interaction(mut self, id: egui::Id, sense: Sense) -> Self {
        self.interaction = Some((id, sense));
        self
    }
}

impl ButtonKind {
    /// Fill, text and outline for a state.
    fn colors(self, hovered: bool, pressed: bool) -> (Color32, Color32, Stroke) {
        let pick = |rest, hover, down| {
            if pressed {
                down
            } else if hovered {
                hover
            } else {
                rest
            }
        };
        let outline = |color| Stroke::new(stroke::HAIRLINE, color);
        match self {
            Self::Primary => (
                pick(DARK.accent, DARK.accent_hover, DARK.accent_pressed),
                DARK.on_accent,
                Stroke::NONE,
            ),
            Self::Danger => (
                pick(DARK.danger, DARK.danger_hover, DARK.danger_pressed),
                DARK.on_accent,
                Stroke::NONE,
            ),
            Self::Secondary => (
                pick(DARK.raised, DARK.hover, DARK.pressed),
                pick(DARK.text, DARK.strong, DARK.strong),
                outline(pick(DARK.border, DARK.border_strong, DARK.border_strong)),
            ),
            Self::Ghost => (
                pick(Color32::TRANSPARENT, DARK.hover, DARK.pressed),
                pick(DARK.text, DARK.strong, DARK.strong),
                Stroke::NONE,
            ),
        }
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self {
            label,
            kind,
            small,
            compact,
            min_width,
            interaction,
        } = self;
        let (height, padding, font, floor) = if small {
            (
                size::CONTROL_SM,
                if compact { space::SM } else { space::LG - 2. },
                text::SM,
                0.,
            )
        } else if compact {
            (size::CONTROL, space::MD, text::BASE, 0.)
        } else {
            (size::CONTROL, space::XL - 2., text::BASE, 72.)
        };
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            text::semibold(font),
            Color32::PLACEHOLDER,
        );
        let width = (galley.size().x + 2. * padding).max(min_width.unwrap_or(floor));
        let (rect, response) = if let Some((id, sense)) = interaction {
            let (_, rect) = ui.allocate_space(vec2(width, height));
            (rect, ui.interact(rect, id, sense))
        } else {
            ui.allocate_at_least(vec2(width, height), Sense::click())
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        if ui.is_rect_visible(rect) {
            let (fill, ink, outline) =
                kind.colors(response.hovered(), response.is_pointer_button_down_on());
            ui.painter()
                .rect(rect, radius::MD, fill, outline, StrokeKind::Inside);
            let at = Align2::CENTER_CENTER
                .anchor_size(rect.center(), galley.size())
                .min;
            ui.painter().galley(at, galley, ink);
            if response.has_focus() {
                focus_ring_at(ui, rect, radius::MD);
                if matches!(kind, ButtonKind::Primary | ButtonKind::Danger) {
                    // A dark line inside the ring keeps it apart from a
                    // fill that is itself a colour.
                    ui.painter().rect_stroke(
                        rect.shrink(stroke::FOCUS),
                        radius::MD - 2,
                        Stroke::new(stroke::HAIRLINE, DARK.panel),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        response
    }
}
