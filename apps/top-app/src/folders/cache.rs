// SPDX-License-Identifier: MPL-2.0
//! The files that the app can make again, and their way out of the data
//! folder.
//!
//! A cloud service can synchronise the data folder. The list of the library,
//! the covers and the identities of discs then went up to it with every change
//! and were sometimes only there, so that a start had to download them. They
//! belong to this machine, in the folder the system has for that. An earlier
//! version left them in the data folder: [`OldCache`] brings them over once.
//!
//! What is on the disk is moved. A file that is only in the cloud is removed
//! and made again later, because to move it means to download it. The
//! exceptions are the small indexes that took a reading of every game to make.
//! Only names of [`ENTRIES`] are touched: a file of the player that is in the
//! old folder stays there, and the folder with it.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use tempfile::NamedTempFile;
use top_content::firmware::identity::is_cloud_only;

use super::Folders;

pub(crate) const LIBRARY: &str = "library.json";
pub(crate) const HASHES: &str = "library-hashes";
pub(crate) const GAMES: &str = "games";
pub(crate) const MEDIA: &str = "media";
pub(crate) const NEOGEO_MUSIC: &str = "neogeo-music";
pub(crate) const LD_ROM2: &str = "ld-rom2";
pub(crate) const MEGA_LD: &str = "mega-ld";
pub(crate) const DISC_IDENTITIES: &str = "disc-identities";
pub(crate) const BADGES: &str = "ra_badges";

/// The folder inside the data folder that held most of them.
const OLD_FOLDER: &str = "Cache";

/// Each name, and whether it is worth a download. The library needs the first
/// two, so they are moved before it is read.
const ENTRIES: [(&str, bool); 9] = [
    (LIBRARY, true),
    (HASHES, true),
    (DISC_IDENTITIES, true),
    (GAMES, false),
    (MEDIA, false),
    (NEOGEO_MUSIC, false),
    (LD_ROM2, false),
    (MEGA_LD, false),
    (BADGES, false),
];
const FOR_THE_LIBRARY: usize = 2;

/// Where `name` is in the data folder at `root`.
fn old_place(root: &Path, name: &str) -> PathBuf {
    if matches!(name, DISC_IDENTITIES | BADGES) {
        root.join(name)
    } else {
        root.join(OLD_FOLDER).join(name)
    }
}

impl Folders {
    /// Keep what the app can make again in `cache`. Without one it stays in
    /// the data folder, as an isolated run and the tests have it.
    pub(crate) fn with_cache(mut self, cache: Option<PathBuf>) -> Self {
        self.cache = cache;
        self
    }

    /// The place of `name`, one of the names of this module.
    pub(crate) fn cache(&self, name: &str) -> PathBuf {
        match &self.cache {
            Some(cache) => cache.join(name),
            None => old_place(self.root(), name),
        }
    }

    /// Where to read `file`, which is the list of the library or is in
    /// [`HASHES`]: in its old place while it could not be moved.
    pub(crate) fn where_cached(&self, file: &Path) -> PathBuf {
        if let Some(cache) = &self.cache
            && let Ok(name) = file.strip_prefix(cache)
            && !file.exists()
        {
            let old = self.root().join(OLD_FOLDER).join(name);
            if old.is_file() {
                return old;
            }
        }
        file.to_owned()
    }

    /// What an earlier version may have left in the data folder.
    pub(crate) fn old_cache(&self) -> Option<OldCache> {
        Some(OldCache {
            root: self.root().to_owned(),
            cache: self.cache.clone()?,
        })
    }
}

/// The files that the app can make again, in the data folder of an earlier
/// version.
#[derive(Clone, Debug)]
pub(crate) struct OldCache {
    root: PathBuf,
    cache: PathBuf,
}

impl OldCache {
    /// Bring over what lists the library, so that it is not scanned again.
    pub(crate) fn move_library(&self) -> io::Result<()> {
        self.move_entries(&ENTRIES[..FOR_THE_LIBRARY])
    }

    /// Bring over everything and remove the old folder.
    pub(crate) fn move_all(&self) -> io::Result<()> {
        let moved = self.move_entries(&ENTRIES);
        let old = self.root.join(OLD_FOLDER);
        // The Finder writes this file in a folder it has shown.
        let _ = fs::remove_file(old.join(".DS_Store"));
        // It stays while it holds something else.
        let _ = fs::remove_dir(old);
        moved
    }

    /// One file that cannot be moved does not keep the others.
    fn move_entries(&self, entries: &[(&str, bool)]) -> io::Result<()> {
        let mut result = Ok(());
        for (name, download) in entries {
            let from = old_place(&self.root, name);
            let to = self.cache.join(name);
            // The player can have pointed the data folder or a link at it.
            let same = matches!(
                (from.canonicalize(), to.canonicalize()),
                (Ok(from), Ok(to)) if from == to
            );
            if !same {
                result = result.and(bring(&from, &to, *download));
            }
        }
        result
    }
}

/// Move a file or a folder. What is at `to` already is newer and stays.
fn bring(from: &Path, to: &Path, download: bool) -> io::Result<()> {
    let meta = match fs::symlink_metadata(from) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if meta.is_symlink() {
        // The player put it there. Where it points to is not ours.
        return Ok(());
    }
    if meta.is_dir() {
        let mut result = Ok(());
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            result = result.and(bring(&entry.path(), &to.join(entry.file_name()), download));
        }
        return result.and_then(|()| fs::remove_dir(from));
    }
    let cloud = is_cloud_only(from, &meta);
    if (cloud && !download) || to.try_exists()? {
        return fs::remove_file(from);
    }
    fs::create_dir_all(to.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    // A link to a file that is only in the cloud would not bring its bytes.
    let linked = if cloud {
        Err(io::ErrorKind::Unsupported.into())
    } else {
        fs::hard_link(from, to)
    };
    // The cache can be on another disk, or on one without links.
    let placed = match linked {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => copy_new(from, to),
        linked => linked,
    };
    match placed {
        // A worker wrote a newer one in the meantime.
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => fs::remove_file(from),
    }
}

/// Copy `from` to a name that is free, and show the copy when it is whole.
fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let folder = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut copy = NamedTempFile::new_in(folder)?;
    io::copy(&mut fs::File::open(from)?, &mut copy)?;
    copy.persist_noclobber(to).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{CLOUD_FOLDER, use_test_cloud};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn without_a_machine_folder_everything_stays_in_the_data_folder() {
        let folders = Folders::legacy("data".into());
        assert_eq!(
            folders.cache(LIBRARY),
            Path::new("data").join("Cache").join("library.json")
        );
        assert_eq!(
            folders.cache(DISC_IDENTITIES),
            Path::new("data").join("disc-identities")
        );
        assert!(folders.old_cache().is_none());
        let folders = folders.with_cache(Some("machine".into()));
        for (name, _) in ENTRIES {
            assert_eq!(folders.cache(name), Path::new("machine").join(name));
        }
    }

    #[test]
    fn the_old_files_move_once_and_the_old_folder_goes() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("data");
        let machine = scratch.path().join("machine");
        let folders = Folders::legacy(root.clone()).with_cache(Some(machine.clone()));
        for (name, _) in ENTRIES {
            let old = old_place(&root, name);
            if name == LIBRARY {
                write(&old, name);
            } else {
                write(&old.join("deep").join("file"), name);
            }
        }
        write(&root.join("Cache/.DS_Store"), "a view");
        write(&root.join("Saves/game.srm"), "a save");
        // What this version has made already is newer.
        write(&machine.join("media/deep/file"), "newer");

        let old = folders.old_cache().unwrap();
        old.move_library().unwrap();
        assert_eq!(read(&machine.join(LIBRARY)), LIBRARY);
        assert!(root.join("Cache").join(GAMES).exists());
        old.move_all().unwrap();
        for (name, _) in ENTRIES.into_iter().skip(1) {
            let expected = if name == MEDIA { "newer" } else { name };
            assert_eq!(read(&machine.join(name).join("deep/file")), expected);
            assert!(!old_place(&root, name).exists(), "{name}");
        }
        assert!(!root.join("Cache").exists());
        assert_eq!(read(&root.join("Saves/game.srm")), "a save");
        old.move_all().unwrap();
    }

    #[test]
    fn a_cover_in_the_cloud_is_dropped_and_a_file_of_the_player_stays() {
        use_test_cloud();
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("data");
        let machine = scratch.path().join("machine");
        let old = Folders::legacy(root.clone())
            .with_cache(Some(machine.clone()))
            .old_cache()
            .unwrap();
        let cloud = Path::new(CLOUD_FOLDER).join("file");
        write(&root.join("Cache").join(MEDIA).join(&cloud), "a cover");
        write(&root.join(DISC_IDENTITIES).join(&cloud), "an identity");
        write(&root.join("Cache/notes.txt"), "mine");

        old.move_all().unwrap();
        assert!(!machine.join(MEDIA).join(&cloud).exists());
        assert!(!root.join("Cache").join(MEDIA).exists());
        assert_eq!(
            read(&machine.join(DISC_IDENTITIES).join(&cloud)),
            "an identity"
        );
        assert_eq!(read(&root.join("Cache/notes.txt")), "mine");
    }

    #[test]
    fn a_copy_does_not_replace_a_file_that_came_first() {
        let scratch = tempfile::tempdir().unwrap();
        let (old, new) = (scratch.path().join("old"), scratch.path().join("new"));
        write(&old, "older");
        copy_new(&old, &new).unwrap();
        assert_eq!(read(&new), "older");
        write(&new, "newer");
        let error = copy_new(&old, &new).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(read(&new), "newer");
    }

    #[test]
    fn a_data_folder_around_the_machine_folder_loses_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let machine = scratch.path().join("Cache");
        write(&machine.join(LIBRARY), "the list");
        let folders = Folders::legacy(scratch.path().into()).with_cache(Some(machine.clone()));
        folders.old_cache().unwrap().move_all().unwrap();
        assert_eq!(read(&machine.join(LIBRARY)), "the list");
    }
}
