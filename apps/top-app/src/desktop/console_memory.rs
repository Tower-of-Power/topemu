// SPDX-License-Identifier: MPL-2.0
//! The memories that a console keeps for all its games: the list in the
//! library's Saves tab and the factory reset (ADR-0070 §2.9).
//!
//! The list comes from what a family declares. A console that is switched on
//! holds its files, so a reset then asks to close the game first.

use std::{io, path::PathBuf};

use top_content::Family;
use top_host_api::{SaveDecl, saves::SaveOwner};
use top_i18n::t;
use top_runtime::{
    config::Config,
    family::runtime,
    save_media,
    save_names::{Holder, SaveFiles, save_files},
};
use top_ui::{
    console_memory::Memory,
    game_list::GameId,
    settings::{DataFolder, option_text::keyed},
};

use super::{Desktop, input};
use crate::folders::Folders;

/// The memories of the console that runs a game.
pub(super) struct Memories {
    family: Family,
    decls: &'static [SaveDecl],
    /// The name of the console that the settings choose.
    console: &'static str,
    folder: PathBuf,
}

impl Memories {
    pub(super) fn new(
        family: Family,
        key: &str,
        folders: &Folders,
        config: &Config,
    ) -> Option<Self> {
        let runtime = runtime(family)?;
        Some(Self {
            family,
            decls: runtime.saves(),
            console: runtime.console(config, key),
            folder: folders.path(DataFolder::Saves, config),
        })
    }

    fn files(&self) -> impl Iterator<Item = (&'static SaveDecl, SaveFiles)> {
        self.decls.iter().enumerate().filter_map(|(row, decl)| {
            if decl.owner != SaveOwner::Console {
                return None;
            }
            let holder = Holder::Console(self.console);
            let files = save_files(self.family.key(), self.decls, row, holder);
            Some((decl, files.ok()?))
        })
    }

    pub(super) fn rows(&self) -> Vec<Memory> {
        self.files()
            .map(|(decl, files)| Memory {
                label: keyed(
                    "console-memory",
                    &format!("{}-{}", self.family.key(), decl.key),
                    decl.label,
                ),
                saved: files
                    .memory
                    .is_some_and(|name| self.folder.join(name).is_file()),
            })
            .collect()
    }

    /// The next start has this memory as new. A copy goes to the backups.
    pub(super) fn reset(&self, index: usize) -> io::Result<()> {
        let Some((_, files)) = self.files().nth(index) else {
            return Ok(());
        };
        match save_media::reset(&self.folder, &files) {
            Err(error) if error.kind() == io::ErrorKind::ResourceBusy => {
                Err(io::Error::new(error.kind(), t!("console-memory-in-use")))
            }
            done => done.map(drop),
        }
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn reset_console_memory(&mut self, id: GameId, index: usize) -> io::Result<()> {
        let config = &self.config.settings;
        let memories = self.library.game_of(id).and_then(|game| {
            let local = self.library_data.local(id)?;
            Memories::new(game.family?, &local.save_key, &self.folders, config)
        });
        let Some(memories) = memories else {
            return Ok(());
        };
        let done = memories.reset(index);
        self.invalidate_library_details();
        done?;
        self.notify(t!("console-memory-done"), 4.);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings choose the console, and a reset leaves the other one alone.
    #[test]
    fn a_reset_takes_the_memory_of_the_chosen_console_only() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();
        let of =
            |config: &Config| Memories::new(Family::Gamecom, "game", &folders, config).unwrap();
        let saved = |config: &Config| {
            let rows = of(config).rows();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].label, "Console memory");
            rows[0].saved
        };
        let folder = folders.path(DataFolder::Saves, &config);
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!saved(&config));
        for model in ["original", "pocket-pro"] {
            let name = format!("gamecom-extended-ram-{model}.sav");
            std::fs::write(folder.join(name), [1; 0x2000]).unwrap();
        }
        assert!(saved(&config));

        // A console that is on holds the file.
        let memories = of(&config);
        let (_, files) = memories.files().next().unwrap();
        let mut store = save_media::SaveStore::open(folder.clone()).unwrap();
        let size = save_media::FileSize::Exactly(0x2000);
        let id = top_session::gamecom::EXTENDED_RAM;
        store.attach(id, &files, size).unwrap();
        let refused = memories.reset(0).unwrap_err().to_string();
        assert!(refused.contains("Close the game"), "{refused}");
        assert!(saved(&config));
        drop(store);

        of(&config).reset(0).unwrap();
        assert!(!saved(&config));
        let copies = std::fs::read_dir(folder.join("backups")).unwrap();
        assert_eq!(copies.count(), 1);

        let options = &mut config.options;
        options.insert(top_session::GAMECOM_MODEL_KEY.into(), "pocket_pro".into());
        assert!(saved(&config), "the other console keeps its own");
        assert!(
            Memories::new(Family::VirtualBoy, "game", &folders, &config)
                .is_none_or(|vb| vb.rows().is_empty())
        );
    }
}
