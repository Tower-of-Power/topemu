// SPDX-License-Identifier: MPL-2.0
//! The screen overlay of a running game (ADR-0074): the window that edits it,
//! the file chooser, and the sheets given to the presenter.
//!
//! Only the presenter reads what is made here. No runtime, session or capture
//! learns that there is a sheet.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use top_i18n::t;
use top_runtime::input;
use top_ui::{
    ColorImage, Ui,
    screen_overlay::{
        Overlays, ScreenOverlay, ScreenOverlayAction, ScreenOverlayModel, Sheet, Slot,
    },
};

use super::{Desktop, Running, a5200::read_picture, compare::Compare};

/// The image of a slot as last read.
struct Loaded {
    file: String,
    image: Option<Arc<ColorImage>>,
}

/// The slot that waits for the file chooser, and the game it belongs to.
struct Choice {
    key: String,
    slot: u8,
    answer: mpsc::Receiver<io::Result<Option<PathBuf>>>,
}

/// The window's state. A closed or replaced game starts it over.
#[derive(Default)]
pub(super) struct ScreenOverlayDesk {
    window: ScreenOverlay,
    /// The slot to open the file chooser for.
    wanted: Option<u8>,
    choice: Option<Choice>,
    /// For the game and for the second one of a split screen.
    loaded: [Option<Loaded>; 2],
}

impl ScreenOverlayDesk {
    pub(super) const fn is_open(&self) -> bool {
        self.window.is_open()
    }

    /// The sheet of a slot. The file is read once per choice, and a file that
    /// cannot be read is not tried again.
    fn sheet(&mut self, side: usize, slot: Option<&Slot>) -> Option<Sheet> {
        let loaded = &mut self.loaded[side];
        let Some(slot) = slot else {
            *loaded = None;
            return None;
        };
        if loaded.as_ref().is_none_or(|old| old.file != slot.file) {
            *loaded = Some(Loaded {
                file: slot.file.clone(),
                image: read_picture(Path::new(&slot.file)).map(Arc::new),
            });
        }
        Some(Sheet {
            image: Arc::clone(loaded.as_ref()?.image.as_ref()?),
            look: slot.look,
        })
    }

    /// Draw the window.
    pub(super) fn show(
        &mut self,
        ui: &Ui,
        overlays: Option<&Overlays>,
    ) -> Option<ScreenOverlayAction> {
        let overlays = overlays?;
        let unreadable = overlays.drawn().is_some_and(|slot| {
            self.loaded
                .iter()
                .flatten()
                .any(|loaded| loaded.file == slot.file && loaded.image.is_none())
        });
        self.window.show(
            ui.ctx(),
            &ScreenOverlayModel {
                overlays,
                unreadable,
            },
        )
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// The game whose sheets the window edits: on a split screen, the side
    /// that is played.
    fn overlay_key(&self) -> Option<&str> {
        Compare::active_two(self.compare.as_ref())
            .or(self.game.as_ref())
            .map(|game| game.key.as_str())
    }

    fn overlays_of(&self, key: &str) -> Overlays {
        self.config
            .settings
            .game_options
            .get(key)
            .map(Overlays::read)
            .unwrap_or_default()
    }

    /// The sheets to edit this pass, while the window is open.
    pub(super) fn screen_overlay_model(&self) -> Option<Overlays> {
        if !self.screen_overlay.is_open() {
            return None;
        }
        Some(self.overlays_of(self.overlay_key()?))
    }

    pub(super) fn toggle_screen_overlay(&mut self) {
        let Some(overlays) = self.overlay_key().map(|key| self.overlays_of(key)) else {
            return;
        };
        self.screen_overlay.window.toggle(&overlays);
    }

    /// Give the presenter the sheet of each game on screen.
    pub(super) fn present_screen_overlays(&mut self) {
        let shown = |game: &Running| self.overlays_of(&game.key).drawn().cloned();
        let slots = [
            self.game.as_ref().and_then(shown),
            self.compare
                .as_ref()
                .and_then(|compare| shown(&compare.running)),
        ];
        self.presenter.sheets =
            std::array::from_fn(|side| self.screen_overlay.sheet(side, slots[side].as_ref()));
    }

    /// Act on what the window asked for.
    pub(super) fn handle_screen_overlay(&mut self, action: ScreenOverlayAction) {
        match action {
            ScreenOverlayAction::Choose(slot) => self.screen_overlay.wanted = Some(slot),
            ScreenOverlayAction::Change { overlays, settled } => {
                let Some(key) = self.overlay_key().map(str::to_owned) else {
                    return;
                };
                self.store_overlays(key, &overlays);
                if settled {
                    self.save_config();
                }
            }
        }
    }

    fn store_overlays(&mut self, key: String, overlays: &Overlays) {
        let games = &mut self.config.settings.game_options;
        let options = games.entry(key.clone()).or_default();
        overlays.write(options);
        if options.is_empty() {
            games.remove(&key);
        }
    }

    pub(super) fn choose_overlay(&mut self, key: String, slot: u8, path: &Path) {
        // Settings are text: keep the old file when the name is not.
        let Some(file) = path.to_str() else {
            return self.report(t!("screen-overlay-name"));
        };
        let mut overlays = self.overlays_of(&key);
        overlays.choose(slot, file.into());
        self.store_overlays(key, &overlays);
        // The same name can be a new picture.
        self.screen_overlay.loaded = Default::default();
        self.save_config();
    }

    /// Open the file chooser for a slot and take its answer. Returns whether
    /// the screen needs redrawing.
    pub(super) fn pump_screen_overlay(&mut self, window: &top_platform_sdl::Window) -> bool {
        if let Some(slot) = self.screen_overlay.wanted.take() {
            let Some(key) = self.overlay_key().map(str::to_owned) else {
                return false;
            };
            let (send, answer) = mpsc::channel();
            match top_platform_sdl::choose_picture(window, move |choice| {
                let _ = send.send(choice);
            }) {
                Ok(()) => self.screen_overlay.choice = Some(Choice { key, slot, answer }),
                Err(error) => self.report(error),
            }
            return true;
        }
        let Some(answer) = self
            .screen_overlay
            .choice
            .as_ref()
            .and_then(|choice| choice.answer.try_recv().ok())
        else {
            return false;
        };
        if let Some(Choice { key, slot, .. }) = self.screen_overlay.choice.take() {
            match answer {
                Ok(Some(path)) => self.choose_overlay(key, slot, &path),
                Ok(None) => {}
                Err(error) => self.report(error),
            }
        }
        true
    }
}
