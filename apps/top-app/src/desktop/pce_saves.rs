// SPDX-License-Identifier: MPL-2.0
//! Import and export of the PC Engine save memories of the running game: CD
//! backup RAM, the Tennokoe 2 bank and the Memory Base 128.

use super::{Desktop, Pending, input};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
use top_i18n::t;
use top_runtime::{Command, PceSaveStore};
use top_ui::{game_list::GameId, shell::PceSave};

pub(super) type Choice = (GameId, PceSave, bool, io::Result<Option<PathBuf>>);

const fn store(save: PceSave) -> PceSaveStore {
    match save {
        PceSave::BackupRam => PceSaveStore::Bram,
        PceSave::TennokoeBank => PceSaveStore::TennokoeBank,
        PceSave::MemoryBase => PceSaveStore::MemoryBase,
    }
}

/// The name offered for an export. It never names one of the live store files.
const fn export_name(save: PceSave) -> &'static str {
    match save {
        PceSave::BackupRam => "pc-engine-backup-ram.srm",
        PceSave::TennokoeBank => "pc-engine-tennokoe-bank.srm",
        PceSave::MemoryBase => "pc-engine-memory-base-128.srm",
    }
}

/// Whether `path` is a store file the running session writes itself. An export
/// there would count as another writer and detach the store.
fn is_live_store(path: &Path, saves: &Path) -> bool {
    let store_file = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|name| {
            name == "pce-tennokoe-bank.srm"
                || name == "pce-memory-base-128.srm"
                || name.starts_with("pce-bram-")
        });
    store_file && path.parent().and_then(|dir| dir.canonicalize().ok()) == saves.canonicalize().ok()
}

fn read_image(path: &Path, len: usize) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let mut actual = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(len);
    if actual == len as u64 {
        file.take(len as u64 + 1).read_to_end(&mut bytes)?;
        actual = bytes.len() as u64;
    }
    if actual != len as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            t!("pce-save-wrong-size", expected = len, actual = actual),
        ));
    }
    Ok(bytes)
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn choose_pce_save(
        &mut self,
        save: PceSave,
        export: bool,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(id) = self
            .game
            .as_ref()
            .filter(|game| game.pce_saves.is_some())
            .map(|game| game.id)
        else {
            return Ok(());
        };
        let send = self.pce_save_choices.0.clone();
        let finished = move |path| {
            let _ = send.send((id, save, export, path));
        };
        if export {
            top_platform_sdl::choose_export(window, export_name(save), "srm", finished)
        } else {
            top_platform_sdl::choose_firmware(window, finished)
        }
    }

    pub(super) fn pce_save_choice(
        &mut self,
        id: GameId,
        save: PceSave,
        export: bool,
        path: PathBuf,
    ) -> io::Result<()> {
        // The dialog is asynchronous: another game may be running by now.
        let Some(game) = self.game.as_mut().filter(|game| game.id == id) else {
            return Ok(());
        };
        let Some((saves, _)) = &game.pce_saves else {
            return Ok(());
        };
        if export {
            if is_live_store(&path, saves) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    t!("pce-save-export-live"),
                ));
            }
            let tag = game.core.send(Command::ExportPceSave(store(save)))?;
            game.pending.insert(tag, Pending::ExportPceSave(path));
        } else {
            let store = store(save);
            let image = read_image(&path, store.byte_len())?;
            let tag = game.core.send(Command::ImportPceSave(store, image))?;
            game.pending.insert(tag, Pending::ImportPceSave);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_names_are_not_live_store_files() {
        let saves = tempfile::tempdir().unwrap();
        for save in PceSave::ALL {
            assert!(!is_live_store(
                &saves.path().join(export_name(save)),
                saves.path()
            ));
        }
        assert!(is_live_store(
            &saves.path().join("pce-bram-pce-super-cd-jp.srm"),
            saves.path()
        ));
        assert!(!is_live_store(
            Path::new("pce-bram-pce-super-cd-jp.srm"),
            saves.path()
        ));
    }

    #[test]
    fn an_import_of_the_wrong_length_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("save.srm");
        fs::write(&path, [0; 16]).unwrap();
        let len = PceSaveStore::Bram.byte_len();
        assert_eq!(
            read_image(&path, len).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        fs::write(&path, vec![7; len]).unwrap();
        assert_eq!(read_image(&path, len).unwrap(), vec![7; len]);
    }
}
