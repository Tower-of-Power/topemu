// SPDX-License-Identifier: MPL-2.0
//! The files of a pack: a folder, or a zip of one. Opening lists the names;
//! contents are read one file at a time and never unpacked to disk.

use std::{
    collections::{BTreeMap, HashMap, btree_map},
    fs::{self, File},
    io::{self, BufReader, Read},
    path::{Path, PathBuf},
};

use unicode_normalization::UnicodeNormalization;
use zip::{CompressionMethod, ZipArchive, read::Config, unstable::read::ZipIterable};

use super::{MANIFEST, Problem};
use crate::{ArchiveFormat, MAX_ARCHIVE_ENTRIES};

/// Where the content of a listed name is.
enum Node {
    Disk(PathBuf),
    /// The member's name as the zip stores it.
    Zip(Box<[u8]>),
    Link,
    /// A folder or a special file.
    Other,
}

struct Entry {
    /// The path as the folder or zip spells it.
    spelling: String,
    node: Node,
}

/// What a path of the manifest leads to.
pub(super) enum Lookup {
    File,
    Link,
    NotAFile,
    Missing { found: Option<String> },
}

/// Paths by their NFC form.
type Listing = BTreeMap<String, Entry>;

pub(super) struct Source {
    listing: Listing,
    /// NFC paths by their lowercase form, to name a case mismatch.
    folded: HashMap<String, String>,
    zip: Option<ZipArchive<BufReader<File>>>,
}

/// Names that packs never scan or report.
pub(super) fn is_ignored(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "__MACOSX" | "Thumbs.db" | "desktop.ini")
}

pub(super) fn normalised(path: &str) -> String {
    path.nfc().collect()
}

fn folded(path: &str) -> String {
    path.to_lowercase()
}

impl Source {
    pub(super) fn open(path: &Path) -> Result<Self, Vec<Problem>> {
        let unreadable = |error: io::Error| vec![Problem::Unreadable(error.to_string())];
        if fs::metadata(path).map_err(unreadable)?.is_dir() {
            return Ok(Self::new(list_folder(path)?, None));
        }
        let mut file = File::open(path).map_err(unreadable)?;
        let mut head = Vec::new();
        file.by_ref()
            .take(4)
            .read_to_end(&mut head)
            .map_err(unreadable)?;
        if ArchiveFormat::from_prefix(&head) != Some(ArchiveFormat::Zip) {
            return Err(vec![Problem::NotAPack]);
        }
        let listing = strip_root(list_zip(file)?)?;
        let zip = File::open(path)
            .map_err(unreadable)
            .and_then(|file| ZipArchive::new(BufReader::new(file)).map_err(|e| zip_problem(&e)))?;
        Ok(Self::new(listing, Some(zip)))
    }

    fn new(listing: Listing, zip: Option<ZipArchive<BufReader<File>>>) -> Self {
        let folded = listing
            .keys()
            .map(|path| (folded(path), path.clone()))
            .collect();
        Self {
            listing,
            folded,
            zip,
        }
    }

    pub(super) fn lookup(&self, path: &str) -> Lookup {
        let path = normalised(path);
        match self.listing.get(&path).map(|entry| &entry.node) {
            Some(Node::Disk(_) | Node::Zip(_)) => return Lookup::File,
            Some(Node::Link) => return Lookup::Link,
            Some(Node::Other) => return Lookup::NotAFile,
            None => {}
        }
        let beneath_link = path
            .match_indices('/')
            .filter_map(|(at, _)| self.listing.get(&path[..at]))
            .any(|entry| matches!(entry.node, Node::Link));
        if beneath_link {
            return Lookup::Link;
        }
        let found = self
            .folded
            .get(&folded(&path))
            .and_then(|path| self.listing.get(path))
            .map(|entry| entry.spelling.clone());
        Lookup::Missing { found }
    }

    /// Lend the content of a file and its length to `read`.
    pub(super) fn read_with<T>(
        &mut self,
        path: &str,
        read: impl FnOnce(&mut dyn Read, u64) -> io::Result<T>,
    ) -> io::Result<T> {
        match self.listing.get(&normalised(path)).map(|entry| &entry.node) {
            Some(Node::Disk(path)) => {
                let mut file = File::open(path)?;
                let length = file.metadata()?.len();
                read(&mut file, length)
            }
            Some(Node::Zip(name)) => {
                let zip = self.zip.as_mut().ok_or(io::ErrorKind::NotFound)?;
                let index = zip
                    .index_for_name_raw(name)
                    .ok_or(io::ErrorKind::NotFound)?;
                let mut member = zip.by_index(index)?;
                let length = member.size();
                read(&mut member, length)
            }
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }
}

fn list_folder(root: &Path) -> Result<Listing, Vec<Problem>> {
    let mut listing = Listing::new();
    let mut problems = Vec::new();
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        let unreadable = |error: io::Error| {
            vec![Problem::Unreadable(if prefix.is_empty() {
                error.to_string()
            } else {
                format!("`{prefix}` {error}")
            })]
        };
        for item in fs::read_dir(&folder).map_err(unreadable)? {
            let item = item.map_err(unreadable)?;
            // A name that is not Unicode cannot be written in a manifest.
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if is_ignored(&name) {
                continue;
            }
            let kind = item.file_type().map_err(unreadable)?;
            let spelling = format!("{prefix}{name}");
            let node = if kind.is_symlink() {
                Node::Link
            } else if kind.is_file() {
                Node::Disk(item.path())
            } else {
                if kind.is_dir() {
                    folders.push((item.path(), format!("{spelling}/")));
                }
                Node::Other
            };
            insert(&mut listing, spelling, node, &mut problems)?;
        }
        // Do not walk a folder that is no pack: it may be a whole disk.
        if prefix.is_empty() && !listing.contains_key(MANIFEST) {
            let found = manifest_by_case(&listing);
            return Err(vec![Problem::NoManifest { found }]);
        }
    }
    if problems.is_empty() {
        Ok(listing)
    } else {
        Err(problems)
    }
}

fn list_zip(file: File) -> Result<Listing, Vec<Problem>> {
    // Unlike `ZipArchive`, this reader keeps members of the same name apart.
    let mut zip = ZipIterable::try_new(BufReader::new(file), Config::default())
        .map_err(|error| zip_problem(&error))?;
    let mut listing = Listing::new();
    let mut problems = Vec::new();
    for entry in zip.files().map_err(|error| zip_problem(&error))? {
        let entry = entry.map_err(|error| zip_problem(&error))?;
        let Ok(name) = entry.name() else {
            continue;
        };
        let spelling = name.trim_end_matches('/').to_owned();
        if spelling.is_empty() || spelling.split('/').any(is_ignored) {
            continue;
        }
        let node = if entry.is_symlink() {
            Node::Link
        } else if entry.is_dir() {
            Node::Other
        } else {
            if entry.encrypted() {
                problems.push(Problem::Encrypted {
                    path: spelling.clone(),
                });
            } else if !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            ) {
                problems.push(Problem::Compression {
                    path: spelling.clone(),
                    method: format!("{:?}", entry.compression()),
                });
            }
            Node::Zip(entry.name_raw().into())
        };
        insert(&mut listing, spelling, node, &mut problems)?;
    }
    if problems.is_empty() {
        Ok(listing)
    } else {
        Err(problems)
    }
}

fn insert(
    listing: &mut Listing,
    spelling: String,
    node: Node,
    problems: &mut Vec<Problem>,
) -> Result<(), Vec<Problem>> {
    if listing.len() == MAX_ARCHIVE_ENTRIES {
        return Err(vec![Problem::TooManyFiles {
            limit: MAX_ARCHIVE_ENTRIES,
        }]);
    }
    let path = normalised(&spelling);
    match listing.entry(path) {
        btree_map::Entry::Vacant(place) => {
            place.insert(Entry { spelling, node });
        }
        btree_map::Entry::Occupied(taken) => problems.push(Problem::DuplicatePath {
            path: taken.key().clone(),
        }),
    }
    Ok(())
}

/// Find the pack in a zip: at its root, or in the one root folder that has a
/// manifest. The listing returned is relative to the manifest.
fn strip_root(listing: Listing) -> Result<Listing, Vec<Problem>> {
    if listing.contains_key(MANIFEST) {
        return Ok(listing);
    }
    let mut folders: Vec<String> = listing
        .keys()
        .filter_map(|path| {
            let (folder, rest) = path.split_once('/')?;
            (rest == MANIFEST).then(|| folder.to_owned())
        })
        .collect();
    let Some(folder) = folders.pop() else {
        let found = manifest_by_case(&listing);
        return Err(vec![Problem::NoManifest { found }]);
    };
    if !folders.is_empty() {
        folders.push(folder);
        return Err(vec![Problem::SeveralPacks(folders)]);
    }
    Ok(listing
        .into_iter()
        .filter_map(|(path, entry)| {
            let path = path.strip_prefix(&folder)?.strip_prefix('/')?.to_owned();
            let (_, spelling) = entry.spelling.split_once('/')?;
            let spelling = spelling.to_owned();
            let node = entry.node;
            Some((path, Entry { spelling, node }))
        })
        .collect())
}

/// A name that is `pack.toml` but for its case, at the root or one folder down.
fn manifest_by_case(listing: &Listing) -> Option<String> {
    listing.iter().find_map(|(path, entry)| {
        let name = path.split_once('/').map_or(path.as_str(), |(_, rest)| rest);
        (folded(name) == MANIFEST).then(|| entry.spelling.clone())
    })
}

fn zip_problem(error: &zip::result::ZipError) -> Vec<Problem> {
    vec![Problem::Unreadable(error.to_string())]
}
