// SPDX-License-Identifier: MPL-2.0
//! The pad folder browser (ADR-0024 §7): choose a games folder, a BIOS
//! folder or a game file with a controller. It lists folders through a
//! [`FolderSource`] the host injects, so it never opens the operating
//! system's picker and tests run over a fixed tree.
use std::path::{Path, PathBuf};

use top_i18n::t;

/// One folder or file the browser can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    /// What the row shows: a file name, or a place's name at the roots.
    pub name: String,
    pub path: PathBuf,
    pub folder: bool,
}

/// Where the browser reads folders from.
pub trait FolderSource {
    /// The places a browse starts from: the home folder, drives, mounted
    /// media.
    fn roots(&self) -> Vec<FolderEntry>;
    /// The folders and files in `dir`, in the order to show them. A folder
    /// it cannot read lists nothing.
    fn list(&self, dir: &Path) -> Vec<FolderEntry>;
}

/// A source with no folders at all: the default until the host gives one.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFolders;

impl FolderSource for NoFolders {
    fn roots(&self) -> Vec<FolderEntry> {
        Vec::new()
    }

    fn list(&self, _dir: &Path) -> Vec<FolderEntry> {
        Vec::new()
    }
}

/// What the browser is choosing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FolderPurpose {
    /// A folder of games for the library.
    #[default]
    LibraryFolder,
    /// The folder that holds BIOS files.
    BiosFolder,
    /// One game file to start.
    GameFile,
}

/// A row of the browser's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Row {
    /// Choose the folder shown now.
    Use(PathBuf),
    /// Show the parent folder, or the places.
    Up,
    Entry(FolderEntry),
}

impl Row {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Use(_) => t!("living-room-folders-use"),
            Self::Up => t!("living-room-folders-up"),
            Self::Entry(entry) => entry.name.clone(),
        }
    }

    pub(super) fn description(&self) -> String {
        match self {
            Self::Use(path) => path.display().to_string(),
            Self::Up => String::new(),
            Self::Entry(entry) if entry.folder => t!("living-room-folders-folder"),
            Self::Entry(_) => t!("living-room-folders-file"),
        }
    }
}

/// What going up did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Up {
    /// The browser was at the places: it closes.
    Closed,
    /// It shows the parent, with the row of the folder it left, if listed.
    Moved(Option<usize>),
}

/// The browser's state.
#[derive(Clone, Debug, Default)]
pub(super) struct Browser {
    purpose: FolderPurpose,
    /// The folder shown, or `None` for the places.
    dir: Option<PathBuf>,
    entries: Vec<FolderEntry>,
    roots: Vec<PathBuf>,
}

impl Browser {
    pub(super) fn open(&mut self, purpose: FolderPurpose, source: &dyn FolderSource) {
        self.purpose = purpose;
        self.dir = None;
        self.entries = source.roots();
        self.roots = self
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
    }

    pub(super) fn purpose(&self) -> FolderPurpose {
        self.purpose
    }

    pub(super) fn enter(&mut self, dir: PathBuf, source: &dyn FolderSource) {
        let files = self.purpose == FolderPurpose::GameFile;
        self.entries = source
            .list(&dir)
            .into_iter()
            .filter(|entry| entry.folder || files)
            .collect();
        self.dir = Some(dir);
    }

    pub(super) fn up(&mut self, source: &dyn FolderSource) -> Up {
        let Some(left) = self.dir.take() else {
            return Up::Closed;
        };
        match left.parent() {
            Some(parent) if !self.roots.contains(&left) => {
                self.enter(parent.to_path_buf(), source);
            }
            _ => self.entries = source.roots(),
        }
        let row = self
            .rows()
            .iter()
            .position(|row| matches!(row, Row::Entry(entry) if entry.path == left));
        Up::Moved(row)
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.entries.len() + 2);
        if let Some(dir) = &self.dir {
            if self.purpose != FolderPurpose::GameFile {
                rows.push(Row::Use(dir.clone()));
            }
            rows.push(Row::Up);
        }
        rows.extend(self.entries.iter().cloned().map(Row::Entry));
        rows
    }

    /// The screen's title and message.
    pub(super) fn words(&self) -> (String, String) {
        let title = match self.purpose {
            FolderPurpose::LibraryFolder => t!("living-room-folders-title-library"),
            FolderPurpose::BiosFolder => t!("living-room-folders-title-bios"),
            FolderPurpose::GameFile => t!("living-room-folders-title-file"),
        };
        let message = match &self.dir {
            None if self.entries.is_empty() => t!("living-room-folders-none"),
            None => t!("living-room-folders-places"),
            Some(_) if self.entries.is_empty() => t!("living-room-folders-empty"),
            Some(dir) => dir.display().to_string(),
        };
        (title, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree;

    impl FolderSource for Tree {
        fn roots(&self) -> Vec<FolderEntry> {
            vec![entry("/home", true)]
        }

        fn list(&self, dir: &Path) -> Vec<FolderEntry> {
            match dir.to_str() {
                Some("/home") => vec![entry("/home/games", true), entry("/home/a.md", false)],
                Some("/home/games") => vec![entry("/home/games/b.md", false)],
                _ => Vec::new(),
            }
        }
    }

    fn entry(path: &str, folder: bool) -> FolderEntry {
        let path = PathBuf::from(path);
        FolderEntry {
            name: path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            path,
            folder,
        }
    }

    #[test]
    fn folders_only_unless_choosing_a_file_and_up_returns_to_the_row_left() {
        let mut browser = Browser::default();
        browser.open(FolderPurpose::LibraryFolder, &Tree);
        assert_eq!(browser.rows(), vec![Row::Entry(entry("/home", true))]);
        browser.enter(PathBuf::from("/home"), &Tree);
        assert_eq!(
            browser.rows(),
            vec![
                Row::Use(PathBuf::from("/home")),
                Row::Up,
                Row::Entry(entry("/home/games", true)),
            ]
        );
        browser.enter(PathBuf::from("/home/games"), &Tree);
        assert_eq!(browser.up(&Tree), Up::Moved(Some(2)));
        assert_eq!(browser.up(&Tree), Up::Moved(Some(0)));
        assert_eq!(browser.up(&Tree), Up::Closed);

        browser.open(FolderPurpose::GameFile, &Tree);
        browser.enter(PathBuf::from("/home"), &Tree);
        assert_eq!(browser.rows().len(), 3, "Up, a folder and a file");
    }
}
