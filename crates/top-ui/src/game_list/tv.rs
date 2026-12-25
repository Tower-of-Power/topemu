// SPDX-License-Identifier: MPL-2.0
//! The library model as the living room reads it (UX-D2, ADR-0024 §2.1).
//!
//! The living room draws its own screens but shares the library's
//! catalogue, its picture pipeline (one plan, the same four uploads per
//! pass), the Continue playing query's save thumbnails, and the per-game
//! soundtrack and save-slot requests the host already answers for the
//! desktop's details. Nothing here is a second cache: every accessor reads
//! the [`GameList`] the desktop draws from.
use egui::{Color32, Context, Painter, Rect, TextureId, Vec2};

use super::{
    Game, GameId, GameList, MediaEffect, MediaGame, MediaKey, MediaPlan, MediaSlot, SidebarData,
    SidebarSlot, Soundtrack, SoundtrackCommand, Transport, media, system_color,
};
use crate::save_thumbnails::LatestSave;

/// The pictures one living-room pass shows, so the plan asks the host for
/// exactly those. Heights are in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TvPictures {
    /// Covers of the shelf cards drawn now, then of their neighbours.
    pub covers: Vec<GameId>,
    pub cover_height: u16,
    /// The hero's blurred backdrop.
    pub backdrop: Option<GameId>,
    pub backdrop_height: u16,
    /// The game page's filmstrip.
    pub gallery: Option<GameId>,
    pub gallery_height: u16,
    /// The full-screen viewer's picture: the game and its index in
    /// [`GameList::tv_gallery`].
    pub viewer: Option<(GameId, usize)>,
    pub viewer_height: u16,
}

impl GameList {
    /// Starts a living-room pass: uploads the pictures that arrived,
    /// clears the requests of the last pass and rebuilds the rows, so
    /// [`continue_playing`](Self::continue_playing) follows the catalogue
    /// while the desktop list is not drawn.
    pub(crate) fn tv_begin(&mut self, ctx: &Context) {
        self.pictures.prepare(ctx);
        self.begin_soundtrack_frame();
        self.details_request = None;
        self.shelf_shown.clear();
        self.refresh();
    }

    /// Every game of the library itself, in no particular order: not the
    /// recent-only XBAND entries, nor files that are gone.
    pub(crate) fn tv_games(&self) -> impl Iterator<Item = &Game> + '_ {
        self.entries
            .values()
            .map(|entry| &entry.game)
            .filter(|game| !game.details.recent_only && !game.details.missing)
    }

    /// Those of [`Self::tv_games`] that have `text`, in lower case, in the
    /// title or in another of their names.
    pub(crate) fn tv_titled<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a Game> + 'a {
        self.entries
            .values()
            .filter(move |entry| entry.title_contains(text))
            .map(|entry| &entry.game)
            .filter(|game| !game.details.recent_only && !game.details.missing)
    }

    /// One listed game, whatever its state.
    #[must_use]
    pub fn tv_game(&self, id: GameId) -> Option<&Game> {
        self.entries.get(&id).map(|entry| &entry.game)
    }

    /// Moves whenever what Home's shelves are built from changes (UX-D5):
    /// the living room keeps its shelves until it does.
    #[must_use]
    pub(crate) fn tv_revision(&self) -> u64 {
        self.tv_revision
    }

    /// The game selected in the desktop list, if any: the living room
    /// opens on it (UX-D5, ADR-0024 §10).
    #[must_use]
    pub fn selection(&self) -> Option<GameId> {
        self.selected_game()
    }

    /// Selects a game listed under the current filters and reveals it on
    /// its next pass, as the living room hands the selection back (UX-D5).
    /// A game the filters hide keeps the current selection, as
    /// [`Self::selection`] would not report it.
    pub fn select(&mut self, id: GameId) {
        if self.rows.contains(&id) {
            self.focus.request(id);
        }
    }

    /// The latest save state the host found for a game of the Continue
    /// playing shelf, if it has one.
    #[must_use]
    pub fn latest_save(&self, id: GameId) -> Option<&LatestSave> {
        self.recent_saves.get(&id)
    }

    /// Asks for this pass's pictures. Replaces the desktop's plan while the
    /// living room is in front; the desktop list plans again when it draws.
    pub(crate) fn tv_plan(&mut self, wanted: &TvPictures) {
        let mut plan = MediaPlan::default();
        if let Some(id) = wanted.backdrop
            && let Some(entry) = self.entries.get(&id)
            && let Some(game) = MediaGame::from_game(&entry.game)
        {
            plan.pin(game);
            let choice = self.backdrops.get(&game).copied().unwrap_or_default();
            if let Some(key) = entry.backdrop(&self.database, game, choice, wanted.backdrop_height)
            {
                plan.add(key, true);
            }
        }
        if let Some((id, index)) = wanted.viewer
            && let Some(key) = self.gallery_key(id, index, wanted.viewer_height)
        {
            plan.add(key, true);
        }
        if let Some(id) = wanted.gallery {
            for index in 0..self.tv_gallery(id).len() {
                if let Some(key) = self.gallery_key(id, index, wanted.gallery_height) {
                    plan.add(key, true);
                }
            }
        }
        plan.sidebar_pictures = plan.requests.len();
        for id in &wanted.covers {
            if let Some(entry) = self.entries.get(id) {
                if let Some(game) = MediaGame::from_game(&entry.game) {
                    plan.pin(game);
                }
                if let Some(key) = entry.cover(&self.database, wanted.cover_height) {
                    plan.add(key, true);
                }
            }
        }
        self.pictures.set_plan(plan);
    }

    /// Paints a game's cover over `rect`: its hosted front once it has
    /// arrived, the generated cover until then.
    pub(crate) fn tv_paint_cover(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        id: GameId,
        height: u16,
    ) {
        let Some(entry) = self.entries.get(&id) else {
            return;
        };
        let art = entry
            .cover(&self.database, height)
            .and_then(|key| self.pictures.get(ctx, &key));
        media::paint_cover(painter, rect, &entry.game, art);
    }

    /// Paints the game's chosen backdrop over the whole of `rect`, cropped
    /// to fit. Returns `false`, painting nothing, while it has none.
    pub(crate) fn tv_paint_backdrop(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        id: GameId,
        height: u16,
    ) -> bool {
        let Some(entry) = self.entries.get(&id) else {
            return false;
        };
        let Some(game) = MediaGame::from_game(&entry.game) else {
            return false;
        };
        let choice = self.backdrops.get(&game).copied().unwrap_or_default();
        let Some(asset) = entry
            .backdrop(&self.database, game, choice, height)
            .and_then(|key| self.pictures.get(ctx, &key))
        else {
            return false;
        };
        asset.paint_fill(painter, rect);
        true
    }

    /// The game's pictures in the viewer's order: the cover first, then the
    /// back of the box, the title screen and the screenshots.
    #[must_use]
    pub(crate) fn tv_gallery(&self, id: GameId) -> Vec<MediaSlot> {
        let Some(entry) = self.entries.get(&id) else {
            return Vec::new();
        };
        let slots: Vec<MediaSlot> = entry
            .pictures(&self.database)
            .map(|(slot, _)| slot)
            .collect();
        let front = slots
            .iter()
            .copied()
            .filter(|slot| *slot == MediaSlot::Front);
        let rest = slots
            .iter()
            .copied()
            .filter(|slot| *slot != MediaSlot::Front);
        front.chain(rest).collect()
    }

    fn gallery_key(&self, id: GameId, index: usize, height: u16) -> Option<MediaKey> {
        let entry = self.entries.get(&id)?;
        let game = MediaGame::from_game(&entry.game)?;
        let slot = *self.tv_gallery(id).get(index)?;
        let (_, file) = entry
            .pictures(&self.database)
            .find(|(shown, _)| *shown == slot)?;
        Some(MediaKey {
            game,
            slot,
            source: file.clone(),
            height,
            effect: MediaEffect::Plain,
        })
    }

    /// Paints picture `index` of [`tv_gallery`](Self::tv_gallery) fitted
    /// inside `rect`. Returns `false` while it has not arrived.
    pub(crate) fn tv_paint_gallery(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        (id, index): (GameId, usize),
        height: u16,
    ) -> bool {
        let Some(key) = self.gallery_key(id, index, height) else {
            return false;
        };
        let Some(asset) = self.pictures.get(ctx, &key) else {
            return false;
        };
        asset.paint(painter, rect);
        true
    }

    /// The thumbnail of the latest save state of a Continue playing game,
    /// as a texture shared with the desktop's shelf, and when it was saved.
    pub(crate) fn tv_save_thumbnail(
        &mut self,
        ctx: &Context,
        id: GameId,
    ) -> Option<(TextureId, Vec2, Option<String>)> {
        let save = self.recent_saves.get(&id)?;
        let texture = self.shelf_textures.entry(id).or_insert_with(|| {
            ctx.load_texture(
                format!("continue playing {}", id.0),
                std::sync::Arc::clone(&save.thumbnail),
                egui::TextureOptions::LINEAR,
            )
        });
        Some((texture.id(), texture.size_vec2(), save.saved.clone()))
    }

    /// Asks the host to read the game's soundtrack this pass, as the
    /// details' Soundtrack tab does.
    pub(crate) fn tv_request_soundtrack(&mut self, id: GameId) {
        self.soundtrack_request = Some(id);
    }

    /// The soundtrack the host has for `id`, once it has answered.
    #[must_use]
    pub(crate) fn tv_soundtrack(&self, id: GameId) -> Option<&Soundtrack> {
        self.details
            .soundtrack
            .as_ref()
            .filter(|(game, _)| *game == id)
            .map(|(_, soundtrack)| soundtrack)
    }

    /// A player command for the game's album.
    pub(crate) fn tv_transport(&mut self, game: GameId, transport: Transport) {
        self.details.transport = Some(SoundtrackCommand { game, transport });
    }

    /// Asks the host for the game's save slots this pass, as the details'
    /// Saves tab does.
    pub(crate) fn tv_request_saves(&mut self, id: GameId) {
        self.details_request = Some((id, SidebarData::Saves));
    }

    /// The game's save slots, slot 1 first, once the host has read them.
    #[must_use]
    pub(crate) fn tv_slots(&self, id: GameId) -> Option<&[Option<SidebarSlot>; 10]> {
        self.details_facts
            .as_ref()
            .filter(|(key, _)| *key == (id, SidebarData::Saves))
            .map(|(_, facts)| &facts.slots)
    }

    /// The names of the cheats the games database lists for `id`.
    #[must_use]
    pub(crate) fn tv_cheats(&self, id: GameId) -> Vec<String> {
        self.database_game(id)
            .map(|record| {
                record
                    .cheats
                    .iter()
                    .map(|cheat| cheat.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Fills `rect` with a dim gradient in the system's colour: the backdrop of
/// a game with no picture of its own.
pub(crate) fn system_gradient(painter: &Painter, rect: Rect, game: &Game) {
    let color = system_color(game.catalogue_system);
    let top = color.gamma_multiply(0.35);
    let bottom = Color32::from_black_alpha(255);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top.gamma_multiply(0.6));
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}
