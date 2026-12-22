// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, pos2};
use top_i18n::t;

use super::{Game, MediaFile, System, cover};

const TEXTURE_BYTES: [usize; 2] = [96 << 20, 24 << 20];
const FADE: f64 = 0.080;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MediaGame {
    pub system: &'static str,
    pub sha1: [u8; 20],
}

impl MediaGame {
    /// Every `system` value [`Self::from_game`] gives, for a host that
    /// reads a stored game key back.
    pub const SYSTEMS: [&'static str; 8] =
        ["md", "32x", "sms", "gg", "sg1000", "tdo", "jag", "jagcd"];

    pub(super) fn from_game(game: &Game) -> Option<Self> {
        let system = match game.catalogue_system {
            System::MegaDrive => "md",
            System::S32x => "32x",
            System::MasterSystem => "sms",
            System::GameGear => "gg",
            System::Sg1000 => "sg1000",
            System::Tdo => "tdo",
            System::Jaguar => "jag",
            System::JaguarCd => "jagcd",
            _ => return None,
        };
        Some(Self {
            system,
            sha1: game.sha1?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MediaSlot {
    Front,
    /// The back of the box, from the index's `back` entry.
    BoxBack,
    Title,
    Screenshot(u8),
}

impl MediaSlot {
    /// The highest screenshot number the library requests.
    pub const SCREENSHOTS: u8 = 5;

    #[must_use]
    pub fn file_stem(self) -> String {
        match self {
            Self::Front => "front".into(),
            Self::BoxBack => "back".into(),
            Self::Title => "title".into(),
            Self::Screenshot(number) => format!("shot-{number}"),
        }
    }

    /// The inverse of [`Self::file_stem`], for stored preferences.
    #[must_use]
    pub fn from_file_stem(stem: &str) -> Option<Self> {
        match stem {
            "front" => Some(Self::Front),
            "back" => Some(Self::BoxBack),
            "title" => Some(Self::Title),
            _ => stem
                .strip_prefix("shot-")?
                .parse::<u8>()
                .ok()
                .filter(|number| (1..=Self::SCREENSHOTS).contains(number))
                .map(Self::Screenshot),
        }
    }

    /// What the picture viewer and the filmstrip call this picture:
    /// "Front cover", "Box back", "Title screen", "Screenshot 2".
    #[must_use]
    pub fn caption(self) -> String {
        match self {
            Self::Front => t!("library-picture-front"),
            Self::BoxBack => t!("library-picture-back"),
            Self::Title => t!("library-picture-title"),
            Self::Screenshot(number) => t!("library-picture-screenshot", index = number),
        }
    }

    /// Box art is painted artwork; title screens and screenshots are pixel
    /// art captured from the machine.
    #[must_use]
    pub const fn variant(self) -> ImageVariant {
        match self {
            Self::Front | Self::BoxBack => ImageVariant::Art,
            Self::Title | Self::Screenshot(_) => ImageVariant::PixelArt,
        }
    }
}

/// How the media worker resizes a picture and how the UI samples it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ImageVariant {
    /// Box art: box-filtered downscale, linear sampling when scaled.
    Art,
    /// Title screens and screenshots: nearest-neighbour downscale so
    /// pixel edges stay sharp, and the native picture is sampled nearest
    /// so the viewer's integer scale shows whole pixels.
    PixelArt,
    /// A blurred and dimmed copy for a screen backdrop, made on the media
    /// worker and sampled linearly.
    BackdropBlur,
}

impl ImageVariant {
    /// The texture filter for this variant. `native` is a picture at its
    /// original dimensions (`MediaKey::height == 0`). Native pictures are
    /// sampled nearest and thumbnails linearly, as before this variant
    /// existed; a backdrop is always linear.
    #[must_use]
    pub fn texture_options(self, native: bool) -> TextureOptions {
        if native && self != Self::BackdropBlur {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        }
    }
}

/// A treatment the worker applies after resizing.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MediaEffect {
    #[default]
    Plain,
    /// Blur and dim for a backdrop ([`ImageVariant::BackdropBlur`]).
    Backdrop,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MediaKey {
    pub game: MediaGame,
    pub slot: MediaSlot,
    pub source: MediaFile,
    /// Zero requests the original at its native dimensions.
    pub height: u16,
    pub effect: MediaEffect,
}

impl MediaKey {
    #[must_use]
    pub fn variant(&self) -> ImageVariant {
        match self.effect {
            MediaEffect::Backdrop => ImageVariant::BackdropBlur,
            MediaEffect::Plain => self.slot.variant(),
        }
    }

    /// The blurred backdrop made from the same picture, `height` pixels
    /// tall. A zero height is raised to one.
    #[must_use]
    pub fn backdrop(&self, height: u16) -> Self {
        Self {
            height: height.max(1),
            effect: MediaEffect::Backdrop,
            ..self.clone()
        }
    }
}

/// The picture a player chose as a game's backdrop. Stored per game by the
/// host; the picture viewer's "Set as backdrop" writes it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BackdropChoice {
    /// The screen's own choice (the title screen, else the front cover).
    #[default]
    Default,
    Slot(MediaSlot),
}

impl BackdropChoice {
    /// The stable config value.
    #[must_use]
    pub fn key(self) -> String {
        match self {
            Self::Default => "default".into(),
            Self::Slot(slot) => slot.file_stem(),
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        if key == "default" {
            Some(Self::Default)
        } else {
            MediaSlot::from_file_stem(key).map(Self::Slot)
        }
    }

    /// The picture the backdrop shows, among the game's `available` ones:
    /// the chosen one while the game still has it, else the title screen,
    /// else the front cover. `None` when the game has neither.
    #[must_use]
    pub fn resolve(self, available: &[MediaSlot]) -> Option<MediaSlot> {
        match self {
            Self::Slot(slot) if available.contains(&slot) => Some(slot),
            _ => [MediaSlot::Title, MediaSlot::Front]
                .into_iter()
                .find(|slot| available.contains(slot)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaRequest {
    pub key: MediaKey,
    pub online: bool,
    /// An ID for the current demand. None means the UI needs no delivery.
    pub need: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MediaPlan {
    pub pinned: Vec<MediaGame>,
    pub requests: Vec<MediaRequest>,
    /// The initial requests serve the selected game's sidebar.
    pub sidebar_pictures: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Asset {
    pub texture: egui::TextureId,
    pub size: egui::Vec2,
    pub opacity: f32,
}

impl Asset {
    pub fn paint(self, painter: &Painter, slot: Rect) {
        let scale = (slot.width() / self.size.x).min(slot.height() / self.size.y);
        let rect = Rect::from_center_size(slot.center(), self.size * scale);
        painter.image(
            self.texture,
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE.gamma_multiply(self.opacity),
        );
    }

    /// Paints the picture over the whole of `slot`, centred, cropping what
    /// does not fit: a backdrop fills its band whatever its shape.
    pub fn paint_fill(self, painter: &Painter, slot: Rect) {
        if self.size.x <= 0. || self.size.y <= 0. {
            return;
        }
        let scale = (slot.width() / self.size.x).max(slot.height() / self.size.y);
        let shown = slot.size() / (self.size * scale);
        painter.image(
            self.texture,
            slot,
            Rect::from_center_size(pos2(0.5, 0.5), shown),
            Color32::WHITE.gamma_multiply(self.opacity),
        );
    }

    /// Width over height, or `None` for an empty picture.
    pub fn aspect(self) -> Option<f32> {
        (self.size.x > 0. && self.size.y > 0.).then_some(self.size.x / self.size.y)
    }
}

/// Paints the texture of `size` over the whole of `slot`, cropping the
/// longer side evenly: the Continue playing shelf's save thumbnails, which
/// are textures of their own rather than an [`Asset`] (UX-C2).
pub(super) fn paint_fill(
    painter: &Painter,
    slot: Rect,
    texture: egui::TextureId,
    size: egui::Vec2,
    tint: Color32,
) {
    if size.x <= 0. || size.y <= 0. || !slot.is_positive() {
        return;
    }
    let picture = size.x / size.y;
    let shape = slot.width() / slot.height();
    let uv = if picture > shape {
        let width = shape / picture;
        Rect::from_min_max(
            pos2((1. - width) / 2., 0.),
            pos2(f32::midpoint(1., width), 1.),
        )
    } else {
        let height = picture / shape;
        Rect::from_min_max(
            pos2(0., (1. - height) / 2.),
            pos2(1., f32::midpoint(1., height)),
        )
    };
    painter.image(texture, slot, uv, tint);
}

/// A grid card's cover on this pass: the picture once it has a texture,
/// and whether a hosted picture is still on its way, which draws a
/// loading placeholder instead of the generated cover (UX-C2).
#[derive(Clone, Copy, Default)]
pub(super) struct CoverArt {
    pub image: Option<Asset>,
    pub loading: bool,
}

pub(super) fn paint_cover(painter: &Painter, rect: Rect, game: &Game, art: Option<Asset>) {
    if art.is_none_or(|image| image.opacity < 1.) {
        cover::placeholder(
            painter,
            rect,
            game.catalogue_system.info().short,
            &game.title,
        );
    }
    if let Some(image) = art {
        image.paint(painter, rect);
    }
}

struct Entry {
    decoded: Arc<ColorImage>,
    texture: Option<TextureHandle>,
    shown_since: Option<f64>,
    last_drawn: u64,
    pool: usize,
}

#[derive(Default)]
pub(super) struct Pictures {
    pub plan: MediaPlan,
    entries: HashMap<MediaKey, Entry>,
    bytes: [usize; 2],
    next_need: u64,
    unavailable: HashSet<MediaKey>,
}

impl Pictures {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = [0; 2];
        self.unavailable.clear();
        for request in &mut self.plan.requests {
            request.need = Some(next_need(&mut self.next_need));
        }
    }

    pub fn unavailable(&self, key: &MediaKey) -> bool {
        self.unavailable.contains(key)
    }

    pub fn mark_unavailable(&mut self, key: &MediaKey, need: u64) -> bool {
        self.plan
            .requests
            .iter()
            .any(|request| request.key == *key && request.need == Some(need))
            && self.unavailable.insert(key.clone())
    }

    pub fn reset_device(&mut self) {
        for entry in self.entries.values_mut() {
            entry.texture = None;
            entry.shown_since = None;
        }
    }

    pub fn receive(&mut self, key: MediaKey, decoded: Arc<ColorImage>) -> bool {
        self.receive_with_budget(key, decoded, TEXTURE_BYTES)
    }

    fn receive_with_budget(
        &mut self,
        key: MediaKey,
        decoded: Arc<ColorImage>,
        limits: [usize; 2],
    ) -> bool {
        let Some(index) = self
            .plan
            .requests
            .iter()
            .position(|request| request.key == key)
        else {
            return false;
        };
        let pool = usize::from(index < self.plan.sidebar_pictures);
        let budget = limits[pool];
        let bytes = decoded.pixels.len() * size_of::<Color32>();
        if bytes > budget || self.entries.contains_key(&key) {
            return false;
        }
        let excess = (self.bytes[pool] + bytes).saturating_sub(budget);
        if excess != 0 && !self.make_room(index, pool, excess) {
            self.plan.requests[index].need = None;
            return false;
        }
        self.plan.requests[index].need = None;
        self.unavailable.remove(&key);
        self.bytes[pool] += bytes;
        self.entries.insert(
            key,
            Entry {
                decoded,
                texture: None,
                shown_since: None,
                last_drawn: 0,
                pool,
            },
        );
        true
    }

    fn make_room(&mut self, index: usize, pool: usize, excess: usize) -> bool {
        // Keep the worker's priority order under pressure. A look-ahead
        // image must never displace an image above it and cause churn.
        let mut candidates: Vec<_> = self
            .plan
            .requests
            .iter()
            .enumerate()
            .skip(index + 1)
            .filter_map(|(index, request)| {
                let entry = self.entries.get(&request.key)?;
                (entry.pool == pool).then_some((
                    index,
                    entry.last_drawn,
                    entry.decoded.pixels.len() * size_of::<Color32>(),
                ))
            })
            .collect();
        if candidates.iter().map(|(_, _, bytes)| *bytes).sum::<usize>() < excess {
            return false;
        }
        candidates.sort_unstable_by_key(|(_, last_drawn, _)| *last_drawn);
        let mut remaining = excess;
        for (index, _, bytes) in candidates {
            let request = &mut self.plan.requests[index];
            self.entries.remove(&request.key);
            self.bytes[pool] -= bytes;
            request.need = Some(next_need(&mut self.next_need));
            self.unavailable.remove(&request.key);
            remaining = remaining.saturating_sub(bytes);
            if remaining == 0 {
                break;
            }
        }
        true
    }

    pub fn prepare(&mut self, ctx: &Context) {
        let pending = self
            .plan
            .requests
            .iter()
            .filter_map(|request| {
                self.entries
                    .get(&request.key)
                    .is_some_and(|entry| entry.texture.is_none())
                    .then_some(&request.key)
            })
            .take(5)
            .cloned()
            .collect::<Vec<_>>();
        for key in pending.iter().take(4) {
            let Some(entry) = self.entries.get_mut(key) else {
                continue;
            };
            let filter = key.variant().texture_options(key.height == 0);
            entry.texture =
                Some(ctx.load_texture(key.slot.file_stem(), (*entry.decoded).clone(), filter));
        }
        if pending.len() > 4 {
            ctx.request_repaint();
        }
    }

    pub fn set_plan(&mut self, mut plan: MediaPlan) {
        let same_requests = self.plan.sidebar_pictures == plan.sidebar_pictures
            && self.plan.requests.len() == plan.requests.len()
            && self
                .plan
                .requests
                .iter()
                .zip(&plan.requests)
                .all(|(old, new)| old.key == new.key && old.online == new.online);
        if same_requests {
            self.plan.pinned = plan.pinned;
            return;
        }
        self.entries.retain(|key, entry| {
            let keep = plan.requests.iter().any(|request| request.key == *key);
            if !keep {
                self.bytes[entry.pool] -= entry.decoded.pixels.len() * size_of::<Color32>();
            }
            keep
        });
        self.unavailable
            .retain(|key| plan.requests.iter().any(|request| request.key == *key));
        for request in &mut plan.requests {
            if self.entries.contains_key(&request.key) {
                request.need = None;
            } else {
                let previous = self
                    .plan
                    .requests
                    .iter()
                    .find(|old| old.key == request.key)
                    .and_then(|old| old.need);
                request.need = Some(previous.unwrap_or_else(|| next_need(&mut self.next_need)));
            }
        }
        self.plan = plan;
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn get(&mut self, ctx: &Context, key: &MediaKey) -> Option<Asset> {
        let entry = self.entries.get_mut(key)?;
        let texture = entry.texture.as_ref()?;
        let time = ctx.input(|input| input.time);
        let shown_since = *entry.shown_since.get_or_insert(time);
        let opacity = ((time - shown_since) / FADE).clamp(0., 1.) as f32;
        if opacity < 1. {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        entry.last_drawn = ctx.cumulative_pass_nr();
        Some(Asset {
            texture: texture.id(),
            size: texture.size_vec2(),
            opacity,
        })
    }
}

fn next_need(sequence: &mut u64) -> u64 {
    *sequence = sequence.wrapping_add(1);
    *sequence
}

impl MediaPlan {
    pub(super) fn pin(&mut self, game: MediaGame) {
        if !self.pinned.contains(&game) {
            self.pinned.push(game);
        }
    }

    pub(super) fn add(&mut self, key: MediaKey, online: bool) {
        if !self.requests.iter().any(|request| request.key == key) {
            self.requests.push(MediaRequest {
                key,
                online,
                need: Some(0),
            });
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn pixel_height(ui: &egui::Ui, height: f32) -> u16 {
    (height * ui.pixels_per_point()).ceil().clamp(0., 1800.) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiBridge, UiInput};

    fn frame(
        bridge: &mut UiBridge,
        pics: &mut Pictures,
        keys: &[MediaKey],
        time: f64,
    ) -> crate::UiFrame {
        let mut frame = bridge.run(
            UiInput {
                size: [720, 480],
                scale: 1.,
                time,
                focused: true,
            },
            [],
            |ui| {
                pics.prepare(ui.ctx());
                for key in keys {
                    let _ = pics.get(ui.ctx(), key);
                }
            },
        );
        frame.textures.clear();
        frame
    }

    fn upload_count(pictures: &Pictures) -> usize {
        pictures
            .entries
            .values()
            .filter(|entry| entry.texture.is_some())
            .count()
    }

    #[test]
    fn library_texture_demand_changes_if_a_picture_leaves_and_returns_between_polls() {
        let key = MediaKey {
            game: MediaGame {
                system: "md",
                sha1: [1; 20],
            },
            slot: MediaSlot::Front,
            source: MediaFile {
                url: "https://example.invalid/1.png".into(),
                sha256: None,
            },
            height: 24,
            effect: MediaEffect::Plain,
        };
        let mut pictures = Pictures::default();
        let mut visible = MediaPlan::default();
        visible.add(key.clone(), true);
        pictures.set_plan(visible.clone());
        let original = pictures.plan.requests[0].need;
        assert!(original.is_some());
        assert!(pictures.receive(key, Arc::new(ColorImage::filled([12, 24], Color32::BLUE))));
        pictures.set_plan(MediaPlan::default());
        pictures.set_plan(visible);
        let returning = pictures.plan.requests[0].need;
        assert!(returning.is_some() && returning != original);
    }

    #[test]
    fn library_texture_budget_eviction_requests_the_evicted_picture_again() {
        let make = |id| MediaKey {
            game: MediaGame {
                system: "md",
                sha1: [id; 20],
            },
            slot: MediaSlot::Front,
            source: MediaFile {
                url: format!("https://example.invalid/{id}.png"),
                sha256: None,
            },
            height: 24,
            effect: MediaEffect::Plain,
        };
        let foreground = make(1);
        let background = make(2);
        let picture = Arc::new(ColorImage::filled([12, 24], Color32::BLUE));
        let budget = [picture.pixels.len() * size_of::<Color32>(); 2];
        let mut pictures = Pictures::default();
        let mut plan = MediaPlan::default();
        plan.add(foreground.clone(), true);
        plan.add(background.clone(), false);
        pictures.set_plan(plan);
        let first = pictures.plan.requests[1].need;
        assert!(pictures.receive_with_budget(background.clone(), Arc::clone(&picture), budget));
        assert_eq!(pictures.plan.requests[1].need, None);
        assert!(pictures.receive_with_budget(foreground, Arc::clone(&picture), budget));
        let retry = pictures.plan.requests[1].need;
        assert!(retry.is_some() && retry != first);
        assert!(!pictures.receive_with_budget(background.clone(), Arc::clone(&picture), budget));
        assert_eq!(pictures.plan.requests[1].need, None);
        let mut plan = MediaPlan::default();
        plan.add(background.clone(), true);
        pictures.set_plan(plan);
        assert!(pictures.plan.requests[0].need.is_some());
        assert!(pictures.receive_with_budget(background, picture, budget));
    }

    #[test]
    fn library_pictures_drain_four_uploads_per_pass_and_stop_repainting_after_the_fade() {
        let keys: Vec<_> = (0..5)
            .map(|id| MediaKey {
                game: MediaGame {
                    system: "md",
                    sha1: [id; 20],
                },
                slot: MediaSlot::Front,
                source: MediaFile {
                    url: format!("https://example.invalid/{id}.png"),
                    sha256: None,
                },
                height: 24,
                effect: MediaEffect::Plain,
            })
            .collect();
        let mut pictures = Pictures::default();
        for key in &keys {
            pictures.plan.add(key.clone(), true);
        }
        let mut bridge = UiBridge::default();
        frame(&mut bridge, &mut pictures, &keys, 0.);
        for key in &keys {
            assert!(pictures.receive(
                key.clone(),
                Arc::new(ColorImage::filled([12, 24], Color32::BLUE))
            ));
        }
        let first = frame(&mut bridge, &mut pictures, &keys, 0.1);
        assert_eq!(upload_count(&pictures), 4);
        assert!(first.repaint_after.is_zero());
        let next = frame(&mut bridge, &mut pictures, &keys, 0.2);
        assert_eq!(upload_count(&pictures), 5);
        assert!(next.repaint_after.is_zero());
        assert!(
            !frame(&mut bridge, &mut pictures, &keys, 0.4)
                .repaint_after
                .is_zero()
        );

        pictures.reset_device();
        frame(&mut bridge, &mut pictures, &keys, 0.6);
        assert_eq!(upload_count(&pictures), 4);
        assert_eq!(pictures.entries.len(), 5);
    }

    #[test]
    fn box_back_is_art_and_every_slot_round_trips_its_stem() {
        assert_eq!(MediaSlot::BoxBack.file_stem(), "back");
        for slot in [
            MediaSlot::Front,
            MediaSlot::BoxBack,
            MediaSlot::Title,
            MediaSlot::Screenshot(1),
            MediaSlot::Screenshot(MediaSlot::SCREENSHOTS),
        ] {
            assert_eq!(MediaSlot::from_file_stem(&slot.file_stem()), Some(slot));
        }
        for stem in ["shot-0", "shot-6", "shot-x", "cart", ""] {
            assert_eq!(MediaSlot::from_file_stem(stem), None, "{stem}");
        }
        assert_eq!(MediaSlot::Front.variant(), ImageVariant::Art);
        assert_eq!(MediaSlot::BoxBack.variant(), ImageVariant::Art);
        assert_eq!(MediaSlot::Title.variant(), ImageVariant::PixelArt);
        assert_eq!(MediaSlot::Screenshot(2).variant(), ImageVariant::PixelArt);
    }

    #[test]
    fn backdrop_keys_are_distinct_requests_sampled_linearly() {
        let key = MediaKey {
            game: MediaGame {
                system: "md",
                sha1: [3; 20],
            },
            slot: MediaSlot::Title,
            source: MediaFile {
                url: "https://example.invalid/title.png".into(),
                sha256: None,
            },
            height: 0,
            effect: MediaEffect::Plain,
        };
        let backdrop = key.backdrop(0);
        assert_eq!(backdrop.height, 1);
        assert_eq!(backdrop.effect, MediaEffect::Backdrop);
        assert_ne!(backdrop, key);
        assert_eq!(key.variant(), ImageVariant::PixelArt);
        assert_eq!(backdrop.variant(), ImageVariant::BackdropBlur);
        // Sampling is unchanged for existing pictures.
        assert_eq!(key.variant().texture_options(true), TextureOptions::NEAREST);
        assert_eq!(key.variant().texture_options(false), TextureOptions::LINEAR);
        assert_eq!(
            ImageVariant::Art.texture_options(true),
            TextureOptions::NEAREST
        );
        assert_eq!(
            ImageVariant::BackdropBlur.texture_options(true),
            TextureOptions::LINEAR
        );
        let mut plan = MediaPlan::default();
        plan.add(key.clone(), true);
        plan.add(key.backdrop(270), true);
        assert_eq!(plan.requests.len(), 2);
    }

    #[test]
    fn backdrop_choice_round_trips_its_config_value() {
        for choice in [
            BackdropChoice::Default,
            BackdropChoice::Slot(MediaSlot::Front),
            BackdropChoice::Slot(MediaSlot::BoxBack),
            BackdropChoice::Slot(MediaSlot::Title),
            BackdropChoice::Slot(MediaSlot::Screenshot(3)),
        ] {
            assert_eq!(BackdropChoice::from_key(&choice.key()), Some(choice));
        }
        assert_eq!(BackdropChoice::default(), BackdropChoice::Default);
        assert_eq!(BackdropChoice::from_key("shot-9"), None);
        assert_eq!(BackdropChoice::from_key("future"), None);
    }

    #[test]
    fn backdrop_choice_falls_back_to_the_title_screen_then_the_cover() {
        let all = [
            MediaSlot::Front,
            MediaSlot::BoxBack,
            MediaSlot::Title,
            MediaSlot::Screenshot(1),
        ];
        let shot = BackdropChoice::Slot(MediaSlot::Screenshot(1));
        assert_eq!(shot.resolve(&all), Some(MediaSlot::Screenshot(1)));
        assert_eq!(
            BackdropChoice::Default.resolve(&all),
            Some(MediaSlot::Title)
        );
        // A chosen picture the game no longer has gives way to the default.
        let gone = BackdropChoice::Slot(MediaSlot::Screenshot(4));
        assert_eq!(gone.resolve(&all), Some(MediaSlot::Title));
        assert_eq!(
            BackdropChoice::Default.resolve(&[MediaSlot::Front, MediaSlot::BoxBack]),
            Some(MediaSlot::Front)
        );
        assert_eq!(BackdropChoice::Default.resolve(&[MediaSlot::BoxBack]), None);
        assert_eq!(shot.resolve(&[]), None);
    }

    #[test]
    fn picture_captions_name_each_slot() {
        assert_eq!(MediaSlot::Front.caption(), "Front cover");
        assert_eq!(MediaSlot::BoxBack.caption(), "Box back");
        assert_eq!(MediaSlot::Title.caption(), "Title screen");
        assert_eq!(MediaSlot::Screenshot(2).caption(), "Screenshot 2");
    }
}
