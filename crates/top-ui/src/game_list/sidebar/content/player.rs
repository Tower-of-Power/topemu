// SPDX-License-Identifier: MPL-2.0
//! The game details' Soundtrack tab: player v2 (UX-C4, #1048). The album
//! header, the seek line with its times, the icon transport and the track
//! list. The contract with the host is in `game_list::soundtrack`.

use egui::{Align, Layout, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use top_i18n::t;

use super::Panel;
use crate::{
    design::{self, DARK, radius, space, text},
    game_list::{
        GameId, media,
        sidebar::Model,
        soundtrack::{
            self, Icon, IconButton, Soundtrack, SoundtrackCommand, Transport, album_time,
            track_time,
        },
    },
    motion::Motion,
};

/// The transport's buttons: the side ones and the central Play or Pause.
const SIDE: f32 = 34.;
const CENTRE: f32 = 48.;

impl Panel<'_> {
    pub(super) fn soundtrack(&mut self, ui: &mut Ui, model: &Model<'_>) {
        let game = model.game;
        if game.details.missing {
            ui.label(t!("library-soundtrack-missing"));
            return;
        }
        let Some((_, player)) = self
            .state
            .soundtrack
            .clone()
            .filter(|(id, _)| *id == game.id)
        else {
            ui.label(t!("library-soundtrack-looking"));
            return;
        };
        album_header(ui, model, &player);
        if let Some(message) = &player.message {
            ui.add_space(space::SM);
            ui.label(message);
        }
        let Some(track) = player.tracks.get(player.selected).copied() else {
            return;
        };
        ui.add_space(space::MD);
        ui.add(egui::Label::new(text::label(player.track_title(player.selected))).truncate());
        if let Some(subtitle) = player.track_subtitle(player.selected) {
            ui.add(egui::Label::new(text::help(subtitle)).truncate());
        }
        let can_seek = player.seekable && !player.loading && track.sectors > 0;
        let id = self.id.with(("seek", game.id, player.selected));
        let (sense, accessible) = self.sense(ui, id, false);
        let seek = soundtrack::seek_line(ui, id, sense, (player.position, track.sectors), can_seek);
        if can_seek {
            self.register(ui, &seek.response, accessible);
        }
        if let Some(to) = seek.to {
            self.send(game.id, Transport::Seek(to));
        }
        ui.horizontal(|ui| {
            ui.label(text::mono(track_time(seek.shown)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(text::mono(t!(
                    "library-soundtrack-remaining",
                    time = track_time(track.sectors.saturating_sub(seek.shown))
                )));
            });
        });
        ui.add_space(space::XS);
        self.transport(ui, game.id, &player);
        ui.add_space(space::SM);
        ui.horizontal(|ui| {
            let label = ui.label(t!("library-soundtrack-volume"));
            let mut volume = player.volume;
            ui.spacing_mut().slider_width = (ui.available_width() - 65.).clamp(60., 170.);
            let response = ui
                .add(egui::Slider::new(&mut volume, 0..=100).suffix("%"))
                .labelled_by(label.id);
            self.register(ui, &response, false);
            if response.changed() {
                self.send(game.id, Transport::Volume(volume));
            }
        });
        design::divider(ui, space::SM);
        for index in 0..player.tracks.len() {
            self.track_row(ui, game.id, model.motion, &player, index);
        }
    }

    fn send(&mut self, game: GameId, transport: Transport) {
        self.state.transport = Some(SoundtrackCommand { game, transport });
    }

    /// Shuffle, Previous, Play or Pause, Next and Repeat, centred.
    fn transport(&mut self, ui: &mut Ui, game: GameId, player: &Soundtrack) {
        let shuffle = t!("library-soundtrack-shuffle");
        let previous = t!("library-soundtrack-previous");
        let toggle = if player.playing {
            t!("library-soundtrack-pause")
        } else {
            t!("library-soundtrack-play")
        };
        let next = t!("library-soundtrack-next");
        let repeat = t!("library-soundtrack-repeat");
        let buttons = [
            (
                "shuffle",
                Icon::Shuffle,
                shuffle.as_str(),
                Some(player.shuffle),
                Transport::Shuffle,
            ),
            (
                "prev",
                Icon::Previous,
                previous.as_str(),
                None,
                Transport::Previous,
            ),
            (
                "toggle",
                if player.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                toggle.as_str(),
                None,
                Transport::Toggle,
            ),
            ("next", Icon::Next, next.as_str(), None, Transport::Next),
            (
                "repeat",
                Icon::Repeat,
                repeat.as_str(),
                Some(player.repeat),
                Transport::Repeat,
            ),
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let width = 4. * SIDE + CENTRE + 4. * space::SM;
            ui.add_space(((ui.available_width() - width) / 2.).max(0.));
            for (key, icon, name, toggled, transport) in buttons {
                let primary = transport == Transport::Toggle;
                let id = self.id.with(key);
                let (sense, accessible) = self.sense(ui, id, false);
                let response = IconButton {
                    icon,
                    name,
                    toggled,
                    primary,
                    size: if primary { CENTRE } else { SIDE },
                }
                .show(ui, id, sense);
                self.register(ui, &response, accessible);
                if response.clicked() {
                    self.send(game, transport);
                }
            }
        });
    }

    /// One row of the track list: its number (or the equaliser while it
    /// plays), its title and its length (or the time left while it plays).
    fn track_row(
        &mut self,
        ui: &mut Ui,
        game: GameId,
        motion: Motion,
        player: &Soundtrack,
        index: usize,
    ) {
        let item = player.tracks[index];
        let selected = index == player.selected;
        let current = selected && player.started();
        let title = player.track_title(index);
        let number = format!("{:02}", item.number);
        let left = track_time(item.sectors.saturating_sub(player.position));
        let (time, name) = if current {
            (
                t!("library-soundtrack-remaining", time = left.as_str()),
                t!(
                    "library-soundtrack-row-current",
                    number = number.as_str(),
                    title = title.as_str(),
                    time = left.as_str()
                ),
            )
        } else {
            let length = track_time(item.sectors);
            let name = t!(
                "library-soundtrack-row",
                number = number.as_str(),
                title = title.as_str(),
                time = length.as_str()
            );
            (length, name)
        };
        let id = self.id.with(("track", index));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
        let (sense, accessible) = self.sense(ui, id, false);
        let response = ui.interact(rect, id, sense);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
        self.register(ui, &response, accessible);
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, radius::MD, DARK.accent_subtle);
        } else if response.hovered() {
            painter.rect_filled(rect, radius::MD, DARK.hover);
        }
        let gutter = Rect::from_center_size(
            pos2(rect.left() + space::SM + 10., rect.center().y),
            Vec2::splat(12.),
        );
        if current {
            soundtrack::equaliser(ui, gutter, player.playing, motion);
        } else {
            let galley = painter.layout_no_wrap(number, text::regular(text::SM), DARK.muted);
            painter.galley(gutter.center() - galley.size() / 2., galley, DARK.muted);
        }
        let painter = ui.painter();
        let ink = if selected { DARK.strong } else { DARK.text };
        let time = painter.layout_no_wrap(time, text::regular(text::SM), DARK.muted);
        let time_left = rect.right() - space::SM - time.size().x;
        let title_left = gutter.right() + space::MD + 4.;
        let title = soundtrack::line(
            painter,
            title,
            text::regular(text::BASE),
            ink,
            time_left - space::SM - title_left,
        );
        painter.galley(
            pos2(title_left, rect.center().y - title.size().y / 2.),
            title,
            ink,
        );
        painter.galley(
            pos2(time_left, rect.center().y - time.size().y / 2.),
            time,
            DARK.muted,
        );
        design::focus_ring_at_if(ui, &response, rect, radius::MD);
        if response.clicked() {
            self.send(game, Transport::Play(index));
        }
    }
}

/// The album: its cover, the game's title, how many tracks and how long,
/// and where the music comes from.
fn album_header(ui: &mut Ui, model: &Model<'_>, player: &Soundtrack) {
    ui.horizontal(|ui| {
        let (cover, _) = ui.allocate_exact_size(Vec2::splat(64.), Sense::hover());
        media::paint_cover(ui.painter(), cover, model.game, model.cover);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(text::title(model.game.title.clone())).wrap());
            if !player.tracks.is_empty() {
                ui.label(text::help(t!(
                    "library-soundtrack-summary",
                    count = player.tracks.len(),
                    duration = album_time(player.total_sectors())
                )));
            }
            let source = player
                .source_label
                .clone()
                .unwrap_or_else(|| t!("library-soundtrack-source-cd"));
            ui.label(text::help(source));
        });
    });
}
