// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2,
    vec2,
};

use super::{DARK, focus_ring_at, motion, radius, space, stroke, text};

const TRACK: [f32; 2] = [34., 20.];
const THUMB: f32 = 7.;

/// A switch for a setting that is on or off, with its caption beside it.
/// To a screen reader it is the check box it replaces: `Role::CheckBox`,
/// toggled or not, activated with Space.
#[must_use = "add it with `ui.add`"]
pub struct Toggle<'a> {
    on: &'a mut bool,
    caption: &'a str,
}

impl<'a> Toggle<'a> {
    pub const fn new(on: &'a mut bool, caption: &'a str) -> Self {
        Self { on, caption }
    }
}

impl Widget for Toggle<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self { on, caption } = self;
        let galley = (!caption.is_empty()).then(|| {
            ui.painter().layout_no_wrap(
                caption.to_owned(),
                text::regular(text::BASE),
                Color32::PLACEHOLDER,
            )
        });
        let caption_width = galley
            .as_ref()
            .map_or(0., |galley| space::MD + galley.size().x);
        let height = ui.spacing().interact_size.y.max(TRACK[1]);
        // Room for the focus ring around the track.
        let inset = stroke::FOCUS + 1.;
        let (rect, mut response) = ui.allocate_exact_size(
            vec2(2. * inset + TRACK[0] + caption_width, height),
            Sense::click(),
        );
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        response
            .widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, caption));
        if ui.is_rect_visible(rect) {
            let how = ui
                .ctx()
                .animate_bool_with_time(response.id, *on, motion::FAST);
            let track = Rect::from_min_size(
                pos2(rect.left() + inset, rect.center().y - TRACK[1] / 2.),
                TRACK.into(),
            );
            let hovered = response.hovered();
            let off = if hovered { DARK.hover } else { DARK.raised };
            let lit = if hovered {
                DARK.accent_hover
            } else {
                DARK.accent
            };
            let outline = DARK.border_strong.lerp_to_gamma(Color32::TRANSPARENT, how);
            let painter = ui.painter();
            painter.rect(
                track,
                radius::FULL,
                off.lerp_to_gamma(lit, how),
                Stroke::new(stroke::HAIRLINE, outline),
                StrokeKind::Inside,
            );
            let travel = TRACK[0] - TRACK[1];
            painter.circle_filled(
                pos2(
                    track.left() + TRACK[1] / 2. + travel * how,
                    track.center().y,
                ),
                THUMB,
                DARK.muted.lerp_to_gamma(DARK.on_accent, how),
            );
            if let Some(galley) = galley {
                let at = Align2::LEFT_CENTER
                    .anchor_size(
                        pos2(track.right() + space::MD, rect.center().y),
                        galley.size(),
                    )
                    .min;
                painter.galley(at, galley, DARK.text);
            }
            if response.has_focus() {
                focus_ring_at(ui, rect, radius::MD);
            }
        }
        response
    }
}
