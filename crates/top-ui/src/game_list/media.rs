// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, pos2};

use super::{Game, MediaFile, System, cover};

const TEXTURE_BYTES: [usize; 2] = [96 << 20, 24 << 20];
const FADE: f64 = 0.080;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MediaGame {
    pub system: &'static str,
    pub sha1: [u8; 20],
}

impl MediaGame {
    pub(super) fn from_game(game: &Game) -> Option<Self> {
        let system = match game.catalogue_system {
            System::MegaDrive => "md",
            System::S32x => "32x",
            System::MasterSystem => "sms",
            System::GameGear => "gg",
            System::Sg1000 => "sg1000",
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
    Title,
    Screenshot(u8),
}

impl MediaSlot {
    #[must_use]
    pub fn file_stem(self) -> String {
        match self {
            Self::Front => "front".into(),
            Self::Title => "title".into(),
            Self::Screenshot(number) => format!("shot-{number}"),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MediaKey {
    pub game: MediaGame,
    pub slot: MediaSlot,
    pub source: MediaFile,
    /// Zero requests the original at its native dimensions.
    pub height: u16,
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
            let filter = if key.height == 0 {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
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
}
