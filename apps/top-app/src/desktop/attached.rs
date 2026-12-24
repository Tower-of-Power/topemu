// SPDX-License-Identifier: MPL-2.0
//! The "Attached" group of a game's page, and what the player can do when an
//! attached file is gone (ADR-0066 §2.8, B5 to B7).
//!
//! The choice is a setting of the game and takes effect at the next start. A
//! file is read and hashed on a worker.

use std::{
    collections::HashMap,
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use top_content::{Locator, Source};
use top_runtime::{
    attachment::{Attachment, digest_text, read_image},
    config::Config,
    input::InputProvider,
};
use top_ui::game_list::{AttachChoice, AttachedSlot, GameId};

use super::{Desktop, FileChoice};
use crate::{
    attached::{Candidates, Slot, slots},
    library::Listed,
    load_error::Problem,
};

/// What a dialog about attached media can do.
pub(super) struct Action {
    pub key: String,
    pub slots: Vec<&'static Slot>,
    pub locator: Locator,
    /// Another file can help. A console without the slot takes none.
    pub choose: bool,
}

/// The slot that takes the next file.
pub(super) struct Target {
    /// The settings key of the game, or the file to compute it from.
    pub(super) game: Result<String, Source>,
    pub(super) slot: &'static Slot,
    /// Start this once the file is attached.
    pub(super) start: Option<Locator>,
}

type Attached = Result<(String, Attachment), Problem>;

#[derive(Default)]
pub(super) struct State {
    /// A dialog asked for a file. The picker opens on the next pass that has
    /// the window.
    pub(super) wanted: Option<Target>,
    picker: Option<(Target, Receiver<FileChoice>)>,
    /// The file being read, and what to start after it.
    work: Option<(Option<Locator>, Receiver<Attached>)>,
}

impl State {
    /// Another start comes first: what is being chosen is still attached, and
    /// starts nothing.
    pub(super) fn forget_start(&mut self) {
        self.wanted = None;
        if let Some((target, _)) = &mut self.picker {
            target.start = None;
        }
        if let Some((start, _)) = &mut self.work {
            *start = None;
        }
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// The slots of a listed game, with what is in each.
    pub(super) fn attached_slots(
        &self,
        id: GameId,
        game: &Listed,
        titles: &HashMap<String, String>,
    ) -> Vec<AttachedSlot> {
        let slots = slots(game.family);
        if slots.is_empty() || game.disc.is_some() {
            return Vec::new();
        }
        let local = self.library_data.local(id);
        slots
            .iter()
            .map(|slot| {
                let stored = local.as_ref().map_or(Ok(None), |local| {
                    Attachment::stored(&self.config.settings, &local.save_key, slot.role)
                });
                let current =
                    match stored {
                        Ok(None) => None,
                        Ok(Some(attachment)) => {
                            let digest = digest_text(&attachment.medium);
                            Some(titles.get(&digest).cloned().unwrap_or_else(|| {
                                attachment.hint.map_or(digest, |hint| hint.title())
                            }))
                        }
                        Err(_) => Some(self.bridge.locale().t("library-attached-unknown")),
                    };
                AttachedSlot {
                    label: slot.label,
                    current,
                }
            })
            .collect()
    }

    /// The titles of the library's files by digest, for the names of what is
    /// attached. Empty while nothing is attached to any game.
    pub(super) fn attached_titles(&self) -> HashMap<String, String> {
        if Attachment::media(&self.config.settings).next().is_none() {
            return HashMap::new();
        }
        self.library
            .listed()
            .into_iter()
            .filter_map(|(id, game)| {
                let local = self.library_data.local(id)?;
                Some((local.save_key.to_string(), game.title()))
            })
            .collect()
    }

    /// Where the library has files that may be a medium attached to a game: by
    /// their hash, or by their size while the hash is not known yet.
    pub(super) fn attached_candidates(&self) -> Candidates {
        let mut candidates = Candidates::new();
        for medium in Attachment::media(&self.config.settings) {
            let digest = digest_text(&medium);
            candidates.entry(medium.digest).or_insert_with(|| {
                self.library
                    .listed()
                    .into_iter()
                    .filter(|(id, game)| match self.library_data.local(*id) {
                        Some(local) => *local.save_key == *digest,
                        None => game.size == medium.size,
                    })
                    .map(|(_, game)| game.source.clone())
                    .collect()
            });
        }
        candidates
    }

    /// The player chose what goes in a slot of a listed game.
    pub(super) fn attach(
        &mut self,
        id: GameId,
        index: usize,
        choice: AttachChoice,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(game) = self.library.game_of(id) else {
            return Ok(());
        };
        let Some(slot) = slots(game.family).get(index) else {
            return Ok(());
        };
        let local = self.library_data.local(id);
        let target = Target {
            game: local.map_or_else(
                || Err(game.source.clone()),
                |local| Ok(local.save_key.to_string()),
            ),
            slot,
            start: None,
        };
        match choice {
            AttachChoice::Game(other) => {
                let Some(source) = self.library.source_of(other).cloned() else {
                    return Ok(());
                };
                self.read_attached(target, source)
            }
            AttachChoice::File => self.choose_attached(target, window),
            AttachChoice::Nothing => {
                if let Ok(key) = target.game {
                    self.edit_attached(|config| Attachment::remove(config, &key, slot.role))?;
                }
                Ok(())
            }
        }
    }

    /// "Choose the file" in the dialog of a refused start.
    pub(super) fn replace_attached(&mut self, action: Action) {
        self.attach.wanted = action.slots.first().map(|slot| Target {
            game: Ok(action.key),
            slot,
            start: Some(action.locator),
        });
    }

    /// "Start without it": the slots are emptied, as on the game's page.
    pub(super) fn start_without_attached(&mut self, action: &Action) {
        let emptied = self.edit_attached(|config| {
            action.slots.iter().fold(false, |changed, slot| {
                Attachment::remove(config, &action.key, slot.role) || changed
            })
        });
        match emptied {
            Ok(_) => self.request_open_source(&action.locator),
            Err(error) => self.report(error),
        }
    }

    /// Open the picker a dialog asked for.
    pub(super) fn open_attached_picker(&mut self, window: &top_platform_sdl::Window) {
        if let Some(target) = self.attach.wanted.take()
            && let Err(error) = self.choose_attached(target, window)
        {
            self.report(error);
        }
    }

    fn choose_attached(
        &mut self,
        target: Target,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let (send, receive) = mpsc::channel();
        // Without a filter: each family has its own extensions.
        top_platform_sdl::choose_firmware(window, move |choice| {
            let _ = send.send(choice);
        })?;
        self.attach.picker = Some((target, receive));
        Ok(())
    }

    pub(super) fn read_attached(&mut self, target: Target, source: Source) -> io::Result<()> {
        let config = self.config.settings.clone();
        let folders = self.folders.clone();
        let wake = self.frame_wake.clone();
        let (send, receive) = mpsc::channel();
        let Target { game, slot, start } = target;
        thread::Builder::new()
            .name("attached medium".into())
            .spawn(move || {
                if send
                    .send(read(&config, &folders, game, slot, &source))
                    .is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        self.attach.work = Some((start, receive));
        Ok(())
    }

    pub(super) fn poll_attached(&mut self) -> bool {
        let mut changed = false;
        if let Some((_, receive)) = &self.attach.picker {
            let choice = match receive.try_recv() {
                Ok(choice) => Some(choice),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Ok(None)),
            };
            if let Some(choice) = choice {
                changed = true;
                let (target, _) = self.attach.picker.take().expect("polled picker");
                let read = match choice {
                    Ok(Some(path)) => self.read_attached(target, Source::file(path)),
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                };
                if let Err(error) = read {
                    self.report(error);
                }
            }
        }
        let Some((_, receive)) = &self.attach.work else {
            return changed;
        };
        let read = match receive.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return changed,
            Err(TryRecvError::Disconnected) => Err(Problem::worker_stopped(None)),
        };
        let (start, _) = self.attach.work.take().expect("polled work");
        let stored = match read {
            Ok((key, attachment)) => self.edit_attached(|config| attachment.store(config, &key)),
            Err(problem) => Err(io::Error::other(problem.message_in(&self.bridge.locale()))),
        };
        match stored {
            Ok(_) => {
                if let Some(locator) = start {
                    self.request_open_source(locator);
                }
            }
            Err(error) => self.report(error),
        }
        true
    }

    /// Change what is attached and save it. Returns whether something changed.
    pub(super) fn edit_attached(
        &mut self,
        edit: impl FnOnce(&mut Config) -> bool,
    ) -> io::Result<bool> {
        let previous = self.config.settings.game_options.clone();
        if !edit(&mut self.config.settings) {
            return Ok(false);
        }
        if let Err(error) = self.config.save() {
            self.config.settings.game_options = previous;
            return Err(error);
        }
        self.invalidate_library_details();
        self.publish_library();
        Ok(true)
    }
}

/// Read a file for a slot, on the worker.
#[allow(clippy::result_large_err)] // Cold path, once per choice.
fn read(
    config: &Config,
    folders: &crate::folders::Folders,
    game: Result<String, Source>,
    slot: &Slot,
    source: &Source,
) -> Attached {
    let failed = |error: io::Error| Problem::new(error.to_string(), "Attached medium");
    let key = match game {
        Ok(key) => key,
        Err(game) => {
            let (console, _) =
                crate::launch::settings_key(config, folders, game, None).map_err(failed)?;
            console.key
        }
    };
    let found = read_image(slot.role, source).map_err(failed)?;
    slot.check(&found.payload)?;
    Ok((key, Attachment::new(found.medium, &found.source)))
}
