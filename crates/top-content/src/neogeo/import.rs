// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge importer: identify a user's set and build a prepared image (I-NG-IMPORT1).
//!
//! The rules are catalogue quirks 1 to 12 in [`super::catalogue`] and ADR-0021,
//! "Content, catalogue and transforms". This header records how this module
//! applies them. It reads the user's own archives and `.neo` files. It contains
//! no ROM data and never reads a fixed path.
//!
//! # Used in
//!
//! The library scan and the launch of the Neo Geo AES and MVS cartridge family
//! (M-NG). The result is a [`Cartridge`]: a prepared image that passed the
//! loader's checks.
//!
//! # Overview
//!
//! ```text
//! Importer::identify       names and hashes -> one recipe        pure: reads only entry names, sizes, CRC32
//! Importer::import_set     recipe + archives -> Cartridge        reads members, confirms SHA-1, places bytes
//! Importer::import_neo     .neo bytes -> Cartridge               identifies by normalized-region SHA-256
//! Importer::import_file    prepared image or .neo, by magic
//! ```
//!
//! The user's files reach the importer through [`MemberStore`], so a zip, a
//! folder of loose files and an in-memory set are the same thing to it. A
//! [`Collection`] is the set archive, the parent archives by set name and an
//! optional BIOS archive.
//!
//! # Behaviour and quirks
//!
//! 1. **Identification is pure and bounded.** [`Importer::identify`] reads no
//!    member bytes. It uses entry names, sizes and CRC32 and at most
//!    [`MAX_ENTRIES`] entries per archive. A candidate is a recipe whose every
//!    hashed member has an entry of its size and CRC32 in the set archive, the
//!    parent chain or the BIOS archive, with at least one in the set archive.
//! 2. **The four-step order.** A typed name (or, without one, the archive's file
//!    name) selects a recipe by id, set name, alias, in that order
//!    ([`Catalogue::resolve_name`]). Only when the archive name selects nothing
//!    does the unique member-hash match run. Two recipes at the same step are
//!    [`Conflict::Recipes`]. A merged archive that completes several recipes is
//!    therefore a conflict until the caller names one.
//! 3. **Resolution order for a member.** The set archive, then each ancestor
//!    archive in parent order, then the BIOS archive. An entry matches by size
//!    and CRC32, and the importer confirms the SHA-1. The name is ignored when
//!    the hash decides, so two archives holding different bytes under one name
//!    cause no confusion.
//! 4. **Errors name the cause.** A member the recipe inherits from a parent whose
//!    archive was not supplied is [`ImportError::MissingParent`]. A member a
//!    BIOS-dependent recipe cannot find, when no BIOS archive was supplied and no
//!    parent or name explains it, is [`ImportError::MissingBios`]. It names the
//!    dependency, not a proof that the BIOS archive holds the member. When no archive holds the hash but one holds
//!    an entry of the same name, the error is [`ImportError::SizeMismatch`] or
//!    [`ImportError::HashMismatch`] with the expected and actual values. A name is
//!    used only to explain a failure, never to accept a member. Two entries with
//!    one name and different bytes, when none matches, are
//!    [`Conflict::Members`] because the explanation would be a guess.
//! 5. **Bad and missing dumps.** A bad-dump member is accepted because the
//!    recipe lists that exact SHA-1. A no-dump member leaves its range zero, as
//!    the recipe says (catalogue quirk 10).
//! 6. **Static transforms.** Supported transforms (`kof98-p` in [`super::kof98`],
//!    `sma-p-*` in [`super::sma`], `k2k2-p-*` in [`super::k2k2`], `pvc-p-*` in
//!    [`super::pvc`], the NEO-CMC
//!    transforms in [`super::cmc`], bootleg graphics wiring in
//!    `bootleg.rs` and the NEO-PCM2 `VA` transforms in
//!    [`super::pcm2`]) run during [`Importer::import_set`] before
//!    normalized-region hash verification. Every `G`-row `norm_sha256` pin
//!    (including `M1-crypt`, whose output becomes `Region::M1`) is checked
//!    against the post-transform normalized bytes. A recipe that lists an
//!    unimplemented transform, needs a running device the caller does not offer,
//!    or has a protection input region (`MCU`, `PLD`, or `M1-crypt` without
//!    `cmc50-m1`) is [`Unsupported`]. A recipe whose support is not `runnable`
//!    is refused. A set the inventory knows and the catalogue has no recipe for
//!    is `Unsupported::NoRecipe`.
//! 7. **`.neo` needs identification.** A `.neo` is identified by the SHA-256 of
//!    its normalized regions against the hashes a recipe pins
//!    ([`Via::NormalizedHash`]). A file whose NGH some recipe carries but whose
//!    regions match none is refused with [`ImportError::NeoNeedsRecipe`]: the
//!    file cannot say which transform or device its title needs, and third-party
//!    tools have produced a wrong S for one title (layout quirk 9). A file with an
//!    NGH no recipe carries imports as an *unidentified plain cartridge*: recipe
//!    id [`UNIDENTIFIED_RECIPE`], no cartridge RAM, no device. Its identity is its
//!    region hashes. A recipe can pin a region whose declared size is larger
//!    than its data only if the `.neo` carries the same bytes, which it cannot
//!    (neo quirk 6), so such a recipe never identifies a `.neo`.
//! 8. **Bounded work.** A recipe's regions together stay under
//!    [`super::MAX_IMAGE_BYTES`] before any buffer is allocated, a member is read
//!    only when its size is under [`MAX_MEMBER_BYTES`], an archive lists at most
//!    [`MAX_ENTRIES`] entries. A candidate that fails its SHA-1 check is read again
//!    only to explain the failure.
//! 9. **Deterministic.** The same archives and catalogue give the same image and
//!    the same error. Candidates sort by recipe id. Duplicate entries with one
//!    hash resolve to the first in archive order.
//!
//! # Known unknowns
//!
//! None for the importer. Region semantics are open in U-2415..U-2429 (CART).
//!
//! # References
//!
//! Designed for this project from [`super::catalogue`], [`super::layout`],
//! [`super::neo_format`] and ADR-0021. No other emulator source was consulted.
//! Confidence: project design.

use super::bootleg;
use super::cmc::{
    CMC50_M1_SIZE, CmcError, CmcTransform, apply_cmc_c, apply_cmc50_m1, derive_cmc_s,
};
use super::inventory::Inventory;
use super::k2k2::{K2k2Error, K2k2Order, apply_k2k2_p};
use super::load::{Cartridge, LoadError, MAX_IMAGE_BYTES};
use super::neo_format::{self, NeoError, NeoFile};
use super::pcm2::{Pcm2Error, Pcm2Transform, apply_pcm2};
use super::prepared::{self, PreparedError, PreparedImage, Region};
use super::pvc::PvcTransform;
use super::recipe::{
    Catalogue, Chunk, Kind, NameError, PlanRegion, Recipe, Resolved, Step, Support, Via, name_key,
};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use zip::{ZipReadOptions, read::Config, unstable::read::ZipIterable};

/// The most entries an archive may list.
pub const MAX_ENTRIES: usize = 4096;
/// The largest member the importer reads (128 MiB).
pub const MAX_MEMBER_BYTES: u64 = 128 * 1024 * 1024;
/// The recipe id of a `.neo` that no recipe identifies and no NGH forbids.
pub const UNIDENTIFIED_RECIPE: &str = "neo.import.v1";

// ------------------------------------------------------------------ stores

/// What an archive says about one entry without reading it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryInfo {
    /// The entry's name, with any folder part.
    pub name: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// CRC32 of the uncompressed bytes.
    pub crc32: u32,
}

/// A user's archive or folder, as far as the importer needs.
pub trait MemberStore {
    /// The entries, in archive order, at most [`MAX_ENTRIES`].
    fn entries(&self) -> &[EntryInfo];

    /// The bytes of one entry, exactly `entries()[index].size` of them.
    ///
    /// # Errors
    /// An I/O error, or an error when the entry is unreadable or larger than
    /// [`MAX_MEMBER_BYTES`].
    fn read(&self, index: usize) -> io::Result<Vec<u8>>;
}

fn too_large(size: u64) -> io::Error {
    io::Error::other(format!(
        "archive entry of {size} bytes is over the {MAX_MEMBER_BYTES} byte member limit"
    ))
}

/// An archive held in memory. Used for decoded sets and tests.
#[derive(Clone, Debug, Default)]
pub struct MemoryStore {
    entries: Vec<EntryInfo>,
    data: Vec<Vec<u8>>,
}

impl MemoryStore {
    /// An archive with no entries.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an entry. A name may repeat, as in a malformed zip.
    #[must_use]
    pub fn with(mut self, name: &str, bytes: &[u8]) -> Self {
        self.entries.push(EntryInfo {
            name: name.to_owned(),
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            crc32: crc32fast::hash(bytes),
        });
        self.data.push(bytes.to_vec());
        self
    }
}

impl MemberStore for MemoryStore {
    fn entries(&self) -> &[EntryInfo] {
        &self.entries
    }

    fn read(&self, index: usize) -> io::Result<Vec<u8>> {
        self.data
            .get(index)
            .cloned()
            .ok_or_else(|| io::Error::other("no such entry"))
    }
}

/// A folder of loose files (a BIOS set unpacked, for example). It is flat:
/// sub-folders and symbolic links are ignored.
#[derive(Debug)]
pub struct DirStore {
    paths: Vec<PathBuf>,
    entries: Vec<EntryInfo>,
}

impl DirStore {
    /// List a folder. A file over [`MAX_MEMBER_BYTES`] is left out.
    ///
    /// # Errors
    /// An I/O error from the folder or a file, or more than [`MAX_ENTRIES`] files.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let mut found: Vec<(String, PathBuf)> = Vec::new();
        for item in std::fs::read_dir(dir)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            if found.len() >= MAX_ENTRIES {
                return Err(io::Error::other("folder has too many files"));
            }
            found.push((item.file_name().to_string_lossy().into_owned(), item.path()));
        }
        found.sort();
        let mut paths = Vec::new();
        let mut entries = Vec::new();
        for (name, path) in found {
            let size = std::fs::metadata(&path)?.len();
            if size > MAX_MEMBER_BYTES {
                continue;
            }
            let bytes = read_bounded(&path)?;
            entries.push(EntryInfo {
                name,
                size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
                crc32: crc32fast::hash(&bytes),
            });
            paths.push(path);
        }
        Ok(Self { paths, entries })
    }
}

fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_MEMBER_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_MEMBER_BYTES {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

impl MemberStore for DirStore {
    fn entries(&self) -> &[EntryInfo] {
        &self.entries
    }

    fn read(&self, index: usize) -> io::Result<Vec<u8>> {
        let path = self
            .paths
            .get(index)
            .ok_or_else(|| io::Error::other("no such entry"))?;
        read_bounded(path)
    }
}

/// A zip archive on disk. Directories and encrypted entries are not listed.
#[derive(Debug)]
pub struct ZipStore {
    path: PathBuf,
    entries: Vec<EntryInfo>,
    /// The position in the zip of each listed entry.
    positions: Vec<usize>,
}

fn zip_error(error: &zip::result::ZipError) -> io::Error {
    io::Error::other(format!("the zip archive could not be read: {error}"))
}

impl ZipStore {
    /// List a zip file's entries from its central directory.
    ///
    /// # Errors
    /// An I/O error, a malformed archive or more than [`MAX_ENTRIES`] entries.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let mut archive = ZipIterable::try_new(BufReader::new(file), Config::default())
            .map_err(|e| zip_error(&e))?;
        let files = archive.files().map_err(|e| zip_error(&e))?;
        let mut entries = Vec::new();
        let mut positions = Vec::new();
        for (at, entry) in files.by_ref().enumerate() {
            let entry = entry.map_err(|e| zip_error(&e))?;
            if at >= MAX_ENTRIES {
                return Err(io::Error::other("archive has too many entries"));
            }
            if !entry.is_file() || entry.encrypted() || entry.size() > MAX_MEMBER_BYTES {
                continue;
            }
            let Ok(name) = entry.name() else { continue };
            entries.push(EntryInfo {
                name: name.into_owned(),
                size: entry.size(),
                crc32: entry.crc32(),
            });
            positions.push(at);
        }
        Ok(Self {
            path: path.to_owned(),
            entries,
            positions,
        })
    }
}

impl MemberStore for ZipStore {
    fn entries(&self) -> &[EntryInfo] {
        &self.entries
    }

    fn read(&self, index: usize) -> io::Result<Vec<u8>> {
        let info = self
            .entries
            .get(index)
            .ok_or_else(|| io::Error::other("no such entry"))?;
        let wanted = self.positions[index];
        let file = File::open(&self.path)?;
        let mut archive = ZipIterable::try_new(BufReader::new(file), Config::default())
            .map_err(|e| zip_error(&e))?;
        let files = archive.files().map_err(|e| zip_error(&e))?;
        let mut position = 0;
        while let Some(entry) = files.next() {
            let entry = entry.map_err(|e| zip_error(&e))?;
            if position != wanted {
                position += 1;
                continue;
            }
            let mut reader = entry
                .with_reader(files.reader_mut(), ZipReadOptions::default())
                .map_err(|e| zip_error(&e))?;
            let mut bytes = Vec::new();
            (&mut reader).take(info.size + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != info.size {
                return Err(io::Error::other("archive entry has an unexpected length"));
            }
            return Ok(bytes);
        }
        Err(io::Error::other("archive entry vanished"))
    }
}

// -------------------------------------------------------------- collection

/// One archive with the lookup table identification needs.
pub struct Source<'a> {
    label: String,
    store: &'a dyn MemberStore,
    by_size_crc: HashMap<(u64, u32), Vec<usize>>,
}

impl<'a> Source<'a> {
    fn new(label: &str, store: &'a dyn MemberStore) -> Self {
        let mut by_size_crc: HashMap<(u64, u32), Vec<usize>> = HashMap::new();
        for (index, entry) in store.entries().iter().take(MAX_ENTRIES).enumerate() {
            by_size_crc
                .entry((entry.size, entry.crc32))
                .or_default()
                .push(index);
        }
        Self {
            label: label.to_owned(),
            store,
            by_size_crc,
        }
    }

    /// Entries that could be the step's member, in archive order.
    fn candidates(&self, step: &Step) -> Vec<usize> {
        match step.crc32 {
            Some(crc) => self
                .by_size_crc
                .get(&(step.size, crc))
                .cloned()
                .unwrap_or_default(),
            None => self
                .store
                .entries()
                .iter()
                .take(MAX_ENTRIES)
                .enumerate()
                .filter(|(_, entry)| entry.size == step.size)
                .map(|(index, _)| index)
                .collect(),
        }
    }
}

/// The user's files for one import: the set archive, parents and BIOS.
pub struct Collection<'a> {
    archive_name: String,
    set: Source<'a>,
    parents: BTreeMap<String, Source<'a>>,
    bios: Option<Source<'a>>,
}

impl<'a> Collection<'a> {
    /// A collection of one archive. `archive_name` is its file name and is used
    /// as a name (catalogue quirk 6).
    #[must_use]
    pub fn new(archive_name: &str, set: &'a dyn MemberStore) -> Self {
        Self {
            archive_name: archive_name.to_owned(),
            set: Source::new(archive_name, set),
            parents: BTreeMap::new(),
            bios: None,
        }
    }

    /// Add the archive of a parent set. `name` is its file name or its set name.
    #[must_use]
    pub fn with_parent(mut self, name: &str, store: &'a dyn MemberStore) -> Self {
        self.parents
            .insert(name_key(name), Source::new(name, store));
        self
    }

    /// Add the BIOS archive or folder.
    #[must_use]
    pub fn with_bios(mut self, name: &str, store: &'a dyn MemberStore) -> Self {
        self.bios = Some(Source::new(name, store));
        self
    }

    /// The set archive file name or directory name supplied at construction.
    #[must_use]
    pub fn archive_name(&self) -> &str {
        &self.archive_name
    }
}

/// An archive a recipe may read from, or the reason it cannot.
enum Slot<'s, 'a> {
    Present(&'s Source<'a>),
    Absent(Needed),
}

enum Needed {
    Parent(String),
    Bios(String),
}

fn slots_for<'s, 'a>(
    catalogue: &Catalogue,
    recipe: &Recipe,
    collection: &'s Collection<'a>,
) -> Vec<Slot<'s, 'a>> {
    let mut slots = vec![Slot::Present(&collection.set)];
    for ancestor in catalogue.parent_chain(recipe) {
        slots.push(match collection.parents.get(&ancestor.set) {
            Some(source) => Slot::Present(source),
            None => Slot::Absent(Needed::Parent(ancestor.set.clone())),
        });
    }
    match (&recipe.bios, &collection.bios) {
        (_, Some(source)) => slots.push(Slot::Present(source)),
        (Some(name), None) => slots.push(Slot::Absent(Needed::Bios(name.clone()))),
        (None, None) => {}
    }
    slots
}

// ----------------------------------------------------------------- results

/// Which of the two or more things matched.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Conflict {
    /// Two recipes match at the same step (catalogue's `Ambiguous`). Ids sorted.
    Recipes {
        /// The step.
        via: Via,
        /// Recipe ids.
        candidates: Vec<String>,
    },
    /// One archive holds several entries named like a member, with different
    /// bytes, and none of them is the member.
    Members {
        /// The recipe.
        recipe: String,
        /// The member name the recipe expects.
        member: String,
        /// The archive's label.
        archive: String,
        /// The entry names, in archive order.
        entries: Vec<String>,
    },
}

/// Why a recognized set is not imported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Unsupported {
    /// The inventory lists the set and no recipe exists.
    NoRecipe,
    /// The recipe is `listed-only`.
    ListedOnly,
    /// The recipe is `refused`.
    Refused,
    /// The recipe needs a static transform that is not yet implemented.
    Transform(String),
    /// The recipe needs a running device the caller did not offer.
    Device(String),
    /// The recipe has an input region only a transform or a device reads.
    ExtraRegion(&'static str),
}

/// Why an import failed. Each variant is catalogue quirk 3.
#[derive(Debug)]
pub enum ImportError {
    /// An archive could not be read.
    Io(io::Error),
    /// Nothing in the catalogue or the inventory matches.
    NotIdentified,
    /// Two things match where one is needed.
    Conflict(Conflict),
    /// A member the recipe names is in no supplied archive.
    MissingMember {
        /// The recipe id.
        recipe: String,
        /// The member's name in the source.
        member: String,
        /// The expected SHA-1.
        sha1: [u8; 20],
    },
    /// A member comes from a parent set whose archive was not supplied.
    MissingParent {
        /// The recipe id.
        recipe: String,
        /// The parent set's name.
        parent: String,
    },
    /// The recipe depends on a BIOS archive that was not supplied.
    MissingBios {
        /// The recipe id.
        recipe: String,
        /// The BIOS set's name.
        bios: String,
    },
    /// An entry of the member's name holds other bytes.
    HashMismatch {
        /// The member's name.
        member: String,
        /// The archive's label.
        archive: String,
        /// The SHA-1 the recipe expects.
        expected: [u8; 20],
        /// The SHA-1 of the entry.
        actual: [u8; 20],
    },
    /// A region or an entry has another size than the recipe says.
    SizeMismatch {
        /// The member or region.
        member: String,
        /// Bytes the recipe says.
        expected: u64,
        /// Bytes found.
        actual: u64,
    },
    /// A built region does not match the hash its recipe pins.
    NormalizedMismatch {
        /// The recipe id.
        recipe: String,
        /// The region name.
        region: &'static str,
        /// The pinned SHA-256.
        expected: [u8; 32],
        /// The SHA-256 of the built region.
        actual: [u8; 32],
    },
    /// The set is recognized and not supported.
    RecipeUnsupported {
        /// The recipe id, or the set name when there is no recipe.
        recipe: String,
        /// Why.
        reason: Unsupported,
    },
    /// A `.neo` whose NGH a recipe carries, with regions that match no recipe.
    NeoNeedsRecipe {
        /// The file's NGH number.
        ngh: u32,
    },
    /// The `.neo` container is malformed.
    Neo(NeoError),
    /// The recipe's regions together exceed the image limit.
    TooLarge {
        /// Bytes the recipe would build.
        bytes: u64,
    },
    /// A recipe built by hand breaks a rule the parser enforces.
    BadRecipe {
        /// The recipe id.
        recipe: String,
        /// What is wrong.
        reason: &'static str,
    },
    /// The built image failed the loader's checks.
    Image(LoadError),
    /// The prepared-image container refused the image.
    Prepared(PreparedError),
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRecipe => f.write_str("the set is known and has no recipe"),
            Self::ListedOnly => f.write_str("the set is listed and not supported yet"),
            Self::Refused => f.write_str("the set is refused"),
            Self::Transform(name) => {
                write!(f, "it needs the transform {name}, which is not available")
            }
            Self::Device(name) => write!(f, "it needs the device {name}, which is not available"),
            Self::ExtraRegion(name) => write!(
                f,
                "it needs its {name} member, which only a transform or a device reads"
            ),
        }
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read the archive: {error}"),
            Self::NotIdentified => f.write_str("no known Neo Geo set matches these files"),
            Self::Conflict(Conflict::Recipes { candidates, .. }) => write!(
                f,
                "these files match several sets ({}); name one",
                candidates.join(", ")
            ),
            Self::Conflict(Conflict::Members {
                recipe,
                member,
                archive,
                entries,
            }) => write!(
                f,
                "{recipe}: {archive} holds {} entries called like {member} with different bytes",
                entries.len()
            ),
            Self::MissingMember {
                recipe,
                member,
                sha1,
            } => write!(
                f,
                "{recipe}: member {member} (SHA-1 {}) is in none of the archives",
                hex(sha1)
            ),
            Self::MissingParent { recipe, parent } => {
                write!(f, "{recipe}: needs the archive of its parent set {parent}")
            }
            Self::MissingBios { recipe, bios } => {
                write!(f, "{recipe}: needs the BIOS archive {bios}")
            }
            Self::HashMismatch {
                member,
                archive,
                expected,
                actual,
            } => write!(
                f,
                "{member} in {archive} has SHA-1 {} but the set needs {}",
                hex(actual),
                hex(expected)
            ),
            Self::SizeMismatch {
                member,
                expected,
                actual,
            } => {
                write!(f, "{member} has {actual} bytes but {expected} are needed")
            }
            Self::NormalizedMismatch { recipe, region, .. } => {
                write!(
                    f,
                    "{recipe}: the built {region} region is not the one the recipe pins"
                )
            }
            Self::RecipeUnsupported { recipe, reason } => write!(f, "{recipe}: {reason}"),
            Self::NeoNeedsRecipe { ngh } => write!(
                f,
                ".neo file with NGH {ngh:#x} matches no recipe, and a file cannot say which transform or device its game needs"
            ),
            Self::Neo(error) => write!(f, "{error}"),
            Self::TooLarge { bytes } => write!(
                f,
                "the cartridge would take {bytes} bytes, over the image limit"
            ),
            Self::BadRecipe { recipe, reason } => {
                write!(f, "{recipe}: the recipe is malformed: {reason}")
            }
            Self::Image(error) => write!(f, "{error}"),
            Self::Prepared(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Neo(error) => Some(error),
            Self::Image(error) => Some(error),
            Self::Prepared(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ImportError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A cartridge the importer built.
#[derive(Debug)]
pub struct Imported {
    /// The checked prepared image.
    pub cartridge: Cartridge,
    /// How the recipe was found, `None` for an unidentified `.neo`.
    pub via: Option<Via>,
    /// The display title of a `.neo` header.
    pub title: Option<String>,
}

/// What a file's first bytes say it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileKind {
    /// A prepared image of this project.
    Prepared,
    /// A `.neo` container.
    Neo,
    /// Anything else, for example a zip the caller opens as an archive.
    Other,
}

/// Classify bytes by magic only.
#[must_use]
pub fn file_kind(head: &[u8]) -> FileKind {
    if head.starts_with(&prepared::MAGIC) {
        FileKind::Prepared
    } else if head.starts_with(&neo_format::MAGIC) {
        FileKind::Neo
    } else {
        FileKind::Other
    }
}

// ---------------------------------------------------------------- importer

/// Runtime device tokens implemented by `top-core` and accepted by
/// production and qualification Neo Geo cartridge importers.
///
/// Includes tokens not yet referenced by `review.tsv` (such as `sma-kof99`,
/// `sma-garou`, `sma-garouh`, `sma-mslug3`, `sma-mslug3a`, and `vliner-io`)
/// that are pre-wired for upcoming catalogue reviews.
pub const SUPPORTED_DEVICES: &[&str] = &[
    "pro-ct0",
    "kof98-overlay",
    "mslugx-serial",
    "pvc",
    "sma-kof99",
    "sma-garou",
    "sma-garouh",
    "sma-mslug3",
    "sma-mslug3a",
    "sma-kof2000",
    "cart-ram-8k",
    "vliner-io",
    "link",
];

/// Identifies and imports Neo Geo cartridges against a catalogue.
pub struct Importer<'c> {
    catalogue: &'c Catalogue,
    inventory: Option<&'c Inventory>,
    devices: Vec<String>,
}

impl<'c> Importer<'c> {
    /// An importer for a catalogue that offers no running device.
    #[must_use]
    pub fn new(catalogue: &'c Catalogue) -> Self {
        Self {
            catalogue,
            inventory: None,
            devices: Vec::new(),
        }
    }

    /// Let the importer name a set the inventory knows and the catalogue does not.
    #[must_use]
    pub fn with_inventory(mut self, inventory: &'c Inventory) -> Self {
        self.inventory = Some(inventory);
        self
    }

    /// Declare the running devices the caller's core can model.
    #[must_use]
    pub fn with_devices(mut self, devices: &[&str]) -> Self {
        self.devices = devices.iter().map(|d| (*d).to_owned()).collect();
        self
    }

    /// Select the recipe for a collection.
    ///
    /// `selection` is a name the user typed: an id, a set name or an alias.
    /// Without one the archive's own file name is the name. Only when that name
    /// selects nothing does the unique match by member hashes run
    /// (catalogue quirk 6). Nothing here reads member bytes.
    ///
    /// # Errors
    /// [`ImportError::Conflict`] when two recipes match at one step,
    /// [`ImportError::RecipeUnsupported`] for a set only the inventory knows and
    /// [`ImportError::NotIdentified`] otherwise.
    pub fn identify(
        &self,
        selection: Option<&str>,
        collection: &Collection<'_>,
    ) -> Result<Resolved<'c>, ImportError> {
        let name = name_key(selection.unwrap_or(&collection.archive_name));
        match self.catalogue.resolve_name(&name) {
            Ok(resolved) => return Ok(resolved),
            Err(NameError::Ambiguous { via, candidates }) => {
                return Err(ImportError::Conflict(Conflict::Recipes { via, candidates }));
            }
            Err(NameError::Unknown) => {}
        }
        let mut found: Vec<&'c Recipe> = Vec::new();
        for recipe in self.catalogue.recipes() {
            if recipe.alias_of.is_none() && self.complete(recipe, collection) {
                found.push(recipe);
            }
        }
        match found.as_slice() {
            [] => Err(self.unknown(&name)),
            [recipe] => Ok(Resolved {
                recipe,
                via: Via::MemberHash,
            }),
            several => Err(ImportError::Conflict(Conflict::Recipes {
                via: Via::MemberHash,
                candidates: several.iter().map(|r| r.id.clone()).collect(),
            })),
        }
    }

    fn unknown(&self, name: &str) -> ImportError {
        match self.inventory {
            Some(inventory) if inventory.knows(name) => ImportError::RecipeUnsupported {
                recipe: name.to_owned(),
                reason: Unsupported::NoRecipe,
            },
            _ => ImportError::NotIdentified,
        }
    }

    /// Every hashed member has an entry of its size and CRC32 somewhere in the
    /// chain, and the set archive itself holds at least one.
    fn complete(&self, recipe: &Recipe, collection: &Collection<'_>) -> bool {
        let slots = slots_for(self.catalogue, recipe, collection);
        let mut hashed = 0_usize;
        let mut in_set = 0_usize;
        for plan in &recipe.regions {
            for step in plan.steps.iter().filter(|s| s.sha1.is_some()) {
                hashed += 1;
                let mut found = false;
                for (position, slot) in slots.iter().enumerate() {
                    if let Slot::Present(source) = slot
                        && !source.candidates(step).is_empty()
                    {
                        found = true;
                        if position == 0 {
                            in_set += 1;
                        }
                        break;
                    }
                }
                if !found {
                    return false;
                }
            }
        }
        hashed > 0 && in_set > 0
    }

    /// Identify a collection and build its cartridge.
    ///
    /// # Errors
    /// Every [`ImportError`] of [`Importer::identify`] and of the build.
    pub fn import_set(
        &self,
        selection: Option<&str>,
        collection: &Collection<'_>,
    ) -> Result<Imported, ImportError> {
        let resolved = self.identify(selection, collection)?;
        self.build(resolved, collection)
    }

    /// Identify a collection, run all static protection transforms and base
    /// normalized-hash checks, then apply per-region IPS/BPS/UPS patches before
    /// computing the resulting [`Cartridge::identity`].
    ///
    /// # Errors
    /// Returns [`super::patches::PatchedImportError::Import`] for any base
    /// import failure or [`super::patches::PatchedImportError::Patch`] when a
    /// patch fails after the transforms complete.
    pub fn import_set_patched(
        &self,
        selection: Option<&str>,
        collection: &Collection<'_>,
        patches: &[super::patches::RegionPatch<'_>],
    ) -> Result<Imported, super::patches::PatchedImportError> {
        let mut imported = self.import_set(selection, collection)?;
        if !patches.is_empty() {
            imported.cartridge =
                super::patches::apply_cartridge_patches(&imported.cartridge, patches)?;
        }
        Ok(imported)
    }

    fn check_supported(&self, recipe: &Recipe) -> Result<(), ImportError> {
        let unsupported = |reason| ImportError::RecipeUnsupported {
            recipe: recipe.id.clone(),
            reason,
        };
        match recipe.support {
            Support::Runnable => {}
            Support::ListedOnly => return Err(unsupported(Unsupported::ListedOnly)),
            Support::Refused => return Err(unsupported(Unsupported::Refused)),
        }
        if let Some(name) = recipe.transforms.iter().find(|name| {
            *name != super::kof98::TRANSFORM_TOKEN
                && !matches!(name.as_str(), bootleg::FIX | bootleg::SPRITES)
                && super::sma::parse_token(name).is_none()
                && PvcTransform::parse_token(name).is_none()
                && Pcm2Transform::parse_token(name).is_none()
                && CmcTransform::parse_token(name).is_none()
                && K2k2Order::parse_token(name).is_none()
        }) {
            return Err(unsupported(Unsupported::Transform(name.clone())));
        }
        if let Some(name) = recipe.devices.iter().find(|d| !self.devices.contains(d)) {
            return Err(unsupported(Unsupported::Device(name.clone())));
        }
        let has_cmc50_m1 = recipe
            .transforms
            .iter()
            .any(|name| matches!(CmcTransform::parse_token(name), Some(CmcTransform::M1)));
        for plan in &recipe.regions {
            if plan.region.cart().is_none() && !plan.steps.is_empty() {
                if plan.region == PlanRegion::M1Crypt && has_cmc50_m1 {
                    continue;
                }
                return Err(unsupported(Unsupported::ExtraRegion(plan.region.name())));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Resolve and validate one imported set in order.
    fn build(
        &self,
        resolved: Resolved<'_>,
        collection: &Collection<'_>,
    ) -> Result<Imported, ImportError> {
        let recipe = resolved.recipe;
        self.check_supported(recipe)?;
        let bad = |reason| ImportError::BadRecipe {
            recipe: recipe.id.clone(),
            reason,
        };
        let mut has_cmc50_m1 = false;
        let mut cmc_s_size: Option<Option<usize>> = None;
        let mut first_cmc_c_idx: Option<usize> = None;
        let mut cmc_s_idx: Option<usize> = None;
        for (idx, name) in recipe.transforms.iter().enumerate() {
            match CmcTransform::parse_token(name) {
                Some(CmcTransform::C { .. }) => {
                    if first_cmc_c_idx.is_some() {
                        return Err(bad("recipe lists CmcC more than once"));
                    }
                    first_cmc_c_idx = Some(idx);
                }
                Some(CmcTransform::S { s_size }) => {
                    if cmc_s_size.is_some() {
                        return Err(bad("recipe lists CmcS more than once"));
                    }
                    if s_size == Some(0) {
                        return Err(bad("CmcS size must be non-zero"));
                    }
                    cmc_s_size = Some(s_size);
                    cmc_s_idx = Some(idx);
                }
                Some(CmcTransform::M1) => {
                    if has_cmc50_m1 {
                        return Err(bad("recipe lists cmc50-m1 more than once"));
                    }
                    has_cmc50_m1 = true;
                }
                None => {}
            }
        }
        if let Some(s_idx) = cmc_s_idx {
            let Some(c_idx) = first_cmc_c_idx else {
                return Err(bad("CmcS requires CmcC in the recipe"));
            };
            if s_idx < c_idx {
                return Err(bad("CmcS must follow CmcC in recipe transform order"));
            }
        }
        let has_cmc_s = cmc_s_size.is_some();
        let wiring = bootleg::Wiring::from_recipe(recipe, has_cmc_s, first_cmc_c_idx.is_some())
            .map_err(bad)?;
        let has_cart_m1 = recipe.region(PlanRegion::Cart(Region::M1)).is_some();
        let has_cart_s = recipe.region(PlanRegion::Cart(Region::S)).is_some();
        let mut total: u64 = recipe
            .regions
            .iter()
            .filter(|plan| plan.region.cart().is_some())
            .map(|plan| plan.declared)
            .sum();
        if has_cmc50_m1
            && !has_cart_m1
            && let Some(plan) = recipe.region(PlanRegion::M1Crypt)
        {
            total = total.saturating_add(plan.declared);
        }
        if let Some(Some(explicit_s)) = cmc_s_size
            && !has_cart_s
        {
            total = total.saturating_add(explicit_s as u64);
        }
        if total > MAX_IMAGE_BYTES {
            return Err(ImportError::TooLarge { bytes: total });
        }
        let slots = slots_for(self.catalogue, recipe, collection);
        let mut image =
            PreparedImage::new(&recipe.id, recipe.cart_ram).map_err(ImportError::Prepared)?;
        let mut m1_crypt: Option<(Vec<u8>, Option<[u8; 32]>)> = None;
        let mut m1_norm_pin: Option<[u8; 32]> = None;
        let mut s_plan: Option<(usize, Option<[u8; 32]>)> = None;
        if recipe
            .transforms
            .iter()
            .any(|name| name == super::kof98::TRANSFORM_TOKEN)
            && recipe.region(PlanRegion::Cart(Region::P)).is_none()
        {
            return Err(bad("kof98-p transform needs a P region"));
        }
        if recipe
            .transforms
            .iter()
            .any(|name| super::sma::parse_token(name).is_some())
            && recipe.region(PlanRegion::Cart(Region::P)).is_none()
        {
            return Err(bad("sma-p transform needs a P region"));
        }
        if recipe
            .transforms
            .iter()
            .any(|name| PvcTransform::parse_token(name).is_some())
            && recipe.region(PlanRegion::Cart(Region::P)).is_none()
        {
            return Err(bad("pvc-p transform needs a P region"));
        }
        let k2k2_count = recipe
            .transforms
            .iter()
            .filter(|name| K2k2Order::parse_token(name).is_some())
            .count();
        if k2k2_count > 1 {
            return Err(bad("recipe lists K2k2P more than once"));
        }
        if k2k2_count > 0 && recipe.region(PlanRegion::Cart(Region::P)).is_none() {
            return Err(bad("k2k2-p transform needs a P region"));
        }
        for plan in &recipe.regions {
            if plan.region == PlanRegion::M1Crypt && has_cmc50_m1 {
                let len = usize::try_from(plan.declared).map_err(|_| bad("region size"))?;
                if len != CMC50_M1_SIZE {
                    return Err(bad("M1-crypt region must be 512 KiB"));
                }
                let mut bytes = vec![0_u8; len];
                for step in &plan.steps {
                    self.apply_step(recipe, step, &slots, &mut bytes)?;
                }
                m1_crypt = Some((bytes, plan.norm_sha256));
                continue;
            }
            let Some(region) = plan.region.cart() else {
                continue;
            };
            let len = usize::try_from(plan.declared).map_err(|_| bad("region size"))?;
            if region == Region::M1 && has_cmc50_m1 {
                if !plan.steps.is_empty() {
                    return Err(bad(
                        "M1 region cannot have raw steps when cmc50-m1 is active",
                    ));
                }
                m1_norm_pin = plan.norm_sha256;
                continue;
            }
            if region == Region::S && has_cmc_s {
                if plan.steps.iter().any(|step| !step.is_fill()) {
                    return Err(bad("CmcS region S cannot have non-fill members"));
                }
                s_plan = Some((len, plan.norm_sha256));
                continue;
            }
            let mut bytes = vec![0_u8; len];
            for step in &plan.steps {
                self.apply_step(recipe, step, &slots, &mut bytes)?;
            }
            wiring.apply(region, &mut bytes).map_err(bad)?;
            if region == Region::P {
                for name in &recipe.transforms {
                    if name == super::kof98::TRANSFORM_TOKEN {
                        super::kof98::descramble_p(&mut bytes).map_err(|error| {
                            ImportError::SizeMismatch {
                                member: Region::P.name().to_owned(),
                                expected: u64::try_from(error.expected).unwrap_or(u64::MAX),
                                actual: u64::try_from(error.actual).unwrap_or(u64::MAX),
                            }
                        })?;
                    } else if let Some(variant) = super::sma::parse_token(name) {
                        super::sma::descramble_p(&mut bytes, variant).map_err(|error| {
                            ImportError::SizeMismatch {
                                member: Region::P.name().to_owned(),
                                expected: u64::try_from(error.expected).unwrap_or(u64::MAX),
                                actual: u64::try_from(error.actual).unwrap_or(u64::MAX),
                            }
                        })?;
                    } else if let Some(variant) = PvcTransform::parse_token(name) {
                        super::pvc::apply_pvc_p(&mut bytes, variant).map_err(|error| {
                            ImportError::SizeMismatch {
                                member: Region::P.name().to_owned(),
                                expected: u64::try_from(error.expected).unwrap_or(u64::MAX),
                                actual: u64::try_from(error.actual).unwrap_or(u64::MAX),
                            }
                        })?;
                    } else if let Some(order) = K2k2Order::parse_token(name) {
                        apply_k2k2_p(&mut bytes, order)
                            .map_err(|err| map_k2k2_err(&recipe.id, err))?;
                    }
                }
            }
            if region == Region::VA {
                for transform in recipe
                    .transforms
                    .iter()
                    .filter_map(|name| Pcm2Transform::parse_token(name))
                {
                    apply_pcm2(&mut bytes, transform).map_err(|err| match err {
                        Pcm2Error::UnalignedLength { .. } => {
                            bad("VA length is not a multiple of the PCM2 block size")
                        }
                        Pcm2Error::RegionTooShort { .. } => {
                            bad("VA region is shorter than the 16 MiB PCM2 V2 span")
                        }
                    })?;
                }
            }
            if region == Region::C {
                for transform in recipe
                    .transforms
                    .iter()
                    .filter_map(|name| CmcTransform::parse_token(name))
                {
                    if let CmcTransform::C { chip, key } = transform {
                        apply_cmc_c(&mut bytes, chip, key)
                            .map_err(|err| map_cmc_err(&recipe.id, err))?;
                    }
                }
            }
            if let Some(expected) = plan.norm_sha256 {
                let actual: [u8; 32] = Sha256::digest(&bytes).into();
                if actual != expected {
                    return Err(ImportError::NormalizedMismatch {
                        recipe: recipe.id.clone(),
                        region: plan.region.name(),
                        expected,
                        actual,
                    });
                }
            }
            image
                .set_region(region, bytes)
                .map_err(ImportError::Prepared)?;
        }
        if has_cmc50_m1 {
            let Some((raw_m1, m1_crypt_pin)) = m1_crypt else {
                return Err(bad("cmc50-m1 requires an M1-crypt region"));
            };
            let m1_bytes = apply_cmc50_m1(&raw_m1).map_err(|err| map_cmc_err(&recipe.id, err))?;
            let actual: [u8; 32] = Sha256::digest(&m1_bytes).into();
            if let Some(expected) = m1_crypt_pin
                && actual != expected
            {
                return Err(ImportError::NormalizedMismatch {
                    recipe: recipe.id.clone(),
                    region: PlanRegion::M1Crypt.name(),
                    expected,
                    actual,
                });
            }
            if let Some(expected) = m1_norm_pin
                && actual != expected
            {
                return Err(ImportError::NormalizedMismatch {
                    recipe: recipe.id.clone(),
                    region: Region::M1.name(),
                    expected,
                    actual,
                });
            }
            image
                .set_region(Region::M1, m1_bytes)
                .map_err(ImportError::Prepared)?;
        }
        if let Some(explicit_s) = cmc_s_size {
            let s_size = match (explicit_s, s_plan) {
                (Some(explicit), Some((declared, _))) if explicit != declared => {
                    return Err(bad("CmcS size does not match declared S region size"));
                }
                (Some(explicit), _) => explicit,
                (None, Some((declared, _))) => declared,
                (None, None) => return Err(bad("CmcS requires a declared S region size")),
            };
            if s_size == 0 {
                return Err(bad("CmcS size must be non-zero"));
            }
            let Some(c_bytes) = image.region(Region::C) else {
                return Err(bad("CmcS requires a C region"));
            };
            let s_bytes =
                derive_cmc_s(c_bytes, s_size).map_err(|err| map_cmc_err(&recipe.id, err))?;
            if let Some((_, Some(expected))) = s_plan {
                let actual: [u8; 32] = Sha256::digest(&s_bytes).into();
                if actual != expected {
                    return Err(ImportError::NormalizedMismatch {
                        recipe: recipe.id.clone(),
                        region: Region::S.name(),
                        expected,
                        actual,
                    });
                }
            }
            image
                .set_region(Region::S, s_bytes)
                .map_err(ImportError::Prepared)?;
        }
        let cartridge = Cartridge::from_image(image).map_err(ImportError::Image)?;
        Ok(Imported {
            cartridge,
            via: Some(resolved.via),
            title: None,
        })
    }

    fn apply_step(
        &self,
        recipe: &Recipe,
        step: &Step,
        slots: &[Slot<'_, '_>],
        region: &mut [u8],
    ) -> Result<(), ImportError> {
        let bad = |reason| ImportError::BadRecipe {
            recipe: recipe.id.clone(),
            reason,
        };
        if let [Chunk::Fill { offset, len, value }] = step.chunks.as_slice() {
            let range = usize::try_from(*offset)
                .ok()
                .zip(usize::try_from(*len).ok())
                .and_then(|(start, len)| region.get_mut(start..start.checked_add(len)?))
                .ok_or_else(|| bad("fill range"))?;
            range.fill(*value);
            return Ok(());
        }
        if step.no_dump {
            return Ok(());
        }
        let expected = step.sha1.ok_or_else(|| bad("member without a SHA-1"))?;
        let data = self.find_member(recipe, step, expected, slots)?;
        place(region, &data, step).ok_or_else(|| bad("operation outside the region"))
    }

    /// Catalogue quirk 2: set archive, then parents, then BIOS; the SHA-1 decides.
    fn find_member(
        &self,
        recipe: &Recipe,
        step: &Step,
        expected: [u8; 20],
        slots: &[Slot<'_, '_>],
    ) -> Result<Vec<u8>, ImportError> {
        for slot in slots {
            let Slot::Present(source) = slot else {
                continue;
            };
            for index in source.candidates(step) {
                let data = source.store.read(index)?;
                if <[u8; 20]>::from(Sha1::digest(&data)) == expected {
                    return Ok(data);
                }
            }
        }
        Err(self.explain_missing(recipe, step, expected, slots))
    }

    /// Choose the most useful typed error for a member no archive holds.
    fn explain_missing(
        &self,
        recipe: &Recipe,
        step: &Step,
        expected: [u8; 20],
        slots: &[Slot<'_, '_>],
    ) -> ImportError {
        let chain = self.catalogue.parent_chain(recipe);
        let inherited = chain.iter().position(|ancestor| {
            ancestor
                .regions
                .iter()
                .any(|plan| plan.steps.iter().any(|s| s.sha1 == Some(expected)))
        });
        if let Some(position) = inherited
            && let Some(Slot::Absent(Needed::Parent(parent))) = slots.get(position + 1)
        {
            return ImportError::MissingParent {
                recipe: recipe.id.clone(),
                parent: parent.clone(),
            };
        }
        if let Some(error) = Self::explain_by_name(recipe, step, expected, slots) {
            return error;
        }
        for slot in slots {
            if let Slot::Absent(Needed::Bios(bios)) = slot {
                return ImportError::MissingBios {
                    recipe: recipe.id.clone(),
                    bios: bios.clone(),
                };
            }
        }
        ImportError::MissingMember {
            recipe: recipe.id.clone(),
            member: step.name.clone(),
            sha1: expected,
        }
    }

    /// A name never accepts a member. It only explains why none was accepted.
    fn explain_by_name(
        recipe: &Recipe,
        step: &Step,
        expected: [u8; 20],
        slots: &[Slot<'_, '_>],
    ) -> Option<ImportError> {
        let wanted = base_name(&step.name);
        for slot in slots {
            let Slot::Present(source) = slot else {
                continue;
            };
            let same_name: Vec<usize> = source
                .store
                .entries()
                .iter()
                .take(MAX_ENTRIES)
                .enumerate()
                .filter(|(_, entry)| base_name(&entry.name) == wanted)
                .map(|(index, _)| index)
                .collect();
            if same_name.is_empty() {
                continue;
            }
            let mut actual: Vec<[u8; 20]> = Vec::new();
            for &index in &same_name {
                match source.store.read(index) {
                    Ok(data) => actual.push(Sha1::digest(&data).into()),
                    Err(error) => return Some(ImportError::Io(error)),
                }
            }
            let mut distinct = actual.clone();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() > 1 {
                let entries = source.store.entries();
                return Some(ImportError::Conflict(Conflict::Members {
                    recipe: recipe.id.clone(),
                    member: step.name.clone(),
                    archive: source.label.clone(),
                    entries: same_name.iter().map(|&i| entries[i].name.clone()).collect(),
                }));
            }
            let entry = &source.store.entries()[same_name[0]];
            if entry.size != step.size {
                return Some(ImportError::SizeMismatch {
                    member: step.name.clone(),
                    expected: step.size,
                    actual: entry.size,
                });
            }
            return Some(ImportError::HashMismatch {
                member: step.name.clone(),
                archive: source.label.clone(),
                expected,
                actual: actual[0],
            });
        }
        None
    }

    /// Import a `.neo` file held in memory (quirk 7).
    ///
    /// # Errors
    /// [`ImportError::Neo`] for a malformed container,
    /// [`ImportError::TooLarge`] over the image limit,
    /// [`ImportError::Conflict`] when two recipes pin the same regions,
    /// [`ImportError::NeoNeedsRecipe`], and for an identified recipe the errors
    /// of [`Importer::import_set`] about support.
    pub fn import_neo(&self, bytes: &[u8]) -> Result<Imported, ImportError> {
        if bytes.len() as u64 > MAX_IMAGE_BYTES + neo_format::HEADER_BYTES as u64 {
            return Err(ImportError::TooLarge {
                bytes: bytes.len() as u64,
            });
        }
        let neo = NeoFile::parse(bytes).map_err(ImportError::Neo)?;
        let (ngh, title) = (neo.ngh, neo.name.clone());
        let regions = into_regions(neo);
        let digests: BTreeMap<Region, [u8; 32]> = regions
            .iter()
            .map(|(region, data)| (*region, Sha256::digest(data).into()))
            .collect();
        let matches: Vec<&Recipe> = self
            .catalogue
            .recipes()
            .iter()
            .filter(|recipe| recipe.alias_of.is_none() && pins_match(recipe, &digests))
            .collect();
        let (recipe_id, cart_ram, via) = match matches.as_slice() {
            [] => {
                if self
                    .catalogue
                    .recipes()
                    .iter()
                    .any(|recipe| recipe.ngh == Some(ngh))
                {
                    return Err(ImportError::NeoNeedsRecipe { ngh });
                }
                (UNIDENTIFIED_RECIPE, 0, None)
            }
            [recipe] => {
                self.check_supported(recipe)?;
                (
                    recipe.id.as_str(),
                    recipe.cart_ram,
                    Some(Via::NormalizedHash),
                )
            }
            several => {
                return Err(ImportError::Conflict(Conflict::Recipes {
                    via: Via::NormalizedHash,
                    candidates: several.iter().map(|r| r.id.clone()).collect(),
                }));
            }
        };
        let mut image = PreparedImage::new(recipe_id, cart_ram).map_err(ImportError::Prepared)?;
        for (region, data) in regions {
            image
                .set_region(region, data)
                .map_err(ImportError::Prepared)?;
        }
        let cartridge = Cartridge::from_image(image).map_err(ImportError::Image)?;
        Ok(Imported {
            cartridge,
            via,
            title: Some(title),
        })
    }

    /// Import a single file by its magic: a prepared image or a `.neo`.
    ///
    /// # Errors
    /// The errors of [`Cartridge::from_bytes`] or [`Importer::import_neo`], and
    /// [`ImportError::NotIdentified`] for any other bytes.
    pub fn import_file(&self, bytes: &[u8]) -> Result<Imported, ImportError> {
        match file_kind(bytes) {
            FileKind::Prepared => Ok(Imported {
                cartridge: Cartridge::from_bytes(bytes).map_err(ImportError::Image)?,
                via: None,
                title: None,
            }),
            FileKind::Neo => self.import_neo(bytes),
            FileKind::Other => Err(ImportError::NotIdentified),
        }
    }

    /// Import a `.neo` file and apply per-region IPS/BPS/UPS patches to its
    /// normalized regions after recipe identification.
    ///
    /// # Errors
    /// Same as [`Importer::import_neo`] and [`super::patches::apply_cartridge_patches`].
    pub fn import_neo_patched(
        &self,
        bytes: &[u8],
        patches: &[super::patches::RegionPatch<'_>],
    ) -> Result<Imported, super::patches::PatchedImportError> {
        let mut imported = self.import_neo(bytes)?;
        if !patches.is_empty() {
            imported.cartridge =
                super::patches::apply_cartridge_patches(&imported.cartridge, patches)?;
        }
        Ok(imported)
    }

    /// Import a prepared image or `.neo` file and apply per-region IPS/BPS/UPS
    /// patches to its normalized regions before returning the cartridge identity.
    ///
    /// # Errors
    /// Same as [`Importer::import_file`] and [`super::patches::apply_cartridge_patches`].
    pub fn import_file_patched(
        &self,
        bytes: &[u8],
        patches: &[super::patches::RegionPatch<'_>],
    ) -> Result<Imported, super::patches::PatchedImportError> {
        let mut imported = self.import_file(bytes)?;
        if !patches.is_empty() {
            imported.cartridge =
                super::patches::apply_cartridge_patches(&imported.cartridge, patches)?;
        }
        Ok(imported)
    }
}

fn map_cmc_err(recipe: &str, err: CmcError) -> ImportError {
    let reason = match err {
        CmcError::UnalignedCLength { .. } => "C length is not a multiple of 4 bytes for CMC",
        CmcError::UnsupportedCSize { .. } => {
            "C size is not a power of two or 1.5x power of two groups for CMC"
        }
        CmcError::UnalignedSLength { .. } => "S size is not a multiple of 32 bytes for CmcS",
        CmcError::CShortForS { .. } => "C region is shorter than the requested CmcS size",
        CmcError::InvalidM1CryptLength { .. } => "M1-crypt length is invalid for CMC50",
    };
    ImportError::BadRecipe {
        recipe: recipe.to_owned(),
        reason,
    }
}

fn map_k2k2_err(recipe: &str, err: K2k2Error) -> ImportError {
    let reason = match err {
        K2k2Error::RegionTooShort { .. } => "P region is shorter than the K2k2P permuted span",
        K2k2Error::UnalignedLength { .. } => {
            "P length is not a multiple of the 512 KiB K2k2P block size"
        }
    };
    ImportError::BadRecipe {
        recipe: recipe.to_owned(),
        reason,
    }
}

fn base_name(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// The normalized regions of a `.neo`, in region order.
fn into_regions(neo: NeoFile) -> BTreeMap<Region, Vec<u8>> {
    let mut regions = BTreeMap::new();
    regions.insert(Region::P, neo.p);
    regions.insert(Region::S, neo.s);
    regions.insert(Region::M1, neo.m1);
    regions.insert(Region::VA, neo.va);
    if let Some(vb) = neo.vb {
        regions.insert(Region::VB, vb);
    }
    regions.insert(Region::C, neo.c);
    regions
}

/// A recipe identifies a `.neo` only if it pins every region it and the file
/// have, and they all match.
fn pins_match(recipe: &Recipe, digests: &BTreeMap<Region, [u8; 32]>) -> bool {
    let planned: Vec<_> = recipe
        .regions
        .iter()
        .filter_map(|plan| plan.region.cart().map(|region| (region, plan)))
        .collect();
    planned.len() == digests.len()
        && planned.iter().all(|(region, plan)| {
            matches!((digests.get(region), plan.norm_sha256), (Some(have), Some(pinned)) if *have == pinned)
        })
}

/// Place one member's bytes into a region. `None` means an operation reached
/// outside the region, which the recipe parser rules out.
fn place(region: &mut [u8], member: &[u8], step: &Step) -> Option<()> {
    let kind = step.kind()?;
    let mut position: u64 = 0;
    for chunk in &step.chunks {
        match *chunk {
            Chunk::Load { offset, len, .. } | Chunk::Continue { offset, len } => {
                put(region, member, position, len, kind, offset)?;
                position = position.checked_add(len)?;
            }
            Chunk::Skip { len } => position = position.checked_add(len)?,
            Chunk::Reload { offset, len } => put(region, member, 0, len, kind, offset)?,
            Chunk::Fill { .. } => return None,
        }
    }
    Some(())
}

fn put(
    region: &mut [u8],
    member: &[u8],
    from: u64,
    len: u64,
    kind: Kind,
    offset: u64,
) -> Option<()> {
    let from = usize::try_from(from).ok()?;
    let count = usize::try_from(len).ok()?;
    let source = member.get(from..from.checked_add(count)?)?;
    if kind == Kind::Copy {
        let start = usize::try_from(offset).ok()?;
        region
            .get_mut(start..start.checked_add(count)?)?
            .copy_from_slice(source);
        return Some(());
    }
    for (k, &byte) in (0_u64..).zip(source) {
        let at = usize::try_from(kind.destination(offset, k)).ok()?;
        *region.get_mut(at)? = byte;
    }
    Some(())
}
