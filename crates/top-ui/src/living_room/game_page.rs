// SPDX-License-Identifier: MPL-2.0
//! A game's page (ADR-0024 §6.2) and its full-screen picture viewer.
//!
//! The page shows the game's cover, title and facts over its backdrop,
//! then its actions: Continue (only when the host found a latest save
//! state), Play, Favourite and Controllers. While the game runs in the
//! background, Resume replaces Continue and Play (UX-D3). Below them, one section at a
//! time: Save states, Soundtrack, Pictures and, while this game runs in the
//! background, Cheats. The section shown is the focused one, or the first
//! while the actions hold the focus; the others are named beside it.
use std::collections::HashMap;

use egui::{Align2, Color32, Id, Rect, TextureHandle, TextureId, pos2, vec2};
use top_i18n::t;

use super::{
    ItemKey, LivingRoomModel, PageAction, Screen, Shelf, ShelfKey, Target, TvFocus,
    home::{self, CARD, PICTURE},
    paint::{Tv, float, token},
};
use crate::{
    design::DARK,
    game_list::{GameId, GameList, SidebarSlot, Transport, TvPictures},
    pad::PadControl,
    shell::SlotNumber,
};

/// The page's cover height, in reference pixels.
const COVER: f32 = 220.;
/// The narrowest action button, in reference pixels.
const BUTTON: f32 = 240.;

/// What one game page pass draws from.
pub(super) struct Page<'a> {
    pub id: GameId,
    pub model: &'a LivingRoomModel<'a>,
    pub focus: &'a TvFocus,
    pub shelves: &'a [Shelf],
}

/// The page's shelves, empty sections left out.
pub(super) fn shelves(
    library: &GameList,
    model: &LivingRoomModel<'_>,
    id: GameId,
    visible: usize,
) -> Vec<Shelf> {
    let mut actions = Vec::with_capacity(4);
    if model.running == Some(id) {
        // The game waits in the background (UX-D3): Resume brings it back,
        // and nothing here starts it afresh by accident.
        actions.push(PageAction::Resume);
    } else {
        if library.latest_save(id).is_some() {
            actions.push(PageAction::Continue);
        }
        actions.push(PageAction::Play);
    }
    actions.extend([PageAction::Favourite, PageAction::Controllers]);
    let mut shelves = vec![Shelf {
        key: ShelfKey::Actions,
        visible: actions.len(),
        items: actions.into_iter().map(ItemKey::Action).collect(),
        vertical: false,
    }];
    let states: Vec<ItemKey> = library
        .tv_slots(id)
        .map(|slots| {
            slots
                .iter()
                .zip(1_u8..)
                .filter(|(slot, _)| slot.is_some())
                .filter_map(|(_, number)| SlotNumber::new(number))
                .map(ItemKey::Slot)
                .collect()
        })
        .unwrap_or_default();
    let tracks = library
        .tv_soundtrack(id)
        .map_or(0, |soundtrack| soundtrack.tracks.len());
    let pictures = library.tv_gallery(id).len();
    let cheats = if model.running == Some(id) {
        library.tv_cheats(id).len()
    } else {
        0
    };
    let sections = [
        (ShelfKey::States, states),
        (ShelfKey::Tracks, (0..tracks).map(ItemKey::Track).collect()),
        (
            ShelfKey::Pictures,
            (0..pictures).map(ItemKey::Picture).collect(),
        ),
        (ShelfKey::Cheats, (0..cheats).map(ItemKey::Cheat).collect()),
    ];
    shelves.extend(
        sections
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(key, items)| Shelf {
                key,
                items,
                vertical: false,
                visible,
            }),
    );
    shelves
}

/// Plays a soundtrack track, or pauses and resumes the one selected.
pub(super) fn play_track(library: &mut GameList, id: GameId, index: usize) {
    let under_way = library.tv_soundtrack(id).is_some_and(|soundtrack| {
        soundtrack.selected == index && (soundtrack.playing || soundtrack.paused)
    });
    library.tv_transport(
        id,
        if under_way {
            Transport::Toggle
        } else {
            Transport::Play(index)
        },
    );
}

fn action_label(action: PageAction, favourite: bool) -> String {
    match action {
        PageAction::Resume => t!("living-room-action-resume"),
        PageAction::Continue => t!("living-room-action-continue"),
        PageAction::Play => t!("living-room-action-play"),
        PageAction::Favourite if favourite => t!("living-room-action-unfavourite"),
        PageAction::Favourite => t!("living-room-action-favourite"),
        PageAction::Controllers => t!("living-room-action-controllers"),
    }
}

/// Draws a game page. Returns the pictures it wants and the item the
/// pointer clicked.
#[allow(clippy::too_many_lines)] // The page's header, actions and section, top to bottom.
pub(super) fn draw(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    page: &Page<'_>,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
) -> (TvPictures, Option<Target>) {
    let id = page.id;
    let mut pictures = TvPictures::default();
    let Some(game) = library.tv_game(id) else {
        return (pictures, None);
    };
    let (title, facts, favourite) = (game.title.clone(), home::facts(game), game.favourite);
    textures.retain(|(game, _), _| *game == id);
    home::backdrop(tv, library, id, 170);
    pictures.backdrop = Some(id);
    pictures.backdrop_height = tv.pixel_height(tv.screen.height());
    tv.top_bar("");

    let top = tv.safe.top() + tv.px(token::TARGET + token::GAP);
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let right = tv.safe.right() - tv.px(token::GUTTER);
    let cover = Rect::from_min_size(pos2(left, top), vec2(tv.px(COVER) * 0.75, tv.px(COVER)));
    let ctx = tv.ctx().clone();
    let cover_height = tv.pixel_height(cover.height());
    library.tv_paint_cover(&ctx, &tv.painter, cover, id, cover_height);
    pictures.covers.push(id);
    pictures.cover_height = cover_height;
    let text_left = cover.right() + tv.px(token::GAP);
    let heading = tv.lines(
        pos2(text_left, top),
        Align2::LEFT_TOP,
        &title,
        (token::HERO, true),
        DARK.strong,
        (right - text_left, 1),
    );
    let facts_rect = tv.text(
        pos2(text_left, heading.bottom() + tv.px(12.)),
        Align2::LEFT_TOP,
        &facts,
        (token::BODY, false),
        DARK.text,
        right - text_left,
    );
    let status = if page.model.launching == Some(id) {
        Some(match page.model.cloud_file {
            Some(file) => t!("living-room-downloading", file = file),
            None => t!("living-room-starting"),
        })
    } else if favourite {
        Some(t!("living-room-favourite-badge"))
    } else {
        None
    };
    if let Some(status) = status {
        tv.text(
            pos2(text_left, facts_rect.bottom() + tv.px(12.)),
            Align2::LEFT_TOP,
            &status,
            (token::CAPTION, true),
            DARK.accent_text,
            right - text_left,
        );
    }

    let actions_top = cover.bottom() + tv.px(token::GAP);
    let mut clicked = draw_actions(tv, page, favourite, pos2(left, actions_top));
    let sections: Vec<&Shelf> = page
        .shelves
        .iter()
        .filter(|shelf| shelf.key != ShelfKey::Actions)
        .collect();
    let focused_shelf = page.focus.target().map(|target| target.shelf);
    let current = sections
        .iter()
        .copied()
        .find(|shelf| Some(shelf.key) == focused_shelf)
        .or_else(|| sections.first().copied());
    if let Some(current) = current {
        let tabs_top = actions_top + tv.px(token::TARGET + token::GAP);
        let mut x = left;
        for shelf in &sections {
            let name = home::shelf_name(shelf.key);
            let shown = shelf.key == current.key;
            let rect = tv.text(
                pos2(x, tabs_top),
                Align2::LEFT_TOP,
                &name,
                (token::BODY, shown),
                if shown { DARK.strong } else { DARK.muted },
                right - x,
            );
            if shown {
                tv.painter.line_segment(
                    [
                        rect.left_bottom() + vec2(0., tv.px(6.)),
                        rect.right_bottom() + vec2(0., tv.px(6.)),
                    ],
                    egui::Stroke::new(tv.px(3.), DARK.accent),
                );
            }
            x = rect.right() + tv.px(token::GAP * 1.5);
        }
        let tiles_top = tabs_top + tv.px(token::BODY * 1.4 + 16.);
        let hit = draw_section(
            tv,
            library,
            page,
            current,
            (left, tiles_top),
            textures,
            &mut pictures,
        );
        clicked = clicked.or(hit);
    }
    let back = if page.model.launching.is_some() {
        t!("living-room-hint-cancel")
    } else {
        t!("living-room-hint-back")
    };
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, back),
    ]);
    (pictures, clicked)
}

fn draw_actions(
    tv: &mut Tv<'_>,
    page: &Page<'_>,
    favourite: bool,
    at: egui::Pos2,
) -> Option<Target> {
    let shelf = page.shelves.first()?;
    let mut x = at.x;
    let mut clicked = None;
    for (index, item) in shelf.items.iter().enumerate() {
        let ItemKey::Action(action) = *item else {
            continue;
        };
        let label = action_label(action, favourite);
        let width = (tv.measure(&label, (token::BODY, true)) + tv.px(2. * token::GUTTER))
            .max(tv.px(BUTTON));
        let target = Target {
            shelf: ShelfKey::Actions,
            item: *item,
        };
        let rect = Rect::from_min_size(pos2(x, at.y), vec2(width, tv.px(token::TARGET)));
        let drawn = tv.button(
            Id::unique(("living room", Screen::Game(page.id), target)),
            &label,
            rect,
            index == 0,
            page.focus.target() == Some(target),
        );
        if drawn.clicked {
            clicked = Some(target);
        }
        x += width + tv.px(token::GAP);
    }
    clicked
}

/// A save slot's save time and thumbnail texture.
type SlotView = Option<(Option<String>, Option<(TextureId, egui::Vec2)>)>;

/// Draws the shown section's tiles from `(left, top)`.
#[allow(clippy::too_many_lines)] // One tile per item kind, drawn in one place.
fn draw_section(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    page: &Page<'_>,
    shelf: &Shelf,
    (left, top): (f32, f32),
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
    pictures: &mut TvPictures,
) -> Option<Target> {
    let id = page.id;
    let ctx = tv.ctx().clone();
    let tile = vec2(tv.px(CARD), tv.px(PICTURE));
    let start = page.focus.start(shelf.key);
    if shelf.key == ShelfKey::Pictures {
        pictures.gallery = Some(id);
        pictures.gallery_height = tv.pixel_height(tile.y);
    }
    let gallery = library.tv_gallery(id);
    let slots: Vec<SlotView> = library
        .tv_slots(id)
        .map(|slots| {
            slots
                .iter()
                .zip(1_u8..)
                .map(|(slot, number)| {
                    let slot = slot.as_ref()?;
                    let texture = SlotNumber::new(number)
                        .and_then(|number| slot_texture(&ctx, textures, (id, number), slot));
                    Some((slot.saved.clone(), texture))
                })
                .collect()
        })
        .unwrap_or_default();
    let soundtrack = library.tv_soundtrack(id).cloned();
    let cheats = library.tv_cheats(id);
    let mut clicked = None;
    for (column, item) in shelf
        .items
        .iter()
        .enumerate()
        .skip(start)
        .take(shelf.visible)
    {
        let x = left + float(column - start) * (tile.x + tv.px(token::GAP));
        let target = Target {
            shelf: shelf.key,
            item: *item,
        };
        let focused = page.focus.target() == Some(target);
        let (label, state) = match *item {
            ItemKey::Slot(slot) => (
                t!("living-room-slot", number = slot.get()),
                slots
                    .get(slot.index())
                    .and_then(|slot| slot.as_ref()?.0.clone()),
            ),
            ItemKey::Track(index) => {
                let soundtrack = soundtrack.as_ref();
                let name = soundtrack
                    .map(|soundtrack| soundtrack.track_title(index))
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| t!("living-room-track", number = index + 1));
                let state = soundtrack
                    .filter(|soundtrack| soundtrack.selected == index)
                    .and_then(|soundtrack| {
                        if soundtrack.playing {
                            Some(t!("living-room-track-playing"))
                        } else if soundtrack.paused {
                            Some(t!("living-room-track-paused"))
                        } else {
                            None
                        }
                    });
                (name, state)
            }
            ItemKey::Picture(index) => (
                gallery
                    .get(index)
                    .map(|slot| slot.caption())
                    .unwrap_or_default(),
                None,
            ),
            ItemKey::Cheat(index) => {
                let on = page.model.cheats.get(index) == Some(&true);
                (
                    cheats.get(index).cloned().unwrap_or_default(),
                    Some(if on {
                        t!("living-room-cheat-on")
                    } else {
                        t!("living-room-cheat-off")
                    }),
                )
            }
            ItemKey::Game(_)
            | ItemKey::Action(_)
            | ItemKey::Choice(_)
            | ItemKey::Quick(_)
            | ItemKey::Player(_)
            | ItemKey::Display(_) => continue,
        };
        let drawn = tv.target(
            Id::unique(("living room", Screen::Game(id), target)),
            &label,
            state.as_deref(),
            Rect::from_min_size(pos2(x, top), tile),
            focused,
        );
        tv.painter
            .rect_filled(drawn.rect, token::RADIUS, DARK.panel);
        match *item {
            ItemKey::Slot(slot) => {
                if let Some(Some((_, Some((texture, size))))) = slots.get(slot.index()) {
                    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                    tv.painter.image(
                        *texture,
                        home::fit_inside(*size, drawn.rect),
                        uv,
                        Color32::WHITE,
                    );
                }
            }
            ItemKey::Picture(index) => {
                let height = pictures.gallery_height;
                library.tv_paint_gallery(&ctx, &tv.painter, drawn.rect, (id, index), height);
            }
            _ => {
                if let Some(state) = &state {
                    tv.text(
                        drawn.rect.center(),
                        Align2::CENTER_CENTER,
                        state,
                        (token::BODY, true),
                        if focused { DARK.strong } else { DARK.text },
                        drawn.rect.width() - tv.px(token::GUTTER),
                    );
                }
            }
        }
        let caption = match (&state, *item) {
            (Some(saved), ItemKey::Slot(_)) => format!("{label} · {saved}"),
            _ => label.clone(),
        };
        tv.text(
            pos2(x, drawn.rect.bottom() + tv.px(8.)),
            Align2::LEFT_TOP,
            &caption,
            (token::CAPTION, focused),
            if focused { DARK.strong } else { DARK.text },
            tile.x,
        );
        if focused {
            tv.ring(drawn.rect);
        }
        if drawn.clicked {
            clicked = Some(target);
        }
    }
    clicked
}

/// The texture of a save slot's thumbnail, uploaded again when the slot
/// was saved since.
fn slot_texture(
    ctx: &egui::Context,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
    key: (GameId, SlotNumber),
    info: &SidebarSlot,
) -> Option<(TextureId, egui::Vec2)> {
    if info.image.size[0] == 0 || info.image.size[1] == 0 {
        return None;
    }
    let fresh = textures
        .get(&key)
        .is_some_and(|(saved, _)| *saved == info.saved);
    if !fresh {
        let texture = ctx.load_texture(
            format!("living room slot {} {}", key.0.0, key.1.get()),
            info.image.clone(),
            egui::TextureOptions::LINEAR,
        );
        textures.insert(key, (info.saved.clone(), texture));
    }
    textures
        .get(&key)
        .map(|(_, texture)| (texture.id(), texture.size_vec2()))
}

/// Draws the full-screen viewer of the focused picture.
pub(super) fn viewer(
    tv: &mut Tv<'_>,
    library: &mut GameList,
    focus: &TvFocus,
    id: GameId,
) -> (TvPictures, Option<Target>) {
    let mut pictures = TvPictures::default();
    tv.painter.rect_filled(tv.screen, 0, Color32::BLACK);
    let index = match focus.target() {
        Some(Target {
            item: ItemKey::Picture(index),
            ..
        }) => index,
        _ => 0,
    };
    let gallery = library.tv_gallery(id);
    let caption = gallery
        .get(index)
        .map(|slot| slot.caption())
        .unwrap_or_default();
    let position = t!(
        "living-room-picture-position",
        index = index + 1,
        count = gallery.len()
    );
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let right = tv.safe.right() - tv.px(token::GUTTER);
    let top = tv.safe.top() + tv.px(token::GUTTER);
    let heading = tv.text(
        pos2(left, top),
        Align2::LEFT_TOP,
        &caption,
        (token::BODY, true),
        DARK.strong,
        (right - left) * 0.7,
    );
    tv.text(
        pos2(right, top),
        Align2::RIGHT_TOP,
        &position,
        (token::CAPTION, false),
        DARK.muted,
        (right - left) * 0.3,
    );
    let area = Rect::from_min_max(
        pos2(left, heading.bottom() + tv.px(token::GAP)),
        pos2(right, tv.hint_top()),
    )
    .shrink(tv.px(token::GROW_MAX));
    let target = Target {
        shelf: ShelfKey::Pictures,
        item: ItemKey::Picture(index),
    };
    tv.target(
        Id::unique(("living room", Screen::Viewer(id), target)),
        &caption,
        Some(&position),
        area,
        true,
    );
    let height = tv.pixel_height(area.height());
    let ctx = tv.ctx().clone();
    library.tv_paint_gallery(&ctx, &tv.painter, area, (id, index), height);
    pictures.viewer = Some((id, index));
    pictures.viewer_height = height;
    tv.hint_bar(&[
        (PadControl::DPad, t!("living-room-hint-browse")),
        (PadControl::East, t!("living-room-hint-back")),
    ]);
    (pictures, None)
}
