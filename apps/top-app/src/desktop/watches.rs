// SPDX-License-Identifier: MPL-2.0
//! The debugger's RAM watch list, kept for each game beside its savestates.
//!
//! The file holds the list in the text form that the panel copies and imports.
//! It is read when a game starts and written when the game closes, only if the
//! user changed the list. An empty list removes the file.

use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use top_runtime::atomic_replace;
use top_ui::shell::SlotNumber;

use super::{Desktop, input};

/// A list of 64 full rows is far below this.
const MAX_FILE: u64 = 64 * 1024;

/// The list's file: the savestates' name without the slot.
fn file(slot_one: &Path) -> Option<PathBuf> {
    let name = slot_one.file_name()?.to_str()?;
    let stem = name.strip_suffix(".slot1.state")?;
    Some(slot_one.with_file_name(format!("{stem}.watch.txt")))
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::metadata(path) {
        Ok(data) if data.len() > MAX_FILE => Err(ErrorKind::FileTooLarge.into()),
        Ok(_) => fs::read_to_string(path).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    if !text.is_empty() {
        return atomic_replace(path, text.as_bytes());
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    fn watch_file(&self) -> Option<PathBuf> {
        let first = SlotNumber::new(1)?;
        file(&self.game.as_ref()?.slot_path(first))
    }

    pub(super) fn read_watch_list(&mut self) {
        let Some(path) = self.watch_file() else {
            return;
        };
        match read(&path) {
            Ok(text) => self.debugger.restore_watch_list(text.unwrap_or_default()),
            Err(error) => self.report(format!("Could not read the RAM watch list: {error}")),
        }
    }

    pub(super) fn keep_watch_list(&mut self) {
        let Some(path) = self.watch_file() else {
            return;
        };
        if let Some(text) = self.debugger.changed_watch_list()
            && let Err(error) = write(&path, &text)
        {
            self.report(format!("Could not save the RAM watch list: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_sits_beside_the_savestates_and_an_empty_one_leaves_no_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory.path().join("game.v2.slot1.state")).unwrap();
        assert_eq!(path, directory.path().join("game.v2.watch.txt"));
        assert_eq!(file(Path::new("game.state")), None);

        assert_eq!(read(&path).unwrap(), None);
        write(&path, "").unwrap();
        write(&path, "WRAM\t$7\t8\tlittle\tunsigned\tlives\n").unwrap();
        assert!(read(&path).unwrap().unwrap().starts_with("WRAM"));
        write(&path, "").unwrap();
        assert_eq!(read(&path).unwrap(), None);
    }
}
