// SPDX-License-Identifier: MPL-2.0
use std::{
    fmt,
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use sevenz_rust2::{BlockDecoder, Password};
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipReadOptions, read::Config, unstable::read::ZipIterable};

use crate::{
    DeclaredSystem, FamilyCandidates, FamilyChoice, FamilyError, FamilyResolution, Foreign, HEAD,
    has_rom_extension, identify, identify_family, jaguar,
};

/// Cheap directory-name iteration has a separate, high sanity ceiling.
pub const MAX_ARCHIVE_ENTRIES: usize = 100_000;
/// Bound payload-prefix decoding independently of documentation/directories.
pub const MAX_ROM_CANDIDATES: usize = 1024;
/// Stop unrelated archives after this many failed candidates and zero ROMs.
pub const MAX_INITIAL_MISSES: usize = 16;

/// The largest supported cartridge (32 MiB), with room for copier headers.
const MAX_MEMBER: u64 = 33 * 1024 * 1024;
/// The largest member of this name. A GBA image reaches the 64 MiB of the
/// Video Paks.
fn member_limit(name: &str) -> u64 {
    let gba = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("gba") || extension.eq_ignore_ascii_case("agb")
        });
    if gba {
        crate::gba::VIDEO_PAK_BYTES as u64
    } else {
        MAX_MEMBER
    }
}

/// Bound packed RAR inputs and the legacy ZIP decoders that buffer their stream.
const MAX_PACKED_MEMBER: u64 = 2 * MAX_MEMBER;
/// Bound 7z header and dictionary decoding and the RAR decoder workspace.
const DECODER_MEMORY_KIB: usize = 128 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    Legacy,
    Families,
    Library,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveFormat {
    Zip,
    SevenZip,
    Rar,
}

impl ArchiveFormat {
    #[must_use]
    pub fn from_prefix(head: &[u8]) -> Option<Self> {
        if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            Some(Self::Zip)
        } else if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
            Some(Self::SevenZip)
        } else if head.starts_with(b"Rar!\x1a\x07") {
            Some(Self::Rar)
        } else {
            None
        }
    }

    #[must_use]
    pub fn from_extension(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("zip") {
            Some(Self::Zip)
        } else if extension.eq_ignore_ascii_case("7z") {
            Some(Self::SevenZip)
        } else if extension.eq_ignore_ascii_case("rar") {
            Some(Self::Rar)
        } else {
            None
        }
    }

    /// Inspect cartridge prefixes without extracting files to disk.
    ///
    /// # Errors
    ///
    /// Returns an error if the archive cannot be opened, or if the scan is cancelled.
    pub fn scan(self, file: File, cancelled: impl Fn() -> bool) -> io::Result<ArchiveScan> {
        self.scan_members(file, cancelled, ScanMode::Legacy)
    }

    /// Scan for supported families, including members that require a
    /// pre-load choice. Each member carries its unresolved family hints.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be opened or the scan is cancelled.
    pub fn scan_families(
        self,
        file: File,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<ArchiveScan> {
        self.scan_members(file, cancelled, ScanMode::Families)
    }

    /// Scan all supported cartridge families with the desktop archive limit.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be opened or the scan is cancelled.
    pub fn scan_library(self, file: File, cancelled: impl Fn() -> bool) -> io::Result<ArchiveScan> {
        self.scan_members(file, cancelled, ScanMode::Library)
    }

    fn scan_members(
        self,
        file: File,
        cancelled: impl Fn() -> bool,
        mode: ScanMode,
    ) -> io::Result<ArchiveScan> {
        let mut members = Vec::new();
        let errors = self.visit(file, None, &cancelled, mode, None, |id, size, reader| {
            let prefix = read_prefix(reader, size)?;
            let legacy = identify(id.path(), &prefix, size);
            let family = if mode == ScanMode::Legacy {
                None
            } else {
                family_candidate(id.path(), &prefix, size, FamilyChoice::Auto, None)
            };
            let found = if mode == ScanMode::Legacy {
                legacy.is_ok()
            } else {
                family.is_some()
            };
            if found {
                members.push(Member {
                    prefix_sha256: Sha256::digest(&prefix[..prefix.len().min(HEAD)]).into(),
                    jaguar_headerless: jaguar_headerless(id.path(), &prefix, size),
                    id,
                    size,
                    header: if legacy == Err(Foreign::S32x) {
                        top_cart::Image::header_from_prefix(&prefix, size)
                            .ok()
                            .flatten()
                    } else {
                        legacy.ok().flatten()
                    },
                    family,
                });
                return Ok(Inspection {
                    found: true,
                    stop: false,
                });
            }
            Ok(Inspection::default())
        })?;
        let multiple = members.len() > 1;
        for member in &mut members {
            member.id.multiple = multiple;
        }
        Ok(ArchiveScan { members, errors })
    }

    /// A set can contain arbitrary filenames, including ROMs without suffixes.
    pub(crate) fn visit_set(
        self,
        file: File,
        candidate: &Candidate<'_>,
        mut member: impl FnMut(&str, u64, &mut dyn Read) -> io::Result<()>,
    ) -> io::Result<()> {
        let errors = self.visit(
            file,
            None,
            &|| false,
            ScanMode::Library,
            Some(candidate),
            |id, size, reader| {
                member(id.name(), size, reader)?;
                Ok(Inspection {
                    found: true,
                    stop: false,
                })
            },
        )?;
        match errors.into_iter().next() {
            Some(error) => Err(archive_error(error)),
            None => Ok(()),
        }
    }

    fn visit(
        self,
        file: File,
        selected: Option<&MemberId>,
        cancelled: &impl Fn() -> bool,
        mode: ScanMode,
        set: Option<&Candidate<'_>>,
        mut inspect: impl FnMut(MemberId, u64, &mut dyn Read) -> io::Result<Inspection>,
    ) -> io::Result<Vec<String>> {
        let mut visitor = Visitor {
            inspect: &mut inspect,
            selected: selected.is_some(),
            mode,
            set,
            attempts: 0,
            found: false,
            finished: false,
            errors: Vec::new(),
        };
        match self {
            Self::Zip => visit_zip(file, selected, cancelled, &mut visitor)?,
            Self::SevenZip => visit_7z(file, selected, cancelled, &mut visitor)?,
            Self::Rar => visit_rar(file, selected, cancelled, &mut visitor)?,
        }
        Ok(visitor.errors)
    }
}

#[derive(Default)]
struct Inspection {
    found: bool,
    stop: bool,
}

type Inspect<'a> = dyn FnMut(MemberId, u64, &mut dyn Read) -> io::Result<Inspection> + 'a;

// The central directory can reject unrelated sockets before spending
// any of the payload budget. A CRC is never proof of a match.
type Candidate<'a> = dyn Fn(&str, u64, Option<u32>) -> bool + 'a;

struct Visitor<'a> {
    set: Option<&'a Candidate<'a>>,
    inspect: &'a mut Inspect<'a>,
    selected: bool,
    mode: ScanMode,
    attempts: usize,
    found: bool,
    finished: bool,
    errors: Vec<String>,
}

impl Visitor<'_> {
    fn member_too_large(&self, name: &str, size: u64) -> bool {
        (self.mode != ScanMode::Families && size > member_limit(name)) || size > isize::MAX as u64
    }

    fn record(&mut self, name: &str, result: io::Result<Inspection>) -> bool {
        self.attempts += 1;
        let stop = match result {
            Ok(result) => {
                self.found |= result.found;
                result.stop
            }
            Err(error) => {
                self.errors.push(member_error(name, error));
                false
            }
        };
        if self.set.is_some() && self.attempts > MAX_ROM_CANDIDATES {
            self.errors.push(String::from("Too many set members"));
        }
        self.finished = stop
            || (!self.selected
                && (self.attempts >= MAX_ROM_CANDIDATES + usize::from(self.set.is_some())
                    || (!self.found && self.attempts >= MAX_INITIAL_MISSES)));
        self.finished
    }

    fn inspect(&mut self, id: MemberId, size: u64, reader: &mut dyn Read) -> bool {
        let name = id.name.clone();
        let result = (self.inspect)(id, size, reader);
        self.record(&name, result)
    }
}

/// Index and name both have to match when reopening a listed member.
#[derive(Clone, Debug)]
pub struct MemberId {
    index: usize,
    name: String,
    multiple: bool,
}

// Display context is not part of a member's identity: rescans keep row IDs
// stable when another cartridge is added to or removed from the archive.
impl PartialEq for MemberId {
    fn eq(&self, other: &Self) -> bool {
        (self.index, &self.name) == (other.index, &other.name)
    }
}
impl Eq for MemberId {}
impl std::hash::Hash for MemberId {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&(self.index, &self.name), state);
    }
}
impl PartialOrd for MemberId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for MemberId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.index, &self.name).cmp(&(other.index, &other.name))
    }
}

impl MemberId {
    fn new(index: usize, name: &str) -> Self {
        Self {
            index,
            name: name.into(),
            multiple: false,
        }
    }

    /// Reconstruct a library member locator. Reopening checks both its index
    /// and name against the current archive before reading any payload.
    #[must_use]
    pub fn listed(index: usize, name: String, multiple: bool) -> Self {
        Self {
            index,
            name,
            multiple,
        }
    }

    /// Whether the archive name needs a member name to disambiguate its rows.
    #[must_use]
    pub const fn shows_member_name(&self) -> bool {
        self.multiple
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Archive paths can use either separator. Only the basename is used
    /// for identification and display. No member name is opened on disk.
    #[must_use]
    pub fn path(&self) -> &Path {
        Path::new(self.name.rsplit(['/', '\\']).next().unwrap_or(&self.name))
    }
}

/// Whether a file of `size` bytes that starts with `head`, taken as a Jaguar
/// image, is a cartridge without its boot header.
#[must_use]
pub fn jaguar_headerless(path: &Path, head: &[u8], size: u64) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    jaguar::classify_declared(extension, head, size) == jaguar::Media::Headerless
}

#[derive(Debug)]
pub struct Member {
    pub id: MemberId,
    pub size: u64,
    pub prefix_sha256: [u8; 32],
    pub header: Option<[u8; 0x200]>,
    /// Taken as a Jaguar cartridge, the image lacks its boot header.
    pub jaguar_headerless: bool,
    /// Family hints from a family-aware scan.
    pub family: Option<FamilyCandidates>,
}

#[derive(Debug)]
pub struct ArchiveScan {
    pub members: Vec<Member>,
    pub errors: Vec<String>,
}

/// A loose cartridge, an archive to open, or a particular listed member.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Source {
    pub path: PathBuf,
    pub member: Option<MemberId>,
}

#[derive(Clone, Copy, Debug)]
pub enum CartridgeKind {
    MegaDrive,
    S32x,
}

impl CartridgeKind {
    fn accepts(self, id: &MemberId, head: &[u8], size: u64) -> bool {
        let identified = identify(id.path(), head, size);
        match self {
            Self::MegaDrive => identified.is_ok(),
            Self::S32x => identified == Err(Foreign::S32x),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::MegaDrive => "Mega Drive",
            Self::S32x => "32X",
        }
    }
}

#[derive(Clone, Copy)]
enum ReadKind {
    Legacy(CartridgeKind),
    Family(FamilyChoice, Option<DeclaredSystem>),
    Gba(FamilyChoice),
    Xegs,
    Library,
}

impl ReadKind {
    fn accepts(self, id: &MemberId, head: &[u8], size: u64) -> bool {
        match self {
            Self::Legacy(kind) => kind.accepts(id, head, size),
            Self::Family(choice, declared) => {
                family_candidate(id.path(), head, size, choice, declared).is_some()
            }
            Self::Gba(choice) => identify_family(Some(id.path()), head, size, None)
                .and_then(|candidate| candidate.resolve(choice))
                .is_ok_and(|resolution| resolution.family == crate::Family::GameBoyAdvance),
            Self::Xegs => {
                let header = if head.starts_with(b"CART") { 16 } else { 0 };
                crate::a8::Scheme::ALL
                    .iter()
                    .any(|scheme| scheme.geometry().bytes as u64 + header == size)
            }
            Self::Library => {
                family_candidate(id.path(), head, size, FamilyChoice::Auto, None).is_some()
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Legacy(kind) => kind.name(),
            Self::Gba(_) => "Game Boy Advance",
            Self::Xegs => "Atari XEGS",
            Self::Family(..) | Self::Library => "supported",
        }
    }
}

fn family_candidate(
    path: &Path,
    head: &[u8],
    size: u64,
    choice: FamilyChoice,
    declared: Option<DeclaredSystem>,
) -> Option<FamilyCandidates> {
    let candidate = identify_family(Some(path), head, size, declared).ok()?;
    match candidate.resolve(choice) {
        Ok(_) | Err(FamilyError::Ambiguous { .. } | FamilyError::AmbiguousAtari) => Some(candidate),
        Err(FamilyError::Foreign(Foreign::NotCartridge)) if candidate.sega_header.is_some() => {
            Some(candidate)
        }
        Err(_) => None,
    }
}

#[derive(Debug)]
pub struct ArchiveError(String);

impl fmt::Display for ArchiveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for ArchiveError {}

fn archive_error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, ArchiveError(message.into()))
}

impl Source {
    /// Reopen an exact member saved by a host. Loading verifies both fields.
    #[must_use]
    pub fn archive_member(path: PathBuf, index: usize, name: String) -> Self {
        Self {
            path,
            member: Some(MemberId {
                index,
                name,
                multiple: true,
            }),
        }
    }

    #[must_use]
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            member: None,
        }
    }

    #[must_use]
    pub fn game_path(&self) -> &Path {
        self.member
            .as_ref()
            .map_or(self.path.as_path(), MemberId::path)
    }

    /// A whole set inside a merged archive. The first index outside the
    /// archive entry range identifies a logical set, stable across repacks.
    /// The name must be resolved against the parent registry before launch.
    #[must_use]
    pub fn merged_set(path: impl Into<PathBuf>, name: &str) -> Self {
        Self::archive_member(path.into(), MAX_ARCHIVE_ENTRIES, name.into())
    }

    #[must_use]
    pub fn merged_set_name(&self) -> Option<&str> {
        self.member
            .as_ref()
            .filter(|m| m.index == MAX_ARCHIVE_ENTRIES)
            .map(MemberId::name)
    }

    /// A file-derived display title, shared by library, playback and exports.
    #[must_use]
    pub fn title(&self) -> String {
        let stem = |path: &Path| {
            path.file_stem()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        let archive = stem(&self.path);
        match &self.member {
            Some(member) if member.multiple => format!("{archive} — {}", stem(member.path())),
            _ => archive,
        }
    }

    /// Return the cartridge bytes and its source. For Open on an archive,
    /// choose the first matching member in archive order. A loose file is
    /// returned unchanged for the caller's existing loader.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable file or archive, or if the archive
    /// contains no matching readable member.
    pub fn read(&self, kind: CartridgeKind) -> io::Result<(Vec<u8>, Self)> {
        self.read_kind(ReadKind::Legacy(kind), None)
    }

    /// Return the cartridge bytes and its source, refusing loose files larger
    /// than the loader's cartridge size limit before reading them into memory.
    ///
    /// # Errors
    /// Returns an I/O or archive error, or refuses an oversized loose file.
    pub(crate) fn read_bounded(&self, kind: CartridgeKind) -> io::Result<(Vec<u8>, Self)> {
        self.read_kind(ReadKind::Legacy(kind), Some(MAX_MEMBER))
    }

    /// Read a supported family from a loose file or archive. Ambiguity is
    /// surfaced for the first candidate, so the caller can retry explicitly.
    ///
    /// # Errors
    /// Returns an I/O or archive error, or an `InvalidData` error carrying
    /// a typed `FamilyError` when a cartridge cannot be resolved.
    pub fn read_family(
        &self,
        choice: FamilyChoice,
        declared: Option<DeclaredSystem>,
    ) -> io::Result<(Vec<u8>, Self, FamilyResolution)> {
        let family_error = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let (bytes, source) = self.read_kind(ReadKind::Family(choice, declared), None)?;
        let len = u64::try_from(bytes.len()).map_err(io::Error::other)?;
        let resolution = identify_family(Some(source.game_path()), &bytes, len, declared)
            .and_then(|candidate| candidate.resolve(choice))
            .map_err(family_error)?;
        Ok((bytes, source, resolution))
    }

    /// Read the same member selected by the library scan before resolving
    /// its system. A host can look up a pre-load choice by full payload hash.
    ///
    /// # Errors
    /// Returns an I/O or archive error.
    pub fn read_library_payload(&self) -> io::Result<(Vec<u8>, Self)> {
        self.read_kind(ReadKind::Library, None)
    }

    /// Read a library cartridge with the same size limit for loose files as
    /// for archive members, for background hashing.
    ///
    /// # Errors
    /// Returns an I/O or archive error, or refuses an oversized cartridge.
    pub fn read_library_payload_bounded(&self) -> io::Result<(Vec<u8>, Self)> {
        let limit = self.path.to_str().map_or(MAX_MEMBER, member_limit);
        self.read_kind(ReadKind::Library, Some(limit))
    }

    pub(crate) fn read_gba(&self, choice: FamilyChoice) -> io::Result<(Vec<u8>, Self)> {
        self.read_kind(
            ReadKind::Gba(choice),
            Some(crate::gba::VIDEO_PAK_BYTES as u64),
        )
    }

    /// Read a loose cartridge or the first XEGS-sized raw or CART member.
    /// The caller still resolves the board and checks the member's family.
    ///
    /// # Errors
    /// Returns an I/O or archive error if no eligible member can be read.
    pub fn read_xegs_cartridge(&self) -> io::Result<(Vec<u8>, Self)> {
        self.read_kind(ReadKind::Xegs, Some(MAX_MEMBER))
    }

    fn read_kind(&self, kind: ReadKind, max_loose: Option<u64>) -> io::Result<(Vec<u8>, Self)> {
        let mut file = File::open(&self.path)?;
        let mut bytes = Vec::new();
        std::io::Read::by_ref(&mut file)
            .take(6)
            .read_to_end(&mut bytes)?;
        let format = ArchiveFormat::from_prefix(&bytes)
            .or_else(|| ArchiveFormat::from_extension(&self.path));
        let Some(format) = format else {
            if self.member.is_some() {
                return Err(missing_member());
            }
            if let Some(limit) = max_loose {
                let oversized =
                    || io::Error::new(io::ErrorKind::InvalidData, "Oversized cartridge");
                if file.metadata()?.len() > limit {
                    return Err(oversized());
                }
                file.take(limit - bytes.len() as u64 + 1)
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > limit {
                    return Err(oversized());
                }
            } else {
                file.read_to_end(&mut bytes)?;
            }
            return Ok((bytes, self.clone()));
        };
        file.seek(SeekFrom::Start(0))?;
        let mut loaded = None;
        let mut matches = 0;
        let mode = match kind {
            ReadKind::Legacy(_) => ScanMode::Legacy,
            ReadKind::Family(..) => ScanMode::Families,
            ReadKind::Gba(_) | ReadKind::Xegs | ReadKind::Library => ScanMode::Library,
        };
        let errors = format.visit(
            file,
            self.member.as_ref(),
            &|| false,
            mode,
            None,
            |id, size, reader| {
                let mut bytes = read_prefix(reader, size)?;
                if !kind.accepts(&id, &bytes, size) {
                    return Ok(Inspection::default());
                }
                matches += 1;
                // Once the selected cartridge and a sibling are known, the
                // display title is settled; no later payload needs inspecting.
                if loaded.is_some() {
                    return Ok(Inspection {
                        found: true,
                        stop: true,
                    });
                }
                // Read one byte beyond the declared length so an incorrect size
                // can't bypass the cap or suppress an end-of-stream CRC check.
                let prefix_len = bytes.len() as u64;
                reader.take(size + 1 - prefix_len).read_to_end(&mut bytes)?;
                if bytes.len() as u64 != size {
                    return Err(io::Error::other(
                        "Decoded size differs from the archive directory",
                    ));
                }
                let stop = self.member.is_some() || matches > 1;
                loaded = Some((
                    bytes,
                    Self {
                        path: self.path.clone(),
                        member: Some(id),
                    },
                ));
                Ok(Inspection { found: true, stop })
            },
        )?;
        if let Some((bytes, mut source)) = loaded {
            if let Some(id) = &mut source.member {
                id.multiple = self
                    .member
                    .as_ref()
                    .map_or(matches > 1, |wanted| wanted.multiple);
            }
            Ok((bytes, source))
        } else if let Some(error) = errors.into_iter().next() {
            Err(archive_error(error))
        } else if self.member.is_some() {
            Err(missing_member())
        } else {
            Err(archive_error(format!(
                "The archive contains no readable {} cartridges.",
                kind.name()
            )))
        }
    }
}

fn missing_member() -> io::Error {
    archive_error("The listed cartridge is missing or has changed. Rescan the game library.")
}

/// Read the ordinary scan prefix, extending it when cartridge identification
/// requires a complete digest, a later header or the footer.
///
/// # Errors
/// Returns an I/O error if the requested bytes cannot be read.
pub fn read_prefix(reader: &mut dyn Read, size: u64) -> io::Result<Vec<u8>> {
    let count = size.min(HEAD as u64);
    let mut prefix = Vec::new();
    reader.take(count).read_to_end(&mut prefix)?;
    let required = if top_cart::identify::needs_board_digest(&prefix, size)
        || top_cart::nes::corrections::needs_headerless_digest(size)
        || top_cart::a2600::needs_catalogue_digest(size)
        || top_cart::a5200::needs_full_digest(size)
    {
        size
    } else {
        let gamecom =
            usize::try_from(size).map_or(0, top_core::gamecom::Cartridge::header_prefix_len);
        count
            .max(top_cart::a7800::probe_length(&prefix, size))
            .max(gamecom as u64)
    };
    reader.take(required - count).read_to_end(&mut prefix)?;
    if prefix.len() as u64 != required {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Incomplete archive member",
        ));
    }
    Ok(prefix)
}

fn check_cancelled(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        return Err(io::Error::from(io::ErrorKind::Interrupted));
    }
    Ok(())
}

fn member_error(member: &str, error: impl fmt::Display) -> String {
    format!("{member}: {error}.")
}

fn oversized(name: &str, size: u64) -> io::Error {
    let mib = member_limit(name) / (1024 * 1024);
    archive_error(format!(
        "Uncompressed size of {size} bytes exceeds the {mib} MiB archive member limit"
    ))
}

fn visit_zip(
    file: File,
    selected: Option<&MemberId>,
    cancelled: &impl Fn() -> bool,
    visitor: &mut Visitor<'_>,
) -> io::Result<()> {
    let mut archive = ZipIterable::try_new(BufReader::new(file), Config::default())
        .map_err(|error| zip_open_error(&error))?;
    let entries = archive.files().map_err(|error| zip_open_error(&error))?;
    let mut index = 0;
    while index < MAX_ARCHIVE_ENTRIES {
        let Some(entry) = entries.next() else { break };
        check_cancelled(cancelled)?;
        let entry = entry.map_err(|error| zip_open_error(&error))?;
        let entry_index = index;
        index += 1;
        if selected.is_some_and(|wanted| wanted.index != entry_index) {
            continue;
        }
        let name = match entry.name() {
            Ok(name) => name,
            Err(error) => {
                if selected.is_some() {
                    return Err(missing_member());
                }
                visitor.errors.push(member_error(
                    &format!("ZIP entry {}", entry_index + 1),
                    error,
                ));
                continue;
            }
        };
        let id = MemberId::new(entry_index, &name);
        if selected.is_some_and(|wanted| *wanted != id) {
            return Err(missing_member());
        }
        if !entry.is_file() {
            continue;
        }
        if !visitor.set.map_or_else(
            || rom_member(&name),
            |accept| accept(&name, entry.size(), Some(entry.crc32())),
        ) {
            continue;
        }
        let size = entry.size();
        if size == 0 {
            continue;
        }
        let result = if entry.encrypted() {
            Err(archive_error("Encrypted ZIP entries are not supported"))
        } else if visitor.member_too_large(&name, size) {
            Err(oversized(&name, size))
        } else if matches!(
            entry.compression(),
            CompressionMethod::Shrink | CompressionMethod::Reduce(_) | CompressionMethod::Implode
        ) && entry.compressed_size() > MAX_PACKED_MEMBER
        {
            Err(archive_error(
                "Packed size exceeds the 66 MiB legacy ZIP limit",
            ))
        } else {
            match entry.with_reader(entries.reader_mut(), ZipReadOptions::default()) {
                Ok(mut entry) => {
                    if visitor.inspect(id, size, &mut entry) || selected.is_some() {
                        break;
                    }
                    continue;
                }
                Err(error) => Err(io::Error::other(error)),
            }
        };
        if visitor.record(id.name(), result) || selected.is_some() {
            break;
        }
    }
    Ok(())
}

fn zip_open_error(error: &zip::result::ZipError) -> io::Error {
    archive_error(format!("The ZIP archive could not be opened: {error}."))
}

fn rar_open_error(error: &rars::Error) -> io::Error {
    if matches!(
        error.root_cause(),
        rars::Error::NeedPassword
            | rars::Error::FeatureDisabled {
                feature: "encryption"
            }
            | rars::Error::UnsupportedEncryption { .. }
    ) {
        archive_error("Encrypted RAR archives are not supported.")
    } else {
        archive_error(format!("The RAR archive could not be opened: {error}."))
    }
}

fn visit_rar(
    file: File,
    selected: Option<&MemberId>,
    cancelled: &impl Fn() -> bool,
    visitor: &mut Visitor<'_>,
) -> io::Result<()> {
    check_cancelled(cancelled)?;
    // RAR counts the main and end headers too. Bound the total metadata
    // before allocating names and extra records, independently of payloads.
    let options = rars::ArchiveReadOptions::new()
        .with_max_header_count(MAX_ARCHIVE_ENTRIES as u64 + 2)
        .with_max_header_bytes(16 * 1024 * 1024)
        .with_max_reader_workspace_bytes(DECODER_MEMORY_KIB as u64 * 1024)
        .with_max_rar50_dictionary_bytes(DECODER_MEMORY_KIB as u64 * 1024)
        .with_strict_member_sizes(true);
    let archive = rars::ArchiveReader::read_reader_with_options(file, options)
        .map_err(|error| rar_open_error(&error))?;
    if archive.is_volume()
        || archive
            .member_refs()
            .any(|entry| entry.is_split_before() || entry.is_split_after())
    {
        return Err(archive_error(
            "Multi-volume RAR archives are not supported.",
        ));
    }
    if archive.is_solid() {
        return Err(archive_error("Solid RAR archives are not supported."));
    }
    if archive.has_encrypted_headers() {
        return Err(archive_error("Encrypted RAR archives are not supported."));
    }
    for (index, entry) in archive.member_refs().take(MAX_ARCHIVE_ENTRIES).enumerate() {
        check_cancelled(cancelled)?;
        if selected.is_some_and(|wanted| wanted.index != index) {
            continue;
        }
        // A lossy replacement could make a changed name match a saved ID.
        let Ok(name) = std::str::from_utf8(entry.name_bytes()) else {
            if selected.is_some() {
                return Err(missing_member());
            }
            continue;
        };
        if selected.is_some_and(|wanted| wanted.name != name) {
            return Err(missing_member());
        }
        if entry.is_directory() || entry.is_redirection() || !rom_member(name) {
            continue;
        }
        let meta = entry.to_owned().meta;
        let size = meta.unpacked_size;
        let limit = member_limit(name);
        let result = if meta.is_encrypted {
            Err(archive_error("Encrypted RAR entries are not supported"))
        } else if size > limit {
            Err(oversized(name, size))
        } else if meta.packed_size > MAX_PACKED_MEMBER {
            Err(archive_error("Packed size exceeds the 66 MiB RAR limit"))
        } else if size == 0 {
            continue;
        } else {
            let id = MemberId::new(index, name);
            archive
                .open_member(index, options.with_max_member_output_bytes(limit))
                .map_err(io::Error::other)
                .and_then(|mut reader| (visitor.inspect)(id, size, &mut reader))
        };
        if visitor.record(name, result) || selected.is_some() {
            break;
        }
    }
    Ok(())
}

fn visit_7z(
    file: File,
    selected: Option<&MemberId>,
    cancelled: &impl Fn() -> bool,
    visitor: &mut Visitor<'_>,
) -> io::Result<()> {
    let mut file = BufReader::new(file);
    let password = Password::empty();
    let archive = read_7z_header(&mut file, &password)?;
    if selected.is_some_and(|id| {
        archive
            .files
            .get(id.index)
            .is_none_or(|entry| entry.name() != id.name)
    }) {
        return Err(missing_member());
    }
    // Check names before creating any decoder. No ROM-like names means no
    // payload work, including solid installer archives.
    let candidates = candidate_indices(&archive, selected, visitor.set);
    if candidates.is_empty() {
        return Ok(());
    }
    for block in 0..archive.blocks.len() {
        check_cancelled(cancelled)?;
        if visitor.finished {
            break;
        }
        let start = archive.stream_map.block_first_file_index[block];
        let decoder = BlockDecoder::new_with_memory_limit(
            1,
            DECODER_MEMORY_KIB,
            block,
            &archive,
            &password,
            &mut file,
        );
        // Unreferenced blocks have zero-initialized stream-map indices. A
        // neighbouring block's start is not the end of this block's entries.
        let entries = decoder.entries();
        if entries.is_empty() {
            continue;
        }
        let end = start + entries.len();
        let first = candidates.partition_point(|&i| i < start);
        let after = candidates.partition_point(|&i| i < end);
        let candidates = &candidates[first..after];
        if candidates.is_empty() {
            continue;
        }
        let Some(last) = last_decodable(entries, start, candidates, selected.is_some(), visitor)
        else {
            continue;
        };
        if is_encrypted(&archive.blocks[block]) {
            if visitor.record(
                archive.files[start].name(),
                Err(archive_error("Encrypted 7z archives are not supported")),
            ) || selected.is_some()
            {
                break;
            }
            continue;
        }
        let mut index = 0;
        let mut done = false;
        let result = decoder.for_each_entries(&mut |entry, reader| {
            check_cancelled(cancelled)?;
            let current = index;
            index += 1;
            // The index was built before decoding. A preceding member may
            // already have supplied this socket, even within a solid block.
            if candidates.binary_search(&(start + current)).is_ok()
                && visitor
                    .set
                    .is_none_or(|accept| set_candidate_7z(entry, accept))
            {
                let id = MemberId::new(start + current, entry.name());
                done = visitor.inspect(id, entry.size(), reader);
            }
            // Leaving the block here avoids draining the final scan prefix.
            Ok(!done && current < last)
        });
        check_cancelled(cancelled)?;
        if let Err(error) = result {
            done |= visitor.record(archive.files[start].name(), Err(io::Error::other(error)));
        }
        if done || selected.is_some() {
            break;
        }
    }
    Ok(())
}

/// Decode the member that `choose` names by its index. A solid block decodes
/// every member before it, so those count towards `limit` too.
pub(crate) fn read_7z_member(
    file: File,
    choose: impl FnOnce(&[sevenz_rust2::ArchiveEntry]) -> io::Result<usize>,
    limit: u64,
    mut take: impl FnMut(&str, &mut dyn Read) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = BufReader::new(file);
    let password = Password::empty();
    let archive = read_7z_header(&mut file, &password)?;
    let wanted = choose(&archive.files)?;
    let block = archive
        .stream_map
        .file_block_index
        .get(wanted)
        .copied()
        .flatten()
        .ok_or_else(missing_member)?;
    let start = archive.stream_map.block_first_file_index[block];
    let size = archive.files[start..=wanted]
        .iter()
        .try_fold(0_u64, |sum, entry| sum.checked_add(entry.size()));
    if size.is_none_or(|size| size > limit) {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if is_encrypted(&archive.blocks[block]) {
        return Err(archive_error("Encrypted 7z archives are not supported."));
    }
    let mut index = start;
    let mut result = Err(missing_member());
    BlockDecoder::new_with_memory_limit(
        1,
        DECODER_MEMORY_KIB,
        block,
        &archive,
        &password,
        &mut file,
    )
    .for_each_entries(&mut |entry, reader| {
        let current = index;
        index += 1;
        if current == wanted {
            result = take(entry.name(), reader);
        }
        Ok(current < wanted)
    })
    .map_err(io::Error::other)?;
    result
}

fn is_encrypted(block: &sevenz_rust2::Block) -> bool {
    block
        .coders
        .iter()
        .any(|coder| coder.encoder_method_id() == sevenz_rust2::EncoderMethod::ID_AES256_SHA256)
}

fn set_candidate_7z(entry: &sevenz_rust2::ArchiveEntry, accept: &Candidate<'_>) -> bool {
    let crc = if entry.has_crc {
        u32::try_from(entry.crc).ok()
    } else {
        None
    };
    accept(entry.name(), entry.size(), crc)
}

fn candidate_indices(
    archive: &sevenz_rust2::Archive,
    selected: Option<&MemberId>,
    set: Option<&Candidate<'_>>,
) -> Vec<usize> {
    archive
        .files
        .iter()
        .take(MAX_ARCHIVE_ENTRIES)
        .enumerate()
        .filter_map(|(i, entry)| {
            (has_data(entry)
                && set.map_or_else(
                    || rom_member(entry.name()),
                    |accept| set_candidate_7z(entry, accept),
                )
                && selected.is_none_or(|wanted| wanted.index == i))
            .then_some(i)
        })
        .collect()
}

fn read_7z_header(
    file: &mut BufReader<File>,
    password: &Password,
) -> io::Result<sevenz_rust2::Archive> {
    sevenz_rust2::Archive::read_with_memory_limit(file, password, DECODER_MEMORY_KIB).map_err(
        |error| match &error {
            sevenz_rust2::Error::PasswordRequired => {
                archive_error("Encrypted 7z archives are not supported.")
            }
            sevenz_rust2::Error::UnsupportedCompressionMethod(method)
                if method == "AES256_SHA256" =>
            {
                archive_error("Encrypted 7z archives are not supported.")
            }
            _ => archive_error(format!("The 7z archive could not be opened: {error}.")),
        },
    )
}

fn last_decodable(
    entries: &[sevenz_rust2::ArchiveEntry],
    start: usize,
    candidates: &[usize],
    selected: bool,
    visitor: &mut Visitor<'_>,
) -> Option<usize> {
    let target = candidates
        .last()?
        .checked_sub(start)
        .filter(|&i| i < entries.len())?;
    if let Some(index) = entries[..=target]
        .iter()
        .position(|entry| visitor.member_too_large(entry.name(), entry.size()))
    {
        let entry = &entries[index];
        visitor.record(entry.name(), Err(oversized(entry.name(), entry.size())));
        if selected || visitor.finished {
            return None;
        }
        // Only a preceding ROM candidate warrants decoding the partial block.
        candidates
            .iter()
            .rev()
            .find_map(|&candidate| candidate.checked_sub(start).filter(|&i| i < index))
    } else {
        Some(target)
    }
}

pub(crate) fn has_data(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    entry.has_stream() && !entry.is_directory() && !entry.is_anti_item() && entry.size() != 0
}

/// Apply to every path component and both archive separators before decoding.
fn rom_member(name: &str) -> bool {
    let mut basename = "";
    for component in name.split(['/', '\\']) {
        if component == "." {
            continue;
        }
        let skipped_extension = Path::new(component).extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("app") || ext.eq_ignore_ascii_case("lproj")
        });
        if component.starts_with('.')
            || component.eq_ignore_ascii_case("__MACOSX")
            || skipped_extension
        {
            return false;
        }
        basename = component;
    }
    has_rom_extension(Path::new(basename))
}

#[cfg(test)]
#[path = "../tests/fixtures/rar.rs"]
mod rar_fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};
    use std::{
        fs,
        io::{Cursor, Write},
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    /// Board quirks 2 and 12. The system ROM hides the first 256 KiB of a
    /// large image. A partial dump has already omitted those bytes.
    #[test]
    fn gamecom_scans_find_the_same_header_as_the_cartridge_bus() {
        use crate::{Family, FamilyProvenance};
        use top_core::gamecom::Cartridge;

        let path = Path::new("program.bin");
        for (len, offset) in [
            (0x2000, 0),
            (0x8000, 0),
            (0x1_0000, 0),
            (0x2_0000, 0),
            (0x4_0000, 0),
            (0x8_0000, 0x4_0000),
            (0x10_0000, 0x4_0000),
            (0x1c_0000, 0),
            (0x20_0000, 0x4_0000),
        ] {
            let size = len as u64;
            let mut image = vec![0; len];
            image[offset + 5..offset + 14].copy_from_slice(b"TigerDMGC");
            image[offset + 26..offset + 28].copy_from_slice(&0x1234_u16.to_be_bytes());
            let prefix = read_prefix(&mut image.as_slice(), size).unwrap();
            for bytes in [&prefix[..], &image[..]] {
                let hints = identify_family(Some(path), bytes, size, None).unwrap();
                let found = hints.resolve(FamilyChoice::Auto).unwrap();
                assert_eq!(found.family, Family::Gamecom, "{len:x}");
                assert_eq!(found.provenance, FamilyProvenance::Header);
                assert!(!found.conflicting_hints);
                let foreign = Foreign::OtherSystem(Family::Gamecom.label());
                assert_eq!(identify(path, bytes, size), Err(foreign));
                assert_eq!(
                    hints.resolve_launch(FamilyChoice::Auto, true),
                    Err(FamilyError::Foreign(foreign))
                );
            }
            let cart = Cartridge::new(image.into()).unwrap();
            assert_eq!(cart.header().unwrap().id, 0x1234);
        }
    }

    #[test]
    fn gamecom_scan_reads_only_through_the_late_header_when_no_digest_is_due() {
        let size = 0x20_0000;
        let mut bytes = vec![0; 0x4_0021];
        bytes[0x4_0020] = 0x55;
        let mut reader = bytes.as_slice();
        let prefix = read_prefix(&mut reader, size).unwrap();
        assert_eq!(prefix.len(), 0x4_0020);
        assert_eq!(reader, &[0x55]);
        assert_eq!(
            read_prefix(&mut &bytes[..0x4_001f], size)
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        for len in [0x1c_0000, 0x20_0001, u64::MAX] {
            let mut reader = bytes.as_slice();
            assert_eq!(read_prefix(&mut reader, len).unwrap().len(), HEAD);
        }
    }

    #[test]
    fn gamecom_late_header_survives_zip_selection_and_reopening() {
        use crate::{Family, FamilyProvenance};

        let dir = tempfile::tempdir().unwrap();
        let mut image = vec![0; 0x10_0000];
        image[0x4_0005..0x4_000e].copy_from_slice(b"TigerDMGC");
        image[0xf_ffff] = 0xa5;
        let loose = dir.path().join("loose.bin");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("cartridges.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("nested/program.BIN", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();

        let scan = ArchiveFormat::Zip
            .scan_library(File::open(&archive).unwrap(), || false)
            .unwrap();
        assert!(scan.errors.is_empty());
        assert_eq!(scan.members.len(), 1);
        let member = &scan.members[0];
        let prefix_hash: [u8; 32] = Sha256::digest(&image[..HEAD]).into();
        assert_eq!(member.prefix_sha256, prefix_hash);
        let auto = FamilyChoice::Auto;
        let found = member.family.unwrap().resolve(auto).unwrap();
        assert_eq!(found.family, Family::Gamecom);
        assert_eq!(found.provenance, FamilyProvenance::Header);
        let id = &member.id;
        let listed = Source::archive_member(archive.clone(), id.index(), id.name().to_owned());
        for source in [Source::file(loose), Source::file(archive), listed] {
            let (bytes, _, resolved) = source.read_family(auto, None).unwrap();
            assert_eq!(resolved, found);
            assert_eq!(bytes, image);
        }
    }

    #[test]
    fn nes_scan_reads_whole_catalogue_sizes_without_claiming_unknown_payloads() {
        let size = 384 * 1024;
        let bytes = vec![0x92; size];
        let len = size as u64;
        assert!(top_cart::nes::corrections::needs_headerless_digest(len));
        assert!(!top_cart::nes::corrections::needs_headerless_digest(
            len - 1
        ));
        let read = read_prefix(&mut bytes.as_slice(), len).unwrap();
        assert_eq!(read, bytes);
        let candidates = identify_family(Some(Path::new("test.bin")), &read, len, None).unwrap();
        assert!(
            !candidates
                .resolve(FamilyChoice::Auto)
                .is_ok_and(|found| found.family == crate::Family::Nes)
        );
    }

    #[test]
    fn a7800_scan_reads_large_payloads_without_reading_envelope_trailers() {
        let payload = 147_456_u32;
        let payload_end = 128 + usize::try_from(payload).unwrap();
        let mut bytes = vec![0x5a; payload_end + 1024];
        bytes[0] = 4;
        bytes[1..10].copy_from_slice(b"ATARI7800");
        bytes[0x31..0x35].copy_from_slice(&payload.to_be_bytes());
        let mut reader = bytes.as_slice();
        let prefix = read_prefix(&mut reader, bytes.len() as u64).unwrap();
        assert_eq!(prefix, bytes[..payload_end]);
        assert_eq!(reader, &bytes[payload_end..]);

        let raw = &bytes[128..payload_end];
        let mut reader = raw;
        assert_eq!(read_prefix(&mut reader, raw.len() as u64).unwrap(), raw);
    }

    #[test]
    fn library_archive_skips_objects_without_the_bll_signature() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("objects.zip");
        let bll = [
            0x80, 0x08, 0x04, 0x00, 0x00, 0x0b, b'B', b'S', b'9', b'3', 0x00,
        ];
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (name, bytes) in [
            ("generic.o", b"\x7fELFobject".as_slice()),
            ("lynx.O", bll.as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();

        let scan = ArchiveFormat::Zip
            .scan_library(File::open(&path).unwrap(), || false)
            .unwrap();
        assert_eq!(scan.members.len(), 1);
        let (bytes, selected, resolved) = Source::file(path)
            .read_family(FamilyChoice::Auto, None)
            .unwrap();
        assert_eq!(bytes, bll);
        assert_eq!(selected.member, Some(scan.members[0].id.clone()));
        assert_eq!(resolved.family, crate::Family::Lynx);
    }

    #[test]
    fn lynx_resolver_shared_across_consumers_and_archives() {
        use top_cart::lynx::{ResolveOptions, resolve};

        let mut image = vec![0; 64];
        image[..10].copy_from_slice(&[b'L', b'Y', b'N', b'X', 0, 1, 0, 0, 1, 0]);
        image.extend_from_slice(&[0x42; 900]);

        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let loose = dir.path().join("test.lnx");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("test.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("nested/test.lnx", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();

        let scan = ArchiveFormat::Zip
            .scan_library(File::open(&archive).unwrap(), || false)
            .unwrap();
        assert_eq!(scan.members.len(), 1);
        let id = &scan.members[0].id;
        let member = Source::archive_member(archive, id.index(), id.name().to_owned());
        let (member_bytes, _, family) = member.read_family(FamilyChoice::Auto, None).unwrap();
        assert_eq!(family.family, crate::Family::Lynx);
        let (loose_bytes, _, _) = Source::file(loose)
            .read_family(FamilyChoice::Auto, None)
            .unwrap();

        let options = ResolveOptions::default();
        let pathless = resolve(&image, options).unwrap();
        assert_eq!(resolve(&loose_bytes, options).unwrap(), pathless);
        assert_eq!(resolve(&member_bytes, options).unwrap(), pathless);
    }

    #[test]
    fn atari_mapper_suffix_is_an_archive_candidate() {
        assert!(rom_member("nested/title.F8s"));
        let bytes = [0x02; 8192];
        let hints =
            identify_family(Some(Path::new("nested/title.F8s")), &bytes, 8192, None).unwrap();
        assert_eq!(
            hints.resolve(FamilyChoice::Auto),
            Err(FamilyError::AmbiguousAtari)
        );
        assert_eq!(
            top_cart::a2600::resolve(&bytes, Some("F8s"), None)
                .unwrap()
                .scheme,
            top_cart::a2600::Scheme::F8Sc,
        );
    }

    #[test]
    fn atari_catalogue_candidates_keep_the_full_tail() {
        let mut bytes = vec![0; 64 * 1024];
        bytes[0] = 0xff;
        for tail in [1, 2] {
            *bytes.last_mut().unwrap() = tail;
            let read = read_prefix(&mut bytes.as_slice(), bytes.len() as u64).unwrap();
            assert_eq!(read, bytes);
            assert_eq!(
                identify_family(None, &read, bytes.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto),
                Err(FamilyError::AmbiguousAtari)
            );
        }
    }

    #[test]
    fn family_scan_and_open_keep_ambiguity_and_large_members() {
        use crate::{Family, SmsImageFormat, sms_payload};

        let mut conflicting = vec![0; 0x8000];
        conflicting[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        conflicting[0x7fff] = 0x6c;
        let mut large = vec![0; usize::try_from(MAX_MEMBER).unwrap() + 1];
        *large.last_mut().unwrap() = 0xbd;
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("native.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (name, data) in [
            ("ambiguous.sms", conflicting.as_slice()),
            ("ambiguous.SG", conflicting.as_slice()),
            ("oversized.gg", large.as_slice()),
        ] {
            zip.start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();

        let scan = ArchiveFormat::Zip
            .scan_families(File::open(&path).unwrap(), || false)
            .unwrap();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.members.len(), 3);
        assert_eq!(
            scan.members[1].family.unwrap().resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Sg1000,
                second: Family::GameGear
            }),
        );
        let library = ArchiveFormat::Zip
            .scan_library(File::open(&path).unwrap(), || false)
            .unwrap();
        assert_eq!(library.members.len(), 2);
        assert!(library.errors.iter().any(|error| error.contains("33 MiB")));
        let (_, selected) = Source::file(&path).read_library_payload().unwrap();
        assert_eq!(selected.member, Some(library.members[0].id.clone()));
        let ambiguity = FamilyError::Ambiguous {
            first: Family::MasterSystem,
            second: Family::GameGear,
        };
        assert_eq!(
            scan.members[0].family.unwrap().resolve(FamilyChoice::Auto),
            Err(ambiguity)
        );

        let source = Source::file(path);
        let error = source.read_family(FamilyChoice::Auto, None).unwrap_err();
        assert_eq!(
            error.get_ref().unwrap().downcast_ref::<FamilyError>(),
            Some(&ambiguity)
        );
        let choice = FamilyChoice::Explicit(Family::GameGear);
        let (bytes, opened, resolution) = source.read_family(choice, None).unwrap();
        assert_eq!(opened.member.as_ref(), Some(&scan.members[0].id));
        assert_eq!(bytes, conflicting);
        assert_eq!(
            scan.members[0].family.unwrap().resolve(choice),
            Ok(resolution)
        );
        assert_eq!(
            identify_family(None, &bytes, bytes.len() as u64, None)
                .unwrap()
                .resolve(choice)
                .unwrap()
                .family,
            resolution.family
        );

        let selected = Source {
            member: Some(scan.members[2].id.clone()),
            ..source
        };
        let (bytes, opened, resolution) = selected.read_family(FamilyChoice::Auto, None).unwrap();
        assert_eq!(opened, selected);
        assert_eq!(resolution.family, Family::GameGear);
        assert_eq!(
            sms_payload(&bytes, SmsImageFormat::Raw),
            sms_payload(&large, SmsImageFormat::Raw)
        );
    }

    #[test]
    fn rar_bounds_headers_even_when_no_members_are_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("docs.rar");
        let entries = vec![("readme.txt", b"".as_slice()); MAX_ARCHIVE_ENTRIES + 1];
        fs::write(&path, rar_fixture::stored(&entries)).unwrap();
        let error = ArchiveFormat::Rar
            .scan_library(File::open(path).unwrap(), || false)
            .unwrap_err();
        assert!(error.to_string().contains("headers"), "{error}");
    }

    #[test]
    fn direct_selection_does_not_decode_a_corrupt_independent_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let sibling = vec![0x55; 64 * 1024];
        let wanted = vec![0x77; 1024];
        let members = [
            ("sibling.md", sibling.as_slice()),
            ("wanted.md", wanted.as_slice()),
        ];
        for format in [
            ArchiveFormat::Zip,
            ArchiveFormat::SevenZip,
            ArchiveFormat::Rar,
        ] {
            let mut bytes = match format {
                ArchiveFormat::Rar => rar_fixture::stored(&members),
                ArchiveFormat::Zip => {
                    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
                    for (name, data) in members {
                        writer
                            .start_file(
                                name,
                                SimpleFileOptions::default()
                                    .compression_method(CompressionMethod::Stored),
                            )
                            .unwrap();
                        writer.write_all(data).unwrap();
                    }
                    writer.finish().unwrap().into_inner()
                }
                ArchiveFormat::SevenZip => {
                    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
                    writer.set_content_methods(vec![EncoderMethod::COPY.into()]);
                    for (name, data) in members {
                        writer
                            .push_archive_entry(ArchiveEntry::new_file(name), Some(data))
                            .unwrap();
                    }
                    writer.finish().unwrap().into_inner()
                }
            };
            let start = bytes
                .windows(sibling.len())
                .position(|window| window == sibling)
                .unwrap();
            bytes[start] ^= 1;
            let path = dir.path().join("archive");
            fs::write(&path, bytes).unwrap();
            let selected = MemberId::new(1, "wanted.md");
            let mut decoded = Vec::new();
            let errors = format
                .visit(
                    File::open(&path).unwrap(),
                    Some(&selected),
                    &|| false,
                    ScanMode::Legacy,
                    None,
                    |id, size, reader| {
                        decoded.push(id);
                        assert_eq!(read_prefix(reader, size)?, wanted);
                        Ok(Inspection {
                            found: true,
                            stop: true,
                        })
                    },
                )
                .unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            assert_eq!(decoded, [selected]);
        }
    }

    #[test]
    fn last_decodable_rejects_empty_or_out_of_range_entries() {
        let mut inspect = |_, _, _: &mut dyn Read| -> io::Result<Inspection> {
            panic!("no payload should be decoded")
        };
        let mut visitor = Visitor {
            inspect: &mut inspect,
            selected: false,
            mode: ScanMode::Legacy,
            set: None,
            attempts: 0,
            found: false,
            finished: false,
            errors: Vec::new(),
        };
        assert_eq!(last_decodable(&[], 0, &[0], false, &mut visitor), None);
        let entries = [ArchiveEntry::new_file("game.md")];
        assert_eq!(last_decodable(&entries, 1, &[2], false, &mut visitor), None);
        assert_eq!(last_decodable(&entries, 1, &[0], false, &mut visitor), None);
        assert!(visitor.errors.is_empty());
    }

    #[test]
    fn an_archived_video_pak_fits_where_other_cartridges_do_not() {
        const PAK: u64 = 64 * 1024 * 1024;
        assert_eq!(member_limit("dir/Video.GBA"), PAK);
        assert_eq!(member_limit("video.agb"), PAK);
        assert_eq!(member_limit("cart.md"), MAX_MEMBER);
        assert_eq!(member_limit("gba"), MAX_MEMBER);

        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("pak.zip");
        let large = vec![0; usize::try_from(MAX_MEMBER).unwrap() + 1];
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.start_file(
            "video.gba",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(&large).unwrap();
        zip.finish().unwrap();
        let (bytes, _) = Source::file(&path).read_library_payload().unwrap();
        assert_eq!(bytes.len(), large.len());
        let (bounded, _) = Source::file(&path).read_library_payload_bounded().unwrap();
        assert_eq!(bounded.len(), large.len());
    }

    #[test]
    fn oversized_barrier_with_no_preceding_rom_never_starts_a_decoder() {
        let mut entries: Vec<_> = ["readme.txt", "huge.bin", "game.md"]
            .into_iter()
            .map(ArchiveEntry::new_file)
            .collect();
        entries[0].size = 10;
        entries[1].size = MAX_MEMBER + 1;
        entries[2].size = 1024;
        let mut inspect = |_, _, _: &mut dyn Read| -> io::Result<Inspection> {
            panic!("no payload should be decoded")
        };
        let mut visitor = Visitor {
            inspect: &mut inspect,
            selected: false,
            mode: ScanMode::Legacy,
            set: None,
            attempts: 0,
            found: false,
            finished: false,
            errors: Vec::new(),
        };
        assert_eq!(
            last_decodable(&entries, 0, &[1, 2], false, &mut visitor),
            None
        );
        assert_eq!(visitor.errors.len(), 1);
    }
}
