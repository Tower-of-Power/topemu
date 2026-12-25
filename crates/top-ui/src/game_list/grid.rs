// SPDX-License-Identifier: MPL-2.0
//! Grid cards (UX-C2 #1046, plan r3 §5.1): the cover alone, in its
//! system's real box shape ([`BoxAspect`]), the title once below it, the
//! system chip only in All Games, and compatibility as a small pip in the
//! cover's corner. Cards are small enough that five or six fit across a
//! 1500 pt window.
//!
//! On hover or focus a cover rises over [`HOVER_LIFT_MS`] from
//! [`Elevation::Raised`] to [`Elevation::Floating`]. With reduced motion it
//! does not move; its shadow deepens at once. Nothing repaints once a card
//! has settled, and a hosted cover on its way draws a [`Skeleton`] that
//! sweeps only with full motion.
//!
//! [`HOVER_LIFT_MS`]: design::motion::HOVER_LIFT_MS
use egui::{
    Color32, MouseWheelUnit, Painter, Rect, Response, Shadow, Stroke, StrokeKind, Ui, pos2,
    text::LayoutJob, vec2,
};

use super::{
    Compat, Game, TileSize,
    cover::{self, BoxAspect},
    media,
};
use crate::{
    design::{
        self, Chip, DARK, Elevation, Meter, Skeleton, Tone, radius, size, space, stroke, text,
    },
    list_focus::GridLayout,
    motion::Motion,
};

/// Around the card: room for the selection fill and the focus ring.
const PAD: f32 = space::XS;
/// Minimum gap between cards, and the fixed gap between rows.
pub(super) const GAP: f32 = space::LG;
/// Spare width widens the column gaps up to this; the rest centres the row.
const MAX_GAP: f32 = 3. * GAP;
/// One line of the title under the cover; the caption has room for two.
const TITLE_LINE: f32 = 18.;
/// How far a hovered or focused cover rises, in points.
const LIFT: f32 = 4.;
/// The narrowest cover that still carries the compatibility pip.
const PIP_MIN: f32 = 60.;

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

/// What a grid's cards hold besides the cover.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Cards {
    /// A game shown has a tall (2:3) box, so the cover slot takes that
    /// shape and every cover sits on the same baseline.
    pub tall: bool,
    /// The system chip under the title: All Games only.
    pub chip: bool,
}

/// A card's width, its selection margin included.
pub(super) fn desired_width(size: TileSize) -> f32 {
    match size {
        TileSize::Small => 120.,
        TileSize::Medium => 148.,
        TileSize::Large => 184.,
    }
}

fn cover_width(tile_width: f32) -> f32 {
    (tile_width - 2. * PAD).max(0.)
}

fn slot_aspect(tall: bool) -> BoxAspect {
    if tall {
        BoxAspect::Tall
    } else {
        BoxAspect::Standard
    }
}

/// The cover slot's height in a card `tile_width` wide.
pub(super) fn art_height(tile_width: f32, tall: bool) -> f32 {
    (cover_width(tile_width) / slot_aspect(tall).ratio()).round()
}

/// Below the cover: two lines of title and, in All Games, the chip.
fn caption_height(chip: bool) -> f32 {
    space::SM + 2. * TITLE_LINE + if chip { space::XS + size::CHIP_SM } else { 0. }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn layout(width: f32, size: TileSize, cards: Cards) -> GridLayout {
    let desired = desired_width(size);
    let width = width.max(0.);
    let columns = (((width + GAP) / (desired + GAP)) as usize).max(1);
    let tile_width = desired.min(width);
    // Cards keep their size so the three sizes stay distinct and cover
    // requests stay stable. Spare width first widens the column gaps, up to
    // MAX_GAP, and whatever is left centres the row.
    let gap = if columns > 1 {
        ((width - columns as f32 * tile_width) / (columns - 1) as f32).clamp(GAP, MAX_GAP)
    } else {
        GAP
    };
    let row = columns as f32 * tile_width + (columns - 1) as f32 * gap;
    let height = PAD + art_height(tile_width, cards.tall) + caption_height(cards.chip) + PAD;
    GridLayout {
        columns,
        tile: vec2(tile_width, height),
        gap,
        inset: ((width - row) / 2.).max(0.),
    }
}

/// The height covers are requested at, in points: the tall slot of the
/// size, whatever the grid's width or the systems shown, so a cover's
/// cache key holds.
pub(super) fn cover_height(size: TileSize) -> f32 {
    art_height(desired_width(size), true)
}

/// How far a card has risen at lift progress `t`: nothing with reduced
/// motion.
pub(super) fn rise(t: f32, motion: Motion) -> f32 {
    if motion.reduced {
        0.
    } else {
        LIFT * t.clamp(0., 1.)
    }
}

/// The shadow at lift progress `t`, from a resting card's to a floating
/// one's.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Between two small values.
pub(super) fn lift_shadow(t: f32) -> Shadow {
    let (low, high) = (Elevation::Raised.shadow(), Elevation::Floating.shadow());
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 1. };
    let unsigned = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    let signed = |a: i8, b: i8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as i8;
    Shadow {
        offset: [
            signed(low.offset[0], high.offset[0]),
            signed(low.offset[1], high.offset[1]),
        ],
        blur: unsigned(low.blur, high.blur),
        spread: unsigned(low.spread, high.spread),
        color: low.color.lerp_to_gamma(high.color, t),
    }
}

/// The lift's progress for the card `response` answers: towards 1 while
/// it is hovered or has the focus, over [`design::motion::HOVER_LIFT_MS`].
/// egui asks for frames only while it moves; reduced motion jumps.
pub(super) fn lift(ui: &Ui, response: &Response, motion: Motion) -> f32 {
    design::motion::animate(
        ui.ctx(),
        response.id.with("card lift"),
        response.hovered() || response.has_focus(),
        motion,
        design::motion::HOVER_LIFT_MS,
    )
}

/// How a card is drawn on this pass.
#[derive(Clone, Copy)]
pub(super) struct TileState {
    /// Tested compatibility; an untested game has no pip.
    pub compatibility: Option<Compat>,
    pub selected: bool,
    pub cards: Cards,
    pub motion: Motion,
}

/// The cover's rectangle in a card at `rect`, before it rises: its box
/// shape, on the slot's baseline, centred.
fn cover_rect(rect: Rect, system: super::System, tall: bool) -> Rect {
    let width = cover_width(rect.width());
    let bottom = rect.top() + PAD + art_height(rect.width(), tall);
    let ratio = BoxAspect::of(system).ratio();
    let height = (width / ratio).min(bottom - rect.top() - PAD).max(0.);
    let width = height * ratio;
    Rect::from_min_max(
        pos2(rect.center().x - width / 2., bottom - height),
        pos2(rect.center().x + width / 2., bottom),
    )
}

/// Covers share a baseline. The title always has a two-line slot under the
/// cover, and the chip its own line at the foot.
pub(super) fn paint_tile(
    ui: &Ui,
    response: &Response,
    game: &Game,
    state: TileState,
    art: media::CoverArt,
) {
    let rect = response.rect;
    let painter = ui
        .painter()
        .with_clip_rect(rect.expand(GAP / 2.).intersect(ui.clip_rect()));
    if state.selected {
        painter.rect_filled(rect, radius::LG, DARK.accent_subtle);
    }
    let t = lift(ui, response, state.motion);
    let resting = cover_rect(rect, game.catalogue_system, state.cards.tall);
    let cover = resting.translate(vec2(0., -rise(t, state.motion)));
    if cover.is_positive() {
        painter.add(lift_shadow(t).as_shape(cover, radius::MD));
        paint_art(ui, &painter, cover, game, art, state.motion);
        if let Some(compat) = state.compatibility
            && cover.width() >= PIP_MIN
        {
            paint_pip(&painter, cover, compat);
        }
    }

    let width = (rect.width() - 2. * PAD).max(0.);
    let mut caption = LayoutJob::simple(
        game.title.clone(),
        text::semibold(text::BASE),
        if state.selected {
            DARK.strong
        } else {
            DARK.text
        },
        width,
    );
    caption.wrap.max_rows = 2;
    let title = painter.layout_job(caption);
    painter.galley(
        pos2(rect.left() + PAD, resting.bottom() + space::SM),
        title,
        DARK.text,
    );

    if state.cards.chip {
        let line = rect.bottom() - PAD - size::CHIP_SM / 2.;
        let chip = Rect::from_min_max(
            pos2(rect.left() + PAD, rect.top()),
            pos2(rect.right() - PAD, rect.bottom()),
        );
        if chip.is_positive() {
            let clipped = painter.with_clip_rect(chip.intersect(painter.clip_rect()));
            let sys_chip = Chip::new(game.catalogue_system.info().short, Tone::Neutral)
                .small()
                .layout(&clipped);
            sys_chip.paint(&clipped, pos2(chip.left(), line));
            let mut next_left = chip.left() + sys_chip.size().x + space::XS;
            if let Some(console) = &game.details.console_badge {
                let badge = Chip::new(console, Tone::Accent).small().layout(&clipped);
                if next_left + badge.size().x <= chip.right() {
                    badge.paint(&clipped, pos2(next_left, line));
                    next_left += badge.size().x + space::XS;
                }
            }
            let flag = if game.details.sgb_enhanced {
                Some("SGB".to_owned())
            } else {
                game.details.flag_badge()
            };
            if let Some(flag) = flag {
                let flag = Chip::new(&flag, Tone::Accent).small().layout(&clipped);
                if next_left + flag.size().x <= chip.right() {
                    flag.paint(&clipped, pos2(next_left, line));
                }
            }
        }
    }
    design::focus_ring_at_if(ui, response, rect, radius::LG);
}

/// The cover itself: the hosted picture, a loading placeholder while it
/// is on its way, or the generated cover.
fn paint_art(
    ui: &Ui,
    painter: &Painter,
    cover: Rect,
    game: &Game,
    art: media::CoverArt,
    motion: Motion,
) {
    if art.image.is_none_or(|image| image.opacity < 1.) {
        if art.loading {
            let skeleton = Skeleton::new(cover.size(), motion)
                .radius(radius::MD)
                .time(ui.input(|input| input.time));
            skeleton.paint(painter, cover);
            if skeleton.animating() {
                ui.ctx().request_repaint();
            }
        } else {
            cover::placeholder(
                painter,
                cover,
                game.catalogue_system.info().short,
                &game.title,
            );
        }
    }
    if let Some(image) = art.image {
        image.paint_fill(painter, cover);
    }
}

/// Compatibility as a small pip in the cover's top-right corner: the
/// meter's bars on a dark lozenge, so the level reads by counting as well
/// as by colour. The card's accessible description names the state.
fn paint_pip(painter: &Painter, cover: Rect, state: Compat) {
    let size = vec2(
        Meter::SIZE[0] + 2. * space::XS,
        Meter::SIZE[1] + 2. * space::XS,
    );
    let pip = Rect::from_min_size(
        pos2(cover.right() - space::XS - size.x, cover.top() + space::XS),
        size,
    );
    painter.rect_filled(pip, radius::FULL, Color32::from_black_alpha(190));
    painter.rect_stroke(
        pip,
        radius::FULL,
        Stroke::new(stroke::HAIRLINE, DARK.border),
        StrokeKind::Inside,
    );
    state.paint(painter, pos2(pip.left() + space::XS, pip.center().y), false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_list::{CartridgeDetails, GameId, System, systems};

    fn game(system: System) -> Game {
        Game {
            id: GameId(0),
            title: "Synthetic disc".into(),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some(system.info().short.into()),
            catalogue_system: system,
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: None,
        }
    }

    const ALL_GAMES: Cards = Cards {
        tall: true,
        chip: true,
    };

    #[test]
    fn x32cd_mark_fits_the_smallest_grid_cover() {
        let context = egui::Context::default();
        design::install(&context);
        let game = game(System::X32Cd);
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let tile = layout(desired_width(TileSize::Small), TileSize::Small, ALL_GAMES).tile;
            let response = ui.allocate_response(tile, egui::Sense::hover());
            let state = TileState {
                compatibility: None,
                selected: false,
                cards: ALL_GAMES,
                motion: Motion::REDUCED,
            };
            paint_tile(ui, &response, &game, state, media::CoverArt::default());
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
        for cards in [
            ALL_GAMES,
            Cards {
                tall: false,
                chip: false,
            },
        ] {
            for width in 100..=1400 {
                let width = width as f32;
                let small = layout(width, TileSize::Small, cards);
                let medium = layout(width, TileSize::Medium, cards);
                let large = layout(width, TileSize::Large, cards);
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

    /// Plan r3 §5.1: five or six cards across a 1500 pt window. With both
    /// side panels open at their default widths five fit; with the systems
    /// list folded to its rail, six.
    #[test]
    fn five_to_six_medium_cards_fit_across_at_1500_points() {
        let window = 1500.;
        let details = f32::from(crate::game_list::LibraryView::default().details_width);
        let margins = 2. * space::LG;
        let open = window - details - systems::OPEN_WIDTH - margins;
        let folded = window - details - systems::RAIL_WIDTH - margins;
        let both = layout(open, TileSize::Medium, ALL_GAMES).columns;
        let rail = layout(folded, TileSize::Medium, ALL_GAMES).columns;
        assert_eq!(both, 5, "panels open: {open} pt");
        assert_eq!(rail, 6, "systems folded: {folded} pt");
        // Small cards fit more, large fewer, at the same width.
        assert!(layout(open, TileSize::Small, ALL_GAMES).columns > both);
        assert!(layout(open, TileSize::Large, ALL_GAMES).columns < both);
    }

    /// The slot takes the tallest box shown; a 3:4 cover in a 2:3 slot sits
    /// on the same baseline, centred, with its own shape.
    #[test]
    fn covers_take_their_box_shape_on_a_shared_baseline() {
        let width = desired_width(TileSize::Medium);
        assert!(art_height(width, true) > art_height(width, false));
        let card = Rect::from_min_size(
            pos2(0., 0.),
            layout(width, TileSize::Medium, ALL_GAMES).tile,
        );
        let tall = cover_rect(card, System::MegaDrive, true);
        let standard = cover_rect(card, System::GameGear, true);
        assert!((tall.bottom() - standard.bottom()).abs() < 1e-3);
        assert!((tall.width() / tall.height() - 2. / 3.).abs() < 1e-3);
        assert!((standard.width() / standard.height() - 0.75).abs() < 1e-3);
        assert!((tall.center().x - standard.center().x).abs() < 1e-3);
        assert!(card.contains_rect(tall) && card.contains_rect(standard));
        // The request height ignores the systems shown.
        assert!((cover_height(TileSize::Medium) - art_height(width, true)).abs() < 1e-3);
    }

    /// Without the chip line (a single system) the card is shorter.
    #[test]
    fn the_system_chip_line_shows_only_in_all_games() {
        let width = 900.;
        let all = layout(width, TileSize::Medium, ALL_GAMES);
        let single = layout(
            width,
            TileSize::Medium,
            Cards {
                tall: true,
                chip: false,
            },
        );
        assert!((all.tile.y - single.tile.y - space::XS - size::CHIP_SM).abs() < 1e-3);
        assert_eq!(all.columns, single.columns);
    }

    /// The lift runs from a resting card's shadow to a floating one's, and
    /// never moves the card with reduced motion.
    #[test]
    fn lift_goes_from_raised_to_floating_and_reduced_motion_stays_put() {
        assert_eq!(lift_shadow(0.), Elevation::Raised.shadow());
        assert_eq!(lift_shadow(1.), Elevation::Floating.shadow());
        assert_eq!(lift_shadow(f32::NAN), Elevation::Floating.shadow());
        let half = lift_shadow(0.5);
        assert!(half.blur > Elevation::Raised.shadow().blur);
        assert!(half.blur < Elevation::Floating.shadow().blur);
        assert!(rise(1., Motion::REDUCED).abs() < f32::EPSILON);
        assert!(rise(0.5, Motion::REDUCED).abs() < f32::EPSILON);
        assert!((rise(1., Motion::FULL) - LIFT).abs() < f32::EPSILON);
        assert!(rise(0., Motion::FULL).abs() < f32::EPSILON);
    }

    /// A settled card asks for no frame, whatever the preference; a hosted
    /// cover on its way sweeps only with full motion.
    #[test]
    fn an_idle_card_asks_for_no_frame_and_loading_sweeps_only_with_full_motion() {
        fn repaint(motion: Motion, loading: bool) -> bool {
            let context = egui::Context::default();
            design::install(&context);
            let game = game(System::MegaDrive);
            let mut wants = false;
            for pass in 0..3_u8 {
                let input = egui::RawInput {
                    time: Some(f64::from(pass) / 60.),
                    ..egui::RawInput::default()
                };
                let mut output = context.run_ui(input, |ui| {
                    let tile = layout(400., TileSize::Medium, ALL_GAMES).tile;
                    let response = ui.allocate_response(tile, egui::Sense::click());
                    let state = TileState {
                        compatibility: Some(Compat::Playable),
                        selected: false,
                        cards: ALL_GAMES,
                        motion,
                    };
                    let art = media::CoverArt {
                        image: None,
                        loading,
                    };
                    paint_tile(ui, &response, &game, state, art);
                });
                output.textures_delta.clear();
                wants = output
                    .viewport_output
                    .values()
                    .any(|viewport| viewport.repaint_delay.is_zero());
            }
            wants
        }
        assert!(!repaint(Motion::FULL, false));
        assert!(!repaint(Motion::REDUCED, false));
        assert!(!repaint(Motion::REDUCED, true));
        assert!(repaint(Motion::FULL, true));
    }
}
