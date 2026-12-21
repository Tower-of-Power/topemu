// SPDX-License-Identifier: MPL-2.0
//! Soundtrack player v2 and the library's "Now playing" mini bar (UX-C4,
//! #1048; plan r3 §5.3 and §7 Track C).
//!
//! # Overview
//!
//! The host owns playback: the active album, its transport and the audio
//! output. It publishes two views of one shape, [`Soundtrack`]:
//!
//! * the selected game's, drawn by the game details' Soundtrack tab
//!   ([`GameList::set_soundtrack`]);
//! * the active album's, drawn by the mini bar at the bottom of the
//!   library while a track plays or is paused ([`GameList::set_now_playing`]).
//!
//! They are the same view when the selected game is the active album.
//! Every control reports a [`SoundtrackCommand`] naming the game it is for,
//! and the host decides what it means: playing a track of a game that is
//! not the active album makes that game the active album. Nothing here
//! keeps time, picks the next track or touches audio, so any presentation
//! (the living room, UX-D2/D3) can draw the same state and send the same
//! commands.
//!
//! # Quirks
//!
//! 1. A track's title is its name from the games repository when the host
//!    has one; otherwise "Track 02", with the sound command for a cartridge
//!    ("Track 02 ($05)").
//! 2. The equaliser on the playing row moves only while a track plays with
//!    full motion. Reduced motion draws still bars; a paused or idle player
//!    never asks for another frame (UX-C0).
//! 3. The seek line takes the pointer (press or drag; sent on release) and,
//!    while focused, the keyboard: Left and Right step 5 s, Home and End go
//!    to the ends. Screen readers get a slider with Increment and Decrement.
//! 4. Repeat loops the current track. Shuffle makes Next, Previous and the
//!    end of a track pick from a shuffled order of the album; the host
//!    keeps that order.
//! 5. The mini bar's ids live under the library's own scope and its
//!    accessible region is "Soundtrack: <album>", so it never collides with
//!    the session's "Now playing" strip (UX-A4) drawn above the library.
//!
//! # References
//!
//! * Issue #1048; plan r3 §5.3 (Soundtrack) and §7 Track C.
//! * `apps/top-app/src/desktop/soundtrack.rs`: the host's lifecycle.
//! * `crates/top-ui/src/shell.rs`: the session's "Now playing" strip.

use std::time::Duration;

use egui::{
    Color32, Id, Key, Modifiers, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, Ui,
    Vec2, WidgetInfo, accesskit, pos2, vec2,
};
use top_i18n::t;

use super::{GameId, GameList, media};
use crate::{
    design::{self, DARK, radius, space, text},
    motion::Motion,
};

/// CD audio runs at 75 sectors a second; every time here is in sectors.
pub const SECTORS_PER_SECOND: u32 = 75;
/// How far Left and Right move the seek line: 5 s.
const SEEK_STEP: u32 = 5 * SECTORS_PER_SECOND;
/// The mini bar's height, its progress line included.
pub const NOW_PLAYING_HEIGHT: f32 = 56.;

/// One playable track. CD times use 75 sectors per second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioTrack {
    pub number: u8,
    pub sectors: u32,
}

/// What the host tells a player to draw: an album's tracks and transport.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent view and transport flags.
pub struct Soundtrack {
    pub tracks: std::sync::Arc<[AudioTrack]>,
    /// Optional per-track display names aligned with `tracks` (e.g. from the `games` repository).
    pub track_names: std::sync::Arc<[Option<String>]>,
    /// Optional per-track subtitles aligned with `tracks` (e.g. ID666 game / artist).
    pub track_subtitles: std::sync::Arc<[Option<String>]>,
    /// Optional per-track sound command codes aligned with `tracks` (e.g. `$01..=$FF`).
    pub track_codes: std::sync::Arc<[Option<u8>]>,
    /// Source label shown beside the selected track (defaults to `"CD audio"`).
    pub source_label: Option<String>,
    pub selected: usize,
    pub position: u32,
    pub playing: bool,
    pub repeat: bool,
    pub volume: u8,
    pub message: Option<String>,
    /// True while probing a cartridge or preparing a track in the background.
    pub loading: bool,
    /// Whether the seek bar can jump to another position.
    pub seekable: bool,
    /// Next, Previous and the end of a track follow a shuffled order.
    pub shuffle: bool,
    /// A track stopped part-way: Play resumes it where it left off.
    pub paused: bool,
}

impl Default for Soundtrack {
    fn default() -> Self {
        Self {
            tracks: std::sync::Arc::default(),
            track_names: std::sync::Arc::default(),
            track_subtitles: std::sync::Arc::default(),
            track_codes: std::sync::Arc::default(),
            source_label: None,
            selected: 0,
            position: 0,
            playing: false,
            repeat: false,
            volume: 100,
            message: None,
            loading: false,
            seekable: true,
            shuffle: false,
            paused: false,
        }
    }
}

impl Soundtrack {
    /// The title of the track at `index`: its name from metadata, else
    /// "Track 02", with the sound command when the track has one. Empty
    /// for an index past the list.
    #[must_use]
    pub fn track_title(&self, index: usize) -> String {
        let Some(track) = self.tracks.get(index) else {
            return String::new();
        };
        if let Some(name) = self.track_names.get(index).and_then(Option::as_deref) {
            return name.to_owned();
        }
        let number = format!("{:02}", track.number);
        if let Some(code) = self.track_codes.get(index).copied().flatten() {
            t!(
                "library-soundtrack-track-command",
                number = number,
                command = format!("${code:02X}")
            )
        } else {
            t!("library-soundtrack-track", number = number)
        }
    }

    /// Optional metadata subtitle for the track at `index` (e.g. ID666 game / artist).
    #[must_use]
    pub fn track_subtitle(&self, index: usize) -> Option<&str> {
        self.track_subtitles.get(index).and_then(Option::as_deref)
    }

    /// The whole album's length, in sectors.
    #[must_use]
    pub fn total_sectors(&self) -> u64 {
        self.tracks
            .iter()
            .map(|track| u64::from(track.sectors))
            .sum()
    }

    /// Whether a track is under way: playing, being prepared or paused
    /// part-way. The mini bar shows while it is.
    #[must_use]
    pub fn started(&self) -> bool {
        self.playing || self.paused || (self.loading && !self.tracks.is_empty())
    }
}

/// A player control. The host owns what each one does to the album.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Play this track from its start.
    Play(usize),
    /// Pause a playing track, or play (resume) the selected one.
    Toggle,
    /// Stop and go back to the start of the selected track.
    Stop,
    /// Jump to this position in the selected track, in sectors.
    Seek(u32),
    /// Loop the current track, or stop looping it.
    Repeat,
    Volume(u8),
    /// The next track: in album order, or the shuffled order.
    Next,
    /// Back to the start of the track, or to the previous one near it.
    Previous,
    /// Turn the shuffled order on or off.
    Shuffle,
    /// Stop and put the album away: the mini bar's Close.
    Close,
}

/// A player control and the game whose album it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundtrackCommand {
    pub game: GameId,
    pub transport: Transport,
}

/// `m:ss` for a track position or length.
#[must_use]
pub fn track_time(sectors: u32) -> String {
    let seconds = sectors / SECTORS_PER_SECOND;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `m:ss`, or `h:mm:ss` from an hour, for an album's length.
#[must_use]
pub fn album_time(sectors: u64) -> String {
    let seconds = sectors / u64::from(SECTORS_PER_SECOND);
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// How far through a track `position` is, in `0..=1`.
#[allow(clippy::cast_possible_truncation)] // A fraction in 0..=1.
fn fraction(position: u32, length: u32) -> f32 {
    if length == 0 {
        0.
    } else {
        (f64::from(position.min(length)) / f64::from(length)) as f32
    }
}

/// A transport icon, drawn as vectors so it is sharp at any scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    Shuffle,
    Repeat,
    Close,
}

/// Paints `icon` centred on `center`, `half` points from centre to edge.
pub(super) fn paint_icon(painter: &Painter, center: Pos2, half: f32, icon: Icon, color: Color32) {
    let h = half;
    let stroke = Stroke::new((h / 4.).max(1.5), color);
    let triangle = |points: [Pos2; 3]| {
        painter.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
    };
    match icon {
        Icon::Play => triangle([
            center + vec2(-0.55 * h, -0.9 * h),
            center + vec2(0.85 * h, 0.),
            center + vec2(-0.55 * h, 0.9 * h),
        ]),
        Icon::Pause => {
            for x in [-0.45 * h, 0.45 * h] {
                painter.rect_filled(
                    Rect::from_center_size(center + vec2(x, 0.), vec2(0.4 * h, 1.7 * h)),
                    1,
                    color,
                );
            }
        }
        Icon::Previous | Icon::Next => {
            let side = if icon == Icon::Next { 1. } else { -1. };
            painter.rect_filled(
                Rect::from_center_size(center + vec2(side * 0.75 * h, 0.), vec2(0.25 * h, 1.5 * h)),
                1,
                color,
            );
            triangle([
                center + vec2(side * -0.75 * h, -0.75 * h),
                center + vec2(side * 0.55 * h, 0.),
                center + vec2(side * -0.75 * h, 0.75 * h),
            ]);
        }
        Icon::Shuffle => {
            // Two crossing paths, each ending in an arrowhead on the right.
            let left = center.x - 0.85 * h;
            let right = center.x + 0.85 * h;
            let (top, bottom) = (center.y - 0.55 * h, center.y + 0.55 * h);
            painter.line(
                vec![
                    pos2(left, top),
                    pos2(center.x - 0.2 * h, top),
                    pos2(center.x + 0.3 * h, bottom),
                    pos2(right, bottom),
                ],
                stroke,
            );
            painter.line(
                vec![
                    pos2(left, bottom),
                    pos2(center.x - 0.2 * h, bottom),
                    pos2(center.x + 0.3 * h, top),
                    pos2(right, top),
                ],
                stroke,
            );
            for y in [top, bottom] {
                painter.line(
                    vec![
                        pos2(right - 0.35 * h, y - 0.3 * h),
                        pos2(right, y),
                        pos2(right - 0.35 * h, y + 0.3 * h),
                    ],
                    stroke,
                );
            }
        }
        Icon::Repeat => {
            // A rounded loop with an arrowhead on its top run.
            let loop_rect = Rect::from_center_size(center, vec2(1.6 * h, 1.1 * h));
            painter.rect_stroke(loop_rect, radius::SM, stroke, egui::StrokeKind::Middle);
            let tip = pos2(center.x + 0.25 * h, loop_rect.top());
            painter.line(
                vec![
                    tip + vec2(-0.35 * h, -0.35 * h),
                    tip,
                    tip + vec2(-0.35 * h, 0.35 * h),
                ],
                stroke,
            );
        }
        Icon::Close => {
            let d = 0.6 * h;
            painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            painter.line_segment([center + vec2(-d, d), center + vec2(d, -d)], stroke);
        }
    }
}

/// A round transport button: a painted icon with an accessible name and,
/// for Shuffle and Repeat, its on or off state.
pub(super) struct IconButton<'a> {
    pub icon: Icon,
    pub name: &'a str,
    /// `Some` for a toggle: whether it is on.
    pub toggled: Option<bool>,
    /// The large central Play or Pause.
    pub primary: bool,
    /// The button's width and height.
    pub size: f32,
}

impl IconButton<'_> {
    /// Allocates the button in `ui` and draws it. `sense` decides whether
    /// it takes the keyboard focus.
    pub(super) fn show(self, ui: &mut Ui, id: Id, sense: Sense) -> Response {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::hover());
        self.show_at(ui, rect, id, sense)
    }

    /// Draws the button in `rect`, which the caller has laid out.
    pub(super) fn show_at(self, ui: &Ui, rect: Rect, id: Id, sense: Sense) -> Response {
        let response = ui.interact(rect, id, sense);
        let enabled = ui.is_enabled();
        let name = self.name;
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        if let Some(on) = self.toggled {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_toggled(if on {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                });
            });
        }
        let on = self.toggled == Some(true);
        let pressed = response.is_pointer_button_down_on();
        let hovered = response.hovered() && enabled;
        let (fill, ink) = if self.primary {
            let fill = if pressed {
                DARK.accent_pressed
            } else if hovered {
                DARK.accent_hover
            } else {
                DARK.accent
            };
            (fill, DARK.on_accent)
        } else if on {
            (DARK.accent_subtle, DARK.accent_text)
        } else if pressed {
            (DARK.pressed, DARK.text)
        } else if hovered {
            (DARK.hover, DARK.text)
        } else {
            (Color32::TRANSPARENT, DARK.text)
        };
        let ink = if enabled { ink } else { DARK.muted };
        let painter = ui.painter();
        painter.rect_filled(rect, radius::FULL, fill);
        let half = if self.primary {
            self.size * 0.26
        } else {
            self.size * 0.3
        };
        paint_icon(painter, rect.center(), half, self.icon, ink);
        if on {
            // A dot under the icon marks a toggle that is on, in shape as
            // well as colour.
            painter.circle_filled(pos2(rect.center().x, rect.bottom() - 3.), 1.5, ink);
        }
        design::focus_ring_at_if(ui, &response, rect, radius::FULL);
        response
    }
}

/// The equaliser beside the playing track: three bars that move while it
/// plays with full motion, and stand still otherwise.
pub(super) fn equaliser(ui: &Ui, rect: Rect, playing: bool, motion: Motion) {
    const STILL: [f32; 3] = [0.55, 0.9, 0.7];
    const SPEED: [f64; 3] = [5.3, 7.1, 6.2];
    let animate = playing && !motion.reduced;
    let time = if animate { ui.input(|i| i.time) } else { 0. };
    let painter = ui.painter();
    let width = rect.width() / 5.;
    for (index, (still, speed)) in STILL.into_iter().zip(SPEED).enumerate() {
        let level = if animate {
            #[allow(clippy::cast_possible_truncation)] // A level in 0..=1.
            let wave = (0.5 + 0.5 * (time * speed + f64::from(still) * 6.).sin()) as f32;
            0.25 + 0.75 * wave
        } else {
            still
        };
        let column = match index {
            0 => 0.,
            1 => 2.,
            _ => 4.,
        };
        let left = rect.left() + column * width;
        let bar = Rect::from_min_max(
            pos2(left, rect.bottom() - rect.height() * level),
            pos2(left + width, rect.bottom()),
        );
        painter.rect_filled(bar, 1, DARK.accent_text);
    }
    if animate {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

/// What the seek line reports.
pub(super) struct Seek {
    pub response: Response,
    /// The position shown: the track's, or the one being dragged to.
    pub shown: u32,
    /// A new position to play from.
    pub to: Option<u32>,
}

/// The seek line: a thin track across `ui` that the pointer and the
/// keyboard move along. `position` and `length` are in sectors.
pub(super) fn seek_line(
    ui: &mut Ui,
    id: Id,
    sense: Sense,
    (position, length): (u32, u32),
    enabled: bool,
) -> Seek {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
    let sense = if enabled {
        sense | Sense::DRAG
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    let last = length.saturating_sub(1);
    let mut shown = ui
        .data(|data| data.get_temp::<u32>(id))
        .unwrap_or(position)
        .min(last);
    let mut to = None;
    if enabled {
        let pointer_at = |x: f32| {
            let travel = ((x - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let at = (f64::from(travel) * f64::from(last)).round() as u32;
            at.min(last)
        };
        if response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped() {
            if let Some(pointer) = response.interact_pointer_pos() {
                shown = pointer_at(pointer.x);
            }
            if response.clicked() || response.drag_stopped() {
                ui.data_mut(|data| data.remove::<u32>(id));
                to = Some(shown);
            } else {
                ui.data_mut(|data| data.insert_temp(id, shown));
            }
        }
        let increment =
            ui.input(|input| input.has_accesskit_action_request(id, accesskit::Action::Increment));
        let decrement =
            ui.input(|input| input.has_accesskit_action_request(id, accesskit::Action::Decrement));
        let focused = response.has_focus();
        let key = |key| focused && ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if increment || key(Key::ArrowRight) {
            to = Some(shown.saturating_add(SEEK_STEP).min(last));
        } else if decrement || key(Key::ArrowLeft) {
            to = Some(shown.saturating_sub(SEEK_STEP));
        } else if key(Key::Home) {
            to = Some(0);
        } else if key(Key::End) {
            to = Some(last);
        }
        if let Some(at) = to {
            shown = at;
        }
    }
    let name = t!("library-soundtrack-position");
    response.widget_info(|| WidgetInfo::slider(enabled, f64::from(shown), &name));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_min_numeric_value(0.);
        node.set_max_numeric_value(f64::from(last));
        node.set_numeric_value_step(f64::from(SEEK_STEP));
        node.set_value(t!(
            "library-soundtrack-position-value",
            elapsed = track_time(shown),
            total = track_time(length)
        ));
        if enabled {
            node.add_action(accesskit::Action::Increment);
            node.add_action(accesskit::Action::Decrement);
        }
    });
    let active = response.hovered() || response.has_focus() || response.dragged();
    let thickness = if active { 4. } else { 3. };
    let line = Rect::from_center_size(rect.center(), vec2(rect.width(), thickness));
    let painter = ui.painter();
    painter.rect_filled(line, radius::FULL, DARK.raised);
    let travelled = line.left() + line.width() * fraction(shown, last.max(1));
    painter.rect_filled(
        Rect::from_min_max(line.min, pos2(travelled, line.bottom())),
        radius::FULL,
        if enabled { DARK.accent } else { DARK.muted },
    );
    if enabled {
        painter.circle_filled(
            pos2(travelled, line.center().y),
            if active { 6. } else { 4. },
            DARK.strong,
        );
    }
    design::focus_ring_at_if(ui, &response, rect, radius::MD);
    Seek {
        response,
        shown,
        to,
    }
}

/// A single line of text cut to `width` with an ellipsis.
pub(super) fn line(
    painter: &Painter,
    text: String,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.));
    painter.layout_job(job)
}

impl GameList {
    /// What the host plays now, for the mini bar: the active album's game
    /// and its player, while a track is under way. `None` hides the bar.
    /// Returns whether it changed.
    pub fn set_now_playing(&mut self, value: Option<(GameId, Soundtrack)>) -> bool {
        if self.now_playing == value {
            return false;
        }
        self.now_playing = value;
        true
    }

    /// The game whose album the mini bar shows.
    #[must_use]
    pub fn now_playing(&self) -> Option<GameId> {
        self.now_playing.as_ref().map(|(game, _)| *game)
    }

    /// Lays the mini bar along the bottom of `area` and takes its room
    /// from `area`. Its commands wait in [`GameList::soundtrack_request`].
    #[allow(clippy::too_many_lines)] // One bar: layout, controls and labels in reading order.
    pub(super) fn draw_now_playing(&mut self, ui: &mut Ui, area: &mut Rect) {
        let Some((game, player)) = self.now_playing.clone() else {
            return;
        };
        let Some(entry) = self.entries.get(&game) else {
            return;
        };
        if area.height() < NOW_PLAYING_HEIGHT * 2. {
            return;
        }
        let bar = Rect::from_min_max(
            pos2(area.left(), area.bottom() - NOW_PLAYING_HEIGHT),
            area.max,
        );
        area.max.y = bar.top();
        let title = entry.game.title.clone();
        let cover_key = entry.cover(&self.database, media::pixel_height(ui, 40.));
        let art = cover_key
            .as_ref()
            .and_then(|key| self.pictures.get(ui.ctx(), key));
        let id = ui.make_persistent_id("library soundtrack now playing");
        let mut command = None;
        let mut show_album = false;
        ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(bar), |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(Role::Group);
                node.set_label(t!("library-now-playing-region", title = title.as_str()));
            });
            let painter = ui.painter();
            painter.rect_filled(bar, 0, DARK.surface);
            painter.hline(bar.x_range(), bar.top(), design::hairline());
            // The track's progress, along the top edge.
            let length = player
                .tracks
                .get(player.selected)
                .map_or(0, |track| track.sectors);
            let progress = bar.left() + bar.width() * fraction(player.position, length);
            painter.line_segment(
                [
                    pos2(bar.left(), bar.top() + 1.),
                    pos2(progress, bar.top() + 1.),
                ],
                Stroke::new(2., DARK.accent),
            );
            // Right to left: Close at the edge, then Next, then Play/Pause.
            let size = 32.;
            let middle = bar.center().y + 1.;
            let mut right = bar.right() - space::LG;
            let mut place = |width: f32| {
                let rect =
                    Rect::from_center_size(pos2(right - width / 2., middle), Vec2::splat(width));
                right -= width + space::XS;
                rect
            };
            let close_rect = place(size);
            let next_rect = place(size);
            let toggle_rect = place(size + 4.);
            let close = t!("library-now-playing-close");
            let next = t!("library-now-playing-next");
            let toggle = if player.playing {
                t!("library-now-playing-pause")
            } else {
                t!("library-now-playing-play")
            };
            let buttons = [
                (
                    close_rect,
                    Icon::Close,
                    close.as_str(),
                    Transport::Close,
                    "close",
                    false,
                ),
                (
                    next_rect,
                    Icon::Next,
                    next.as_str(),
                    Transport::Next,
                    "next",
                    false,
                ),
                (
                    toggle_rect,
                    if player.playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    toggle.as_str(),
                    Transport::Toggle,
                    "toggle",
                    true,
                ),
            ];
            for (rect, icon, name, transport, key, primary) in buttons {
                let response = IconButton {
                    icon,
                    name,
                    toggled: None,
                    primary,
                    size: rect.width(),
                }
                .show_at(ui, rect, id.with(key), Sense::click());
                if response.clicked() {
                    command = Some(SoundtrackCommand { game, transport });
                }
            }
            // The album: cover, track and game titles. Clicking it shows
            // the game and its Soundtrack tab.
            let info = Rect::from_min_max(
                pos2(bar.left() + space::LG, bar.top() + 6.),
                pos2(right - space::SM, bar.bottom() - 4.),
            );
            if info.width() < 48. {
                return;
            }
            let track = player.track_title(player.selected);
            let show = t!(
                "library-now-playing-show",
                title = title.as_str(),
                track = track.as_str()
            );
            let album = ui.interact(info, id.with("album"), Sense::click());
            album.widget_info(|| WidgetInfo::labeled(Role::Button, true, &show));
            if album.hovered() {
                ui.painter().rect_filled(info, radius::MD, DARK.hover);
            }
            let painter = ui.painter();
            let cover = Rect::from_min_size(
                pos2(info.left() + 2., info.center().y - 20.),
                Vec2::splat(40.),
            );
            media::paint_cover(painter, cover, &entry.game, art);
            if player.playing {
                let bars = Rect::from_min_size(
                    pos2(cover.right() - 13., cover.bottom() - 13.),
                    Vec2::splat(11.),
                );
                painter.rect_filled(
                    bars.expand(2.),
                    radius::SM,
                    DARK.surface.gamma_multiply(0.85),
                );
                equaliser(ui, bars, true, self.motion);
            }
            let painter = ui.painter();
            let text_left = cover.right() + space::MD;
            let width = info.right() - text_left - space::XS;
            let first = line(
                painter,
                track,
                text::semibold(text::BASE),
                DARK.strong,
                width,
            );
            let second = line(
                painter,
                title.clone(),
                text::regular(text::SM),
                DARK.muted,
                width,
            );
            let top = info.center().y - f32::midpoint(first.size().y, second.size().y);
            let second_top = top + first.size().y;
            painter.galley(pos2(text_left, top), first, DARK.strong);
            painter.galley(pos2(text_left, second_top), second, DARK.muted);
            design::focus_ring_at_if(ui, &album, info, radius::MD);
            if album.clicked() {
                show_album = true;
            }
        });
        if let Some(command) = command {
            self.soundtrack_command = Some(command);
            ui.ctx().request_repaint();
        }
        if show_album {
            self.show_album(game);
            ui.ctx().request_repaint();
        }
    }

    /// Opens the game details sidebar on the Soundtrack tab for `game`.
    pub fn open_soundtrack(&mut self, game: GameId) {
        self.show_album(game);
        self.view.details_open = true;
    }

    /// Selects the active album's game and opens its Soundtrack tab,
    /// showing All Games when the current system hides it.
    fn show_album(&mut self, game: GameId) {
        if !self.rows.contains(&game) {
            self.view.system = super::System::All;
            self.filter.recently_played = false;
            self.changed = true;
        }
        self.details.tab = super::sidebar::Tab::Soundtrack;
        self.focus.request(game);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_fall_back_to_the_track_number_and_command() {
        let player = Soundtrack {
            tracks: [
                AudioTrack {
                    number: 1,
                    sectors: 75,
                },
                AudioTrack {
                    number: 2,
                    sectors: 150,
                },
                AudioTrack {
                    number: 3,
                    sectors: 4500 * 60,
                },
            ]
            .into(),
            track_names: [Some("Title Theme".into()), None, None].into(),
            track_codes: [None, Some(0x05), None].into(),
            ..Soundtrack::default()
        };
        assert_eq!(player.track_title(0), "Title Theme");
        assert_eq!(player.track_title(1), "Track 02 ($05)");
        assert_eq!(player.track_title(2), "Track 03");
        assert_eq!(player.track_title(3), "");
        assert_eq!(player.total_sectors(), 75 + 150 + 4500 * 60);
        assert_eq!(album_time(player.total_sectors()), "1:00:03");
        assert_eq!(track_time(150), "0:02");
    }

    #[test]
    fn a_started_album_is_playing_paused_or_preparing_a_track() {
        let idle = Soundtrack::default();
        assert!(!idle.started());
        // Reading the track list is not a started track.
        assert!(
            !Soundtrack {
                loading: true,
                ..Soundtrack::default()
            }
            .started()
        );
        assert!(
            Soundtrack {
                paused: true,
                ..Soundtrack::default()
            }
            .started()
        );
        assert!(
            Soundtrack {
                playing: true,
                ..Soundtrack::default()
            }
            .started()
        );
    }
}
