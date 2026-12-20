// SPDX-License-Identifier: MPL-2.0
//! The Continue playing shelf (UX-C2 #1046, plan r3 §5.1): at the top of
//! All Games, the last three to five games played, each with the
//! thumbnail of its latest save state.
//!
//! The host answers the thumbnails with the bounded multi-game query of
//! UX-C0 (`top_ui::save_thumbnails`, `request_recent_saves` in the app):
//! the list publishes the games it wants ([`candidates`]) and receives one
//! [`LatestSave`](crate::save_thumbnails::LatestSave) per game that has
//! one. A game with no readable state shows its cover instead.
//!
//! The shelf shows only in the Grid, on All Games, with no search text or
//! filter: a narrowed list is about something else. Activating a card
//! launches the game, as a double click on its grid card does; resuming
//! the state itself is the living room's Continue (UX-D2).
use std::cmp::Reverse;

use egui::{
    Rect, Response, Role, Sense, StrokeKind, TextureId, Ui, Vec2, WidgetInfo, pos2,
    text::LayoutJob, vec2,
};
use top_i18n::t;

use super::{Game, GameId, cover::BoxAspect, grid, media};
use crate::{
    design::{self, DARK, radius, space, text},
    motion::Motion,
};

/// The most games the shelf shows.
pub(super) const MAX: usize = 5;
/// The fewest card slots a row is laid out for: a narrow shelf still makes
/// room for three, and one or two played games keep that card size.
pub(super) const MIN: usize = 3;
/// A card's width when the shelf has room to spare, before it is cut to
/// fit and at most [`WIDEST`].
const PREFERRED: f32 = 168.;
const WIDEST: f32 = 220.;
/// Save thumbnails are a game's picture: 4:3.
const PICTURE_ASPECT: f32 = 4. / 3.;
/// Under the picture: the title, then when it was saved.
const CAPTION: f32 = space::SM + 18. + 16.;

/// The games the shelf would show, most recently played first, each with
/// when it was played: played games of the library itself (not the
/// recent-only XBAND entries, which All Games does not list) whose file is
/// there. Ties go to the lower ID, so the order is the same on every pass.
pub(super) fn candidates<'a>(games: impl Iterator<Item = &'a Game>) -> Vec<(GameId, i64)> {
    let mut played: Vec<_> = games
        .filter(|game| !game.details.recent_only && !game.details.missing)
        .filter_map(|game| Some((game.id, game.last_played.as_ref()?.unix_seconds)))
        .collect();
    played.sort_unstable_by_key(|&(id, seconds)| (Reverse(seconds), id));
    played.truncate(MAX);
    played
}

/// Where the shelf's cards go in a row `width` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ShelfLayout {
    /// Cards shown: as many as fit, from [`MIN`] up to [`MAX`], and no
    /// more than the games played.
    pub count: usize,
    pub card: Vec2,
    pub gap: f32,
}

/// The shelf's layout for `games` played games in a row `width` wide, or
/// `None` when it has nothing to show.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn layout(width: f32, games: usize) -> Option<ShelfLayout> {
    if games == 0 || width.is_nan() || width <= 0. {
        return None;
    }
    let gap = grid::GAP;
    let fit = (((width + gap) / (PREFERRED + gap)).max(0.) as usize).clamp(MIN, MAX);
    let card = ((width - (fit - 1) as f32 * gap) / fit as f32).clamp(1., WIDEST);
    Some(ShelfLayout {
        count: fit.min(games),
        card: vec2(card, card / PICTURE_ASPECT + CAPTION),
        gap,
    })
}

/// One card's content.
pub(super) struct Card<'a> {
    pub game: &'a Game,
    /// The latest save state's thumbnail texture and its size.
    pub thumbnail: Option<(TextureId, Vec2)>,
    /// When that state was saved, as the host formats it.
    pub saved: Option<&'a str>,
    /// The game's hosted cover, shown when there is no state.
    pub cover: Option<media::Asset>,
    /// The host is loading this game.
    pub launching: bool,
}

/// Draws the heading and the cards; returns the game whose card was
/// activated.
#[allow(clippy::cast_precision_loss)] // At most five cards.
pub(super) fn draw(
    ui: &mut Ui,
    cards: &[Card<'_>],
    layout: ShelfLayout,
    motion: Motion,
) -> Option<GameId> {
    let shelf_id = ui.make_persistent_id("continue playing shelf");
    ui.label(text::section(t!("library-continue-playing")));
    ui.add_space(space::XS);
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), layout.card.y), Sense::hover());
    let mut activated = None;
    for (index, card) in cards.iter().take(layout.count).enumerate() {
        let rect = Rect::from_min_size(
            pos2(
                row.left() + index as f32 * (layout.card.x + layout.gap),
                row.top(),
            ),
            layout.card,
        );
        let id = shelf_id.with(card.game.id);
        let response = ui.interact(rect, id, Sense::click());
        if response.clicked() {
            activated = Some(card.game.id);
        }
        let name = t!("library-continue-card", title = card.game.title.as_str());
        let caption = card.saved.map_or_else(
            || t!("library-continue-no-save"),
            |time| t!("library-continue-saved", time = time),
        );
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name.as_str()));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(caption.as_str());
        });
        if ui.is_rect_visible(rect) {
            paint_card(ui, &response, card, &caption, motion);
        }
        if card.launching {
            super::draw_launching(ui, &response, &card.game.title);
        }
    }
    activated
}

fn paint_card(ui: &Ui, response: &Response, card: &Card<'_>, caption: &str, motion: Motion) {
    let rect = response.rect;
    let painter = ui
        .painter()
        .with_clip_rect(rect.expand(grid::GAP / 2.).intersect(ui.clip_rect()));
    let t = grid::lift(ui, response, motion);
    let picture = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() / PICTURE_ASPECT))
        .translate(vec2(0., -grid::rise(t, motion)));
    painter.add(grid::lift_shadow(t).as_shape(picture, radius::MD));
    if let Some((texture, size)) = card.thumbnail {
        media::paint_fill(&painter, picture, texture, size, egui::Color32::WHITE);
    } else {
        // No state yet: the cover, standing in the middle at its box shape.
        painter.rect_filled(picture, radius::MD, DARK.sunken);
        let height = (picture.height() - 2. * space::MD).max(0.);
        let ratio = BoxAspect::of(card.game.catalogue_system).ratio();
        let art = Rect::from_center_size(picture.center(), vec2(height * ratio, height));
        media::paint_cover(&painter, art, card.game, card.cover);
    }
    painter.rect_stroke(picture, radius::MD, design::hairline(), StrokeKind::Inside);

    let width = rect.width();
    let mut title = LayoutJob::simple(
        card.game.title.clone(),
        text::semibold(text::BASE),
        DARK.text,
        width,
    );
    title.wrap.max_rows = 1;
    let title = painter.layout_job(title);
    let top = rect.top() + rect.width() / PICTURE_ASPECT + space::SM;
    let below = top + title.size().y;
    painter.galley(pos2(rect.left(), top), title, DARK.text);
    let mut when = LayoutJob::simple(
        caption.to_owned(),
        text::regular(text::SM),
        DARK.muted,
        width,
    );
    when.wrap.max_rows = 1;
    painter.galley(
        pos2(rect.left(), below),
        painter.layout_job(when),
        DARK.muted,
    );
    design::focus_ring_at_if(ui, response, rect.expand(space::XXS), radius::LG);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_list::{CartridgeDetails, LastPlayed, System};

    fn game(id: u64, played: Option<i64>) -> Game {
        Game {
            id: GameId(id),
            title: format!("Game {id}"),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some("Mega Drive".into()),
            catalogue_system: System::MegaDrive,
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: played.map(|unix_seconds| LastPlayed {
                unix_seconds,
                label: String::new(),
            }),
        }
    }

    #[test]
    fn candidates_are_the_last_played_most_recent_first_and_capped() {
        let mut games: Vec<_> = (0..9)
            .map(|id| game(id, Some(100 + 10 * i64::try_from(id).unwrap())))
            .collect();
        games.push(game(20, None));
        // A tie keeps the lower ID first.
        games.push(game(21, Some(180)));
        let mut xband = game(22, Some(10_000));
        xband.details.recent_only = true;
        games.push(xband);
        let mut missing = game(23, Some(10_000));
        missing.details.missing = true;
        games.push(missing);
        let shelf = candidates(games.iter());
        assert_eq!(shelf.len(), MAX);
        assert_eq!(
            shelf.iter().map(|(id, _)| id.0).collect::<Vec<_>>(),
            [8, 21, 7, 6, 5]
        );
        // The order does not depend on the order the games came in.
        assert_eq!(candidates(games.iter().rev()), shelf);
    }

    #[test]
    fn nothing_played_is_an_empty_shelf() {
        let games: Vec<_> = (0..4).map(|id| game(id, None)).collect();
        assert!(candidates(games.iter()).is_empty());
        assert_eq!(layout(900., 0), None);
        assert_eq!(layout(0., 3), None);
        assert_eq!(layout(f32::NAN, 3), None);
    }

    /// Three to five cards: as many as fit, never fewer slots than three,
    /// never more cards than games played.
    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn layout_shows_three_to_five_cards() {
        for width in (200..=2400).step_by(10) {
            let width = width as f32;
            let full = layout(width, 12).unwrap();
            assert!((MIN..=MAX).contains(&full.count), "{width}: {}", full.count);
            let row = full.count as f32 * full.card.x + (full.count - 1) as f32 * full.gap;
            assert!(row <= width + 1e-3, "{width}: row {row}");
            assert!(full.card.x <= WIDEST);
            for games in 1..MIN {
                let few = layout(width, games).unwrap();
                assert_eq!(few.count, games);
                assert!((few.card.x - full.card.x).abs() < 1e-3 || full.count > MIN);
            }
        }
        assert_eq!(layout(400., 12).unwrap().count, MIN);
        assert_eq!(layout(1400., 12).unwrap().count, MAX);
    }
}
