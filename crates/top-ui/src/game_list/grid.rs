// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, MouseWheelUnit, Rect, Response, Ui, pos2, text::LayoutJob, vec2};

use super::{Compat, Game, TileSize, media};
use crate::{
    design::{self, Chip, DARK, Meter, Tone, radius, shadow, size, space, text},
    list_focus::GridLayout,
};

const NOMINAL_WIDTH: f32 = 156.;
const NOMINAL_ART_HEIGHT: f32 = 186.;
const TILE_CHROME: f32 = 90.;
const PAD: f32 = space::MD;
/// Minimum gap between tiles, and the fixed gap between rows.
pub(super) const GAP: f32 = space::LG;
/// Spare width widens the column gaps up to this; the rest centres the row.
const MAX_GAP: f32 = 2. * GAP;
const GENERATED_ASPECT: f32 = 0.71;

/// egui receives wheel and touchpad movement through the same event. Group
/// continuous motion into one gesture, including the touchpad's inertial tail.
#[derive(Default)]
pub(super) struct WheelZoom {
    last_event: Option<f64>,
    distance: f32,
    stepped: bool,
}

impl WheelZoom {
    pub(super) fn step(&mut self, time: f64, unit: MouseWheelUnit, delta: f32) -> Option<bool> {
        const PAUSE: f64 = 0.18;
        const POINTS_PER_STEP: f32 = 24.;
        if delta == 0. {
            return None;
        }
        if self.last_event.is_none_or(|last| time - last >= PAUSE) {
            *self = Self::default();
        }
        self.last_event = Some(time);
        if self.stepped {
            return None;
        }
        self.distance += match unit {
            MouseWheelUnit::Point => delta / POINTS_PER_STEP,
            MouseWheelUnit::Line | MouseWheelUnit::Page => delta,
        };
        self.stepped = self.distance.abs() >= 1.;
        self.stepped.then_some(self.distance > 0.)
    }
}

pub(super) fn desired_width(size: TileSize) -> f32 {
    match size {
        TileSize::Small => 128.,
        TileSize::Medium => NOMINAL_WIDTH,
        TileSize::Large => 192.,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn layout(width: f32, size: TileSize) -> GridLayout {
    let desired = desired_width(size);
    let width = width.max(0.);
    let columns = (((width + GAP) / (desired + GAP)) as usize).max(1);
    let tile_width = desired.min(width);
    // Tiles keep their size so the three sizes stay distinct and cover
    // requests stay stable. Spare width first widens the column gaps, up to
    // MAX_GAP, and whatever is left centres the row.
    let gap = if columns > 1 {
        ((width - columns as f32 * tile_width) / (columns - 1) as f32).clamp(GAP, MAX_GAP)
    } else {
        GAP
    };
    let row = columns as f32 * tile_width + (columns - 1) as f32 * gap;
    GridLayout {
        columns,
        tile: vec2(tile_width, art_height(tile_width) + TILE_CHROME),
        gap,
        inset: ((width - row) / 2.).max(0.),
    }
}

pub(super) fn cover_height(size: TileSize) -> f32 {
    art_height(desired_width(size))
}

pub(super) fn art_height(width: f32) -> f32 {
    (width / NOMINAL_WIDTH * NOMINAL_ART_HEIGHT).round()
}

/// Covers share a baseline. Text always has a two-line slot above the
/// chip and meter, regardless of the height of its laid out galley.
pub(super) fn paint_tile(
    ui: &Ui,
    response: &Response,
    game: &Game,
    compatibility: Option<Compat>,
    selected: bool,
    image: Option<media::Asset>,
) {
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let fill = if selected {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::LG, fill);
    design::focus_ring_at_if(ui, response, rect, radius::LG);

    let width = (rect.width() - 2. * PAD).max(0.);
    let art_bottom = rect.top() + PAD + art_height(rect.width());
    let cover_height = (art_bottom - rect.top() - PAD).min(width / GENERATED_ASPECT);
    if cover_height > 0. {
        let cover_width = cover_height * GENERATED_ASPECT;
        let art = Rect::from_min_size(
            pos2(
                rect.center().x - cover_width / 2.,
                art_bottom - cover_height,
            ),
            vec2(cover_width, cover_height),
        );
        painter.add(shadow::POPUP.as_shape(art, 3));
        media::paint_cover(&painter, art, game, image);
    }

    let mut caption = LayoutJob::simple(
        game.title.clone(),
        text::semibold(text::BASE),
        if selected { DARK.strong } else { DARK.text },
        width,
    );
    caption.wrap.max_rows = 2;
    let title = painter.layout_job(caption);
    painter.galley(
        pos2(rect.left() + PAD, art_bottom + space::MD),
        title,
        DARK.text,
    );

    let line = rect.bottom() - PAD - size::CHIP_SM / 2.;
    let right = rect.right() - PAD;
    let compat = compatibility.filter(|_| width >= Meter::SIZE[0]);
    let chip_edge = if let Some(state) = compat {
        let start = right - Meter::SIZE[0];
        state.paint(&painter, pos2(start, line), false);
        start - space::XS
    } else {
        right
    };
    let chip = Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top()),
        pos2(chip_edge, rect.bottom()),
    );
    if chip.is_positive() {
        Chip::new(game.catalogue_system.info().short, Tone::Neutral)
            .small()
            .paint(
                &painter.with_clip_rect(chip.intersect(painter.clip_rect())),
                pos2(chip.left(), line),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x32cd_mark_fits_the_smallest_grid_cover() {
        use crate::game_list::{CartridgeDetails, GameId, System};

        let context = egui::Context::default();
        design::install(&context);
        let game = Game {
            id: GameId(0),
            title: "Synthetic disc".into(),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some("32X CD".into()),
            catalogue_system: System::X32Cd,
            region: None,
            size_bytes: None,
            last_played: None,
        };
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let tile = layout(desired_width(TileSize::Small), TileSize::Small).tile;
            let response = ui.allocate_response(tile, egui::Sense::hover());
            paint_tile(ui, &response, &game, None, false, None);
        });
        output.textures_delta.clear();
        let (clip, text) = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "32XCD" => {
                    Some((shape.clip_rect, text))
                }
                _ => None,
            })
            .expect("generated cover drew the 32XCD mark");
        assert!(clip.contains_rect(text.visual_bounding_rect()));
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn layout_keeps_tile_sizes_distinct_and_distributes_spare_width_into_gaps() {
        for width in 100..=1400 {
            let width = width as f32;
            let small = layout(width, TileSize::Small);
            let medium = layout(width, TileSize::Medium);
            let large = layout(width, TileSize::Large);
            if width >= desired_width(TileSize::Large) {
                assert!(
                    small.tile.x < medium.tile.x && medium.tile.x < large.tile.x,
                    "at {width}: tile widths collided ({}, {}, {})",
                    small.tile.x,
                    medium.tile.x,
                    large.tile.x,
                );
            }
            for (size, grid) in [
                (TileSize::Small, small),
                (TileSize::Medium, medium),
                (TileSize::Large, large),
            ] {
                let total = grid.columns as f32 * grid.tile.x
                    + grid.columns.saturating_sub(1) as f32 * grid.gap;
                assert!(
                    total <= width + 1e-3,
                    "{size:?} at {width}: row width {total} exceeded {width}"
                );
                assert!(
                    (grid.inset * 2. + total - width).abs() < 1e-3 || total > width - 1e-3,
                    "{size:?} at {width}: row {total} is not centred (inset {})",
                    grid.inset
                );
                if grid.columns > 1 {
                    assert!(
                        (GAP - 1e-3..=MAX_GAP + 1e-3).contains(&grid.gap),
                        "{size:?} at {width}: gap {} outside {GAP}..={MAX_GAP}",
                        grid.gap
                    );
                }
            }
        }
    }
}
