// SPDX-License-Identifier: MPL-2.0
//! Desktop management of the Jaguar's save images: which files the settings
//! page's game or console uses, and copying, replacing and deleting them.

use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::mpsc,
};

use top_i18n::t;
use top_runtime::{atomic_replace, input::InputProvider};
use top_ui::{
    game_list::System,
    jag_saves::{Action, Model, Store},
};

use super::Desktop;
use crate::launch::jag;

/// The largest image the console keeps: the Memory Track flash.
const LARGEST: u64 = 128 * 1024;

/// The stores of one game or CD unit.
struct Image {
    name: String,
    path: PathBuf,
    /// The lengths the console takes.
    lengths: Vec<usize>,
    /// Shared by every Jaguar CD game.
    cd_unit: bool,
}

#[derive(Clone, Copy)]
enum Pick {
    Export,
    Import,
}

/// The native file chooser's answer, once the player gives one.
type Choosing = mpsc::Receiver<io::Result<Option<PathBuf>>>;

#[derive(Default)]
pub(super) struct Manager {
    images: Vec<Image>,
    open: bool,
    empty: Option<String>,
    message: Option<(String, bool)>,
    confirm: Option<usize>,
    pick: Option<(Pick, usize)>,
    chosen: Option<(Pick, usize, Choosing)>,
}

/// The copy kept when an image is replaced or deleted.
fn backup(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.into()
}

/// Replace `target` with the image in `source`, keeping the old one.
fn import(source: &Path, target: &Path, lengths: &[usize]) -> io::Result<()> {
    let file = fs::File::open(source)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(t!("jaguar-bios-not-a-file")));
    }
    let mut bytes = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut bytes)?;
    // An image already there fixes the size.
    let current = fs::metadata(target)
        .ok()
        .and_then(|meta| usize::try_from(meta.len()).ok());
    let fits = match current {
        Some(len) => bytes.len() == len,
        None => lengths.contains(&bytes.len()),
    };
    if !fits {
        let expected = current.map_or_else(
            || {
                lengths
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            |len| len.to_string(),
        );
        return Err(io::Error::other(t!(
            "jag-saves-wrong-size",
            expected = expected,
            found = bytes.len().to_string()
        )));
    }
    if current.is_some() {
        fs::copy(target, backup(target))?;
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_replace(target, &bytes)
}

/// Write a copy of `source` to `target`, which must not exist.
fn export(source: &Path, target: &Path) -> io::Result<()> {
    super::tdo_nvram::export_new(target, &fs::read(source)?)
}

fn delete(path: &Path) -> io::Result<()> {
    fs::rename(path, backup(path))
}

impl Manager {
    pub(super) const fn is_open(&self) -> bool {
        self.open
    }

    fn finish(&mut self, result: io::Result<()>, done: &str) {
        self.message = Some(match result {
            Ok(()) => (t!(done), false),
            Err(error) => (error.to_string(), true),
        });
    }

    /// Act on a finished file chooser.
    fn answer(&mut self) {
        let Some(answer) = self
            .chosen
            .as_ref()
            .and_then(|(.., receive)| receive.try_recv().ok())
        else {
            return;
        };
        let Some((pick, index, _)) = self.chosen.take() else {
            return;
        };
        let Some(image) = self.images.get(index) else {
            return;
        };
        match answer {
            Ok(Some(path)) => match pick {
                Pick::Export => {
                    let result = export(&image.path, &path);
                    self.finish(result, "jag-saves-exported");
                }
                Pick::Import => {
                    let result = import(&path, &image.path, &image.lengths);
                    self.finish(result, "jag-saves-imported");
                }
            },
            Ok(None) => {}
            Err(error) => self.message = Some((error.to_string(), true)),
        }
    }

    /// `busy` says, per store, whether a running game holds it.
    pub(super) fn show(&mut self, ui: &top_ui::Ui, busy: &[bool]) {
        self.answer();
        if !self.open {
            return;
        }
        let stores: Vec<_> = self
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| Store {
                name: image.name.clone(),
                path: image.path.display().to_string(),
                bytes: fs::metadata(&image.path).ok().map(|meta| meta.len()),
                in_use: busy.get(index).copied().unwrap_or(false),
            })
            .collect();
        let action = top_ui::jag_saves::draw(
            ui,
            &Model {
                stores: &stores,
                empty: self.empty.as_deref(),
                message: self.message.as_ref().map(|(text, _)| text.as_str()),
                failed: self.message.as_ref().is_some_and(|&(_, failed)| failed),
            },
            &mut self.open,
            &mut self.confirm,
        );
        match action {
            Some(Action::Reload) => {
                self.message = None;
                self.confirm = None;
            }
            Some(Action::Export(index)) if self.chosen.is_none() => {
                self.pick = Some((Pick::Export, index));
            }
            Some(Action::Import(index)) if self.chosen.is_none() => {
                self.pick = Some((Pick::Import, index));
            }
            Some(Action::Delete(index)) => {
                if let Some(image) = self.images.get(index)
                    && !busy.get(index).copied().unwrap_or(false)
                {
                    let result = delete(&image.path);
                    self.finish(result, "jag-saves-deleted");
                }
            }
            _ => {}
        }
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// List the images of the settings page's game, or of the CD unit on the
    /// Jaguar CD page.
    pub(super) fn open_jag_saves(&mut self) {
        let key = self.settings_window.game().map(str::to_owned);
        let cd = key.as_deref().map_or_else(
            || self.selected_settings_system() == Some(System::JaguarCd),
            jag::cd_game_key,
        );
        let mut manager = Manager {
            open: true,
            ..Manager::default()
        };
        if cd {
            let [_, unit, track] = jag::cd_save_paths(
                &self.config.settings,
                &self.folders,
                key.as_deref().unwrap_or_default(),
            );
            manager.images = vec![Image {
                name: t!("jag-saves-cd-eeprom"),
                path: unit,
                lengths: vec![128],
                cd_unit: true,
            }];
            // A store the session would not open is not offered: an import
            // would go unread.
            if jag::memory_track_fitted(&self.config.settings, key.as_deref().unwrap_or_default()) {
                manager.images.push(Image {
                    name: t!("jag-saves-memory-track"),
                    path: track,
                    lengths: vec![usize::try_from(LARGEST).unwrap_or(usize::MAX)],
                    cd_unit: true,
                });
            } else {
                manager.empty = Some(t!("jag-saves-no-memory-track"));
            }
        } else if let Some(key) = key {
            match self.jag_cartridge_save(&key) {
                Ok(Some(image)) => manager.images = vec![image],
                Ok(None) => manager.empty = Some(t!("jag-saves-none")),
                Err(error) => manager.message = Some((error.to_string(), true)),
            }
        } else {
            manager.empty = Some(t!("jag-saves-choose-game"));
        }
        self.jag_saves = manager;
    }

    fn jag_cartridge_save(&self, key: &str) -> io::Result<Option<Image>> {
        let source = self
            .known
            .get(key)
            .ok_or_else(|| io::Error::other(t!("jag-saves-choose-game")))?;
        let (bytes, source) = crate::launch::read(source)?;
        let Some(length) = jag::eeprom_len(&self.config.settings, key, &bytes, &source) else {
            return Ok(None);
        };
        let files = self
            .folders
            .game(&self.config.settings, key, Some(&source.title()))?;
        Ok(Some(Image {
            name: t!("jag-saves-cartridge"),
            path: files.save,
            lengths: vec![length],
            cd_unit: false,
        }))
    }

    /// Whether a running game holds each listed image.
    pub(super) fn jag_saves_in_use(&self) -> Vec<bool> {
        let running: Vec<_> = self
            .game
            .iter()
            .chain(self.compare.iter().map(super::compare::Compare::running))
            .collect();
        self.jag_saves
            .images
            .iter()
            .map(|image| {
                running.iter().any(|game| {
                    game.files.save == image.path || image.cd_unit && jag::cd_game_key(&game.key)
                })
            })
            .collect()
    }

    /// # Errors
    /// Reports an unavailable native file chooser.
    pub(super) fn pick_jag_save(&mut self, window: &top_platform_sdl::Window) -> io::Result<()> {
        let Some((pick, index)) = self.jag_saves.pick.take() else {
            return Ok(());
        };
        let Some(image) = self.jag_saves.images.get(index) else {
            return Ok(());
        };
        let (send, receive) = mpsc::channel();
        let finished = move |result| {
            let _ = send.send(result);
        };
        match pick {
            Pick::Export => {
                let name = image.path.file_name().map_or_else(
                    || "jaguar-save.srm".into(),
                    |name| name.to_string_lossy().into_owned(),
                );
                top_platform_sdl::choose_export(window, &name, "srm", finished)?;
            }
            Pick::Import => top_platform_sdl::choose_firmware(window, finished)?,
        }
        self.jag_saves.chosen = Some((pick, index, receive));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_or_deleting_an_image_keeps_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cart.srm");
        let source = dir.path().join("new.bin");
        fs::write(&target, [1; 128]).unwrap();
        fs::write(&source, [2; 256]).unwrap();
        assert!(import(&source, &target, &[128, 256]).is_err());
        assert_eq!(fs::read(&target).unwrap(), [1; 128]);
        fs::write(&source, [2; 128]).unwrap();
        import(&source, &target, &[128]).unwrap();
        assert_eq!(fs::read(&target).unwrap(), [2; 128]);
        assert_eq!(fs::read(backup(&target)).unwrap(), [1; 128]);
        delete(&target).unwrap();
        assert!(!target.exists());
        assert_eq!(fs::read(backup(&target)).unwrap(), [2; 128]);
    }

    #[test]
    fn a_new_image_needs_a_length_the_console_takes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cart.srm");
        let source = dir.path().join("new.bin");
        fs::write(&source, [3; 100]).unwrap();
        assert!(import(&source, &target, &[128]).is_err());
        assert!(!target.exists());
    }
}
