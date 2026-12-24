// SPDX-License-Identifier: MPL-2.0
//! Home (ADR-0024 §6.1): the focused game's hero over its backdrop, the
//! focused shelf below it and the name of the next shelf.
//!
//! Shelves, empty ones hidden: Continue playing (the library's Continue
//! playing query, latest first, games with a save state only), one per
//! console in the canonical order (`System::ROWS`, titles A to Z), Recently
//! added (newest [`RECENT`] by `date_added`) and Favourites (titles A to Z).
use std::cmp::Reverse;

use egui::{Align2, Color32, Id, Rect, Vec2, pos2, vec2};
use top_i18n::t;

use super::{
    ItemKey, Screen, Shelf, ShelfKey, Target, TvFocus,
    paint::{Tv, float, token},
};
use crate::{
    design::DARK,
    game_list::{Game, GameId, GameList, System, TvPictures, system_gradient},
    pad::PadControl,
};

/// A card's width, in reference pixels.
pub(super) const CARD: f32 = 300.;
/// A card's picture height (4:3), in reference pixels.
pub(super) const PICTURE: f32 = 225.;
/// How many games Recently added lists.
pub(super) const RECENT: usize = 20;
/// The hero cover's height, in reference pixels.
const HERO_COVER: f32 = 300.;
/// A shelf: its heading, its cards and their captions.
const SHELF_HEIGHT: f32 = 60. + PICTURE + 8. + 44.;

/// Home's shelves, empty ones left out.
pub(super) fn shelves(library: &GameList, visible: usize) -> Vec<Shelf> {
    let games: Vec<&Game> = library.tv_games().collect();
    let mut shelves = Vec::new();
    let mut add = |key: ShelfKey, games: Vec<GameId>| {
        if !games.is_empty() {
            shelves.push(Shelf {
                key,
                items: games.into_iter().map(ItemKey::Game).collect(),
                vertical: false,
                visible,
            });
        }
    };
    add(
        ShelfKey::Continue,
        library
            .continue_playing()
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| {
                library.latest_save(*id).is_some()
                    && library
                        .tv_game(*id)
                        .is_some_and(|game| !game.details.missing)
            })
            .collect(),
    );
    for system in System::ROWS
        .iter()
        .copied()
        .filter(|system| *system != System::All)
    {
        add(
            ShelfKey::System(system),
            by_title(
                games
                    .iter()
                    .copied()
                    .filter(|game| game.catalogue_system == system),
            ),
        );
    }
    let mut recent: Vec<&Game> = games
        .iter()
        .copied()
        .filter(|game| game.date_added.is_some())
        .collect();
    recent.sort_by_cached_key(|game| (Reverse(game.date_added), title_key(game), game.id));
    add(
        ShelfKey::RecentlyAdded,
        recent
            .into_iter()
            .take(RECENT)
            .map(|game| game.id)
            .collect(),
    );
    add(
        ShelfKey::Favourites,
        by_title(games.iter().copied().filter(|game| game.favourite)),
    );
    shelves
}

fn title_key(game: &Game) -> String {
    game.title.to_lowercase()
}

fn by_title<'a>(games: impl Iterator<Item = &'a Game>) -> Vec<GameId> {
    let mut games: Vec<&Game> = games.collect();
    games.sort_by_cached_key(|game| (title_key(game), game.id));
    games.into_iter().map(|game| game.id).collect()
}

/// A shelf's heading.
pub(super) fn shelf_name(key: ShelfKey) -> String {
    match key {
        ShelfKey::Continue => t!("living-room-shelf-continue"),
        ShelfKey::System(system) => system.info().label.to_owned(),
        ShelfKey::RecentlyAdded => t!("living-room-shelf-recent"),
        ShelfKey::Favourites => t!("living-room-shelf-favourites"),
        ShelfKey::States => t!("living-room-section-states"),
        ShelfKey::Tracks => t!("living-room-section-soundtrack"),
        ShelfKey::Pictures => t!("living-room-section-pictures"),
        ShelfKey::Cheats => t!("living-room-section-cheats"),
        ShelfKey::Actions
        | ShelfKey::Choices
        | ShelfKey::Menu
        | ShelfKey::Assign
        | ShelfKey::Swap
        | ShelfKey::Options
        | ShelfKey::Pages
        | ShelfKey::Rows
        | ShelfKey::Players
        | ShelfKey::Keys(_)
        | ShelfKey::Results => String::new(),
    }
}

/// The facts line under a title: console, year and region, as known.
pub(super) fn facts(game: &Game) -> String {
    let system = game
        .system
        .clone()
        .unwrap_or_else(|| game.catalogue_system.info().label.to_owned());
    let year = game.details.year.map(|year| year.to_string());
    let region = game.region.clone().filter(|region| !region.is_empty());
    std::iter::once(system)
        .chain(year)
        .chain(region)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Fills the screen with the game's backdrop, or its console's gradient,
/// darkened so text stays readable.
pub(super) fn backdrop(tv: &Tv<'_>, library: &mut GameList, game: GameId, shade: u8) {
    let height = tv.pixel_height(tv.screen.height());
    let ctx = tv.ctx().clone();
    if !library.tv_paint_backdrop(&ctx, &tv.painter, tv.screen, game, height)
        && let Some(game) = library.tv_game(game)
    {
        system_gradient(&tv.painter, tv.screen, game);
    }
    tv.painter
        .rect_filled(tv.screen, 0, Color32::from_black_alpha(shade));
}

/// `size` scaled to fit inside `into`, centred.
pub(super) fn fit_inside(size: Vec2, into: Rect) -> Rect {
    if size.x <= 0. || size.y <= 0. {
        return into;
    }
    let scale = (into.width() / size.x).min(into.height() / size.y);
    Rect::from_center_size(into.center(), size * scale)
}

/// Draws Home. Returns the pictures it wants and the card the pointer
/// clicked. `running` says a game waits in the background, which Guide
/// brings back (UX-D3).
pub(super) fn draw(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    focus: &TvFocus,
    shelves: &[Shelf],
    running: bool,
) -> (TvPictures, Option<Target>) {
    let mut pictures = TvPictures::default();
    let focused = focus.target();
    let hero = focused.and_then(|target| match target.item {
        ItemKey::Game(id) => Some(id),
        _ => None,
    });
    let Some(hero) = hero.filter(|id| library.tv_game(*id).is_some()) else {
        tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
        tv.top_bar(&t!("living-room-home"));
        let width = tv.safe.width() - tv.px(2. * token::GUTTER);
        tv.lines(
            tv.safe.center(),
            Align2::CENTER_CENTER,
            &t!("living-room-empty"),
            (token::BODY, false),
            DARK.text,
            (width, 3),
        );
        hints(tv, running);
        return (pictures, None);
    };
    backdrop(tv, library, hero, 150);
    pictures.backdrop = Some(hero);
    pictures.backdrop_height = tv.pixel_height(tv.screen.height());
    tv.top_bar(&t!("living-room-home"));
    let shelf_index = focused
        .and_then(|target| shelves.iter().position(|shelf| shelf.key == target.shelf))
        .unwrap_or(0);
    let next_top = tv.hint_top() - tv.px(token::CAPTION * 1.5);
    let shelf_top = next_top - tv.px(SHELF_HEIGHT + token::GAP / 2.);
    draw_hero(tv, library, hero, shelf_top, &mut pictures);
    let mut clicked = None;
    if let Some(shelf) = shelves.get(shelf_index) {
        clicked = draw_shelf(tv, library, focus, shelf, shelf_top, &mut pictures);
    }
    if let Some(next) = shelves.get(shelf_index + 1) {
        tv.text(
            pos2(tv.safe.left() + tv.px(token::GUTTER), next_top),
            Align2::LEFT_TOP,
            &t!("living-room-next-shelf", shelf = shelf_name(next.key)),
            (token::CAPTION, false),
            DARK.muted,
            tv.safe.width() - tv.px(2. * token::GUTTER),
        );
    }
    hints(tv, running);
    (pictures, clicked)
}

fn hints(tv: &mut Tv<'_>, running: bool) {
    let mut hints = Vec::with_capacity(5);
    if running {
        hints.push((PadControl::Guide, t!("living-room-hint-return")));
    }
    hints.extend([
        (PadControl::South, t!("living-room-hint-open")),
        (PadControl::RightShoulder, t!("living-room-hint-consoles")),
        (PadControl::North, t!("living-room-hint-search")),
        (PadControl::Start, t!("living-room-hint-menu")),
    ]);
    tv.hint_bar(&hints);
}

fn draw_hero(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    hero: GameId,
    bottom: f32,
    pictures: &mut TvPictures,
) {
    let Some(game) = library.tv_game(hero).cloned() else {
        return;
    };
    let top = tv.safe.top() + tv.px(token::TARGET + token::GAP);
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let cover_height = tv
        .px(HERO_COVER)
        .min(bottom - top - tv.px(token::GAP))
        .max(0.);
    let cover = Rect::from_min_size(pos2(left, top), vec2(cover_height * 0.75, cover_height));
    let ctx = tv.ctx().clone();
    let height = tv.pixel_height(cover.height());
    library.tv_paint_cover(&ctx, &tv.painter, cover, hero, height);
    pictures.covers.push(hero);
    let text_left = cover.right() + tv.px(token::GAP);
    let width = tv.safe.right() - tv.px(token::GUTTER) - text_left;
    let title = tv.lines(
        pos2(text_left, top),
        Align2::LEFT_TOP,
        &game.title,
        (token::HERO, true),
        DARK.strong,
        (width, 2),
    );
    let facts_rect = tv.text(
        pos2(text_left, title.bottom() + tv.px(12.)),
        Align2::LEFT_TOP,
        &facts(&game),
        (token::BODY, false),
        DARK.text,
        width,
    );
    if game.favourite {
        tv.text(
            pos2(text_left, facts_rect.bottom() + tv.px(12.)),
            Align2::LEFT_TOP,
            &t!("living-room-favourite-badge"),
            (token::CAPTION, true),
            DARK.accent_text,
            width,
        );
    }
}

/// Draws one shelf of game cards from `top`. Returns the clicked card.
fn draw_shelf(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    focus: &TvFocus,
    shelf: &Shelf,
    top: f32,
    pictures: &mut TvPictures,
) -> Option<Target> {
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let width = tv.safe.width() - tv.px(2. * token::GUTTER);
    tv.text(
        pos2(left, top),
        Align2::LEFT_TOP,
        &shelf_name(shelf.key),
        (token::TITLE, true),
        DARK.strong,
        width,
    );
    let start = focus.start(shelf.key);
    let card = vec2(tv.px(CARD), tv.px(PICTURE));
    let y = top + tv.px(60.);
    pictures.cover_height = tv.pixel_height(card.y);
    // The neighbours just off screen are asked for too, so a step reveals
    // a cover already on its way.
    let first = start.saturating_sub(1);
    let wanted = shelf.items.iter().skip(first).take(shelf.visible + 2);
    pictures.covers.extend(wanted.filter_map(|item| match item {
        ItemKey::Game(id) => Some(*id),
        _ => None,
    }));
    let ctx = tv.ctx().clone();
    let mut clicked = None;
    for (column, item) in shelf
        .items
        .iter()
        .enumerate()
        .skip(start)
        .take(shelf.visible)
    {
        let ItemKey::Game(id) = *item else {
            continue;
        };
        let Some(game) = library.tv_game(id).cloned() else {
            continue;
        };
        let x = left + float(column - start) * (card.x + tv.px(token::GAP));
        let target = Target {
            shelf: shelf.key,
            item: *item,
        };
        let is_focused = focus.target() == Some(target);
        let thumbnail = if shelf.key == ShelfKey::Continue {
            library.tv_save_thumbnail(&ctx, id)
        } else {
            None
        };
        let mut description = facts(&game);
        if let Some((_, _, Some(saved))) = &thumbnail {
            description = format!("{description} · {saved}");
        }
        let drawn = tv.target(
            Id::unique(("living room", Screen::Home, target)),
            &game.title,
            Some(&description),
            Rect::from_min_size(pos2(x, y), card),
            is_focused,
        );
        tv.painter
            .rect_filled(drawn.rect, token::RADIUS, DARK.panel);
        if let Some((texture, size, _)) = thumbnail {
            let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            tv.painter
                .image(texture, fit_inside(size, drawn.rect), uv, Color32::WHITE);
        } else {
            library.tv_paint_cover(&ctx, &tv.painter, drawn.rect, id, pictures.cover_height);
        }
        tv.text(
            pos2(x, drawn.rect.bottom() + tv.px(8.)),
            Align2::LEFT_TOP,
            &game.title,
            (token::CAPTION, is_focused),
            if is_focused { DARK.strong } else { DARK.text },
            card.x,
        );
        if is_focused {
            tv.ring(drawn.rect);
        }
        if drawn.clicked {
            clicked = Some(target);
        }
    }
    clicked
}
