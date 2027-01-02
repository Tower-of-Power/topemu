// SPDX-License-Identifier: MPL-2.0
//! Host discovery of whole ROM sets (ADR-0075 §3). Containers are only
//! search locations. A member's signature, never its path, supplies identity.

use crate::archive::{ArchiveFormat, MAX_ROM_CANDIDATES};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};
use top_core::arcade::{
    DriverRegistry, GameDef, Layout, Load, MemberSource, RegionId, RomFlags, Signature,
    assemble_regions, drivers::cps2,
};

pub mod cd;
pub mod gd;
pub mod mvs;
#[cfg(test)]
mod tests;
pub use top_core::arcade::RomError;

/// A filename alone cannot start a synthetic board.
pub const MARKER: &[u8] = top_families::Family::Arcade.claims().marks[0].bytes;
const TEST: &str = "test_board";
pub const CPS3_MARKER: &[u8] = b"TopEmu Arcade cps3_test\n";
const CPS3_TEST: &str = "cps3_test";
fn marker_length(size: u64) -> bool {
    size == MARKER.len() as u64 || size == CPS3_MARKER.len() as u64
}
const MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Rom(RomError),
    UnknownSet(String),
    InvalidMarker,
    /// The cartridge needs the network board, which is not emulated.
    NetworkBoard(&'static str),
    MissingDisk(&'static str),
    WrongDisk(&'static str),
    /// A disk with the right identity that cannot be read, and why.
    UnreadableDisk(&'static str, String),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Rom(RomError::Missing(name)) => write!(f, "Missing ROM member {name}"),
            Self::Rom(RomError::WrongLength(name) | RomError::WrongHash(name)) => {
                write!(f, "Wrong ROM member {name}")
            }
            Self::Rom(e) => write!(f, "Invalid ROM set: {e:?}"),
            Self::UnknownSet(name) => write!(f, "Unknown ROM set: {name}"),
            Self::InvalidMarker => f.write_str("Invalid Arcade test board marker"),
            Self::NetworkBoard(set) => {
                write!(
                    f,
                    "The network board of the {set} cartridge is not emulated"
                )
            }
            Self::MissingDisk(name) => write!(f, "Missing disk {name}.chd"),
            Self::WrongDisk(name) => write!(f, "Wrong disk {name}.chd"),
            Self::UnreadableDisk(name, reason) => {
                write!(f, "Cannot read disk {name}.chd: {reason}")
            }
        }
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<RomError> for Error {
    fn from(e: RomError) -> Self {
        Self::Rom(e)
    }
}

/// In declaration order. The index is stable across split and merged layouts.
pub struct Resolved {
    pub game: &'static GameDef,
    pub members: Vec<(usize, Arc<[u8]>)>,
    pub disks: Vec<PathBuf>,
}

// Members can include security media. Never print the payloads.
impl fmt::Debug for Resolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolved")
            .field("set", &self.game.set.set_name)
            .field("members", &self.members.len())
            .field("disks", &self.disks)
            .finish()
    }
}

struct Member {
    name: String,
    sig: Signature,
    bytes: Arc<[u8]>,
}
#[derive(Default)]
struct Pool {
    members: Vec<Member>,
    total: u64,
    marker: bool,
    cps3_marker: bool,
}
impl MemberSource for Pool {
    fn find(&self, name: &str, sig: Signature) -> Option<&[u8]> {
        self.members
            .iter()
            .find(|m| m.sig == sig)
            .or_else(|| {
                self.members
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case(name))
            })
            .map(|m| m.bytes.as_ref())
    }
}
// A directory CRC narrows the search but cannot finish it. Two different
// sockets can have the same size and CRC. Retire each SHA-1 independently.
#[derive(Default)]
struct Sockets {
    lengths: BTreeSet<u64>,
    pending: BTreeMap<(u64, u32), BTreeSet<[u8; 20]>>,
    diagnostics: BTreeSet<String>,
}

impl Sockets {
    fn new<'a>(loads: impl IntoIterator<Item = &'a Load>, diagnostics: bool) -> Self {
        let mut sockets = Self::default();
        for load in loads {
            if let Some(sig) = load.signature {
                sockets.lengths.insert(sig.length as u64);
                sockets
                    .pending
                    .entry((sig.length as u64, sig.crc32))
                    .or_default()
                    .insert(sig.sha1);
                if diagnostics {
                    sockets
                        .diagnostics
                        .insert(load.entry.name.to_ascii_lowercase());
                }
            }
        }
        sockets
    }

    fn accepts(&self, name: &str, size: u64, crc: Option<u32>) -> bool {
        let matched = match crc {
            Some(crc) => self
                .pending
                .get(&(size, crc))
                .is_some_and(|digests| !digests.is_empty()),
            None => self.lengths.contains(&size),
        };
        matched
            || (!self.diagnostics.is_empty()
                && self.diagnostics.contains(&name.to_ascii_lowercase()))
    }

    fn retain(&mut self, name: &str, sig: Signature) -> bool {
        // Preserve one wrong namesake for WrongHash/WrongLength even
        // when no good member is found anywhere in the dependency chain.
        let diagnostic =
            !self.diagnostics.is_empty() && self.diagnostics.remove(&name.to_ascii_lowercase());
        self.pending
            .get_mut(&(sig.length as u64, sig.crc32))
            .is_some_and(|digests| digests.remove(&sig.sha1))
            || diagnostic
    }
}

impl Pool {
    fn read(&mut self, path: &Path, sockets: &mut Sockets) -> io::Result<()> {
        // The archive visitor alternates directory and verified payload callbacks.
        let sockets = RefCell::new(sockets);
        let accept = |name: &str, size, crc| sockets.borrow().accepts(name, size, crc);
        let mut add = |name: &str, size: u64, reader: &mut dyn Read| {
            let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
            if !marker_length(size) && !accept(name, size, None) {
                return Ok(());
            }
            if size > MAX_BYTES - self.total {
                return Err(io::Error::other("ROM set exceeds 512 MiB"));
            }
            self.total += size;
            let mut bytes = Vec::new();
            reader.take(size + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != size {
                return Err(io::Error::other("Member length changed"));
            }
            if bytes == MARKER {
                self.marker = true;
            }
            if bytes == CPS3_MARKER {
                self.cps3_marker = true;
            }
            let sig = Signature::of(&bytes);
            if sockets.borrow_mut().retain(name, sig) {
                self.members.push(Member {
                    name: name.into(),
                    sig,
                    bytes: bytes.into(),
                });
            }
            Ok(())
        };
        if path.is_dir() {
            let mut count = 0;
            let mut folders = vec![path.to_owned()];
            while let Some(dir) = folders.pop() {
                for entry in fs::read_dir(&dir)? {
                    count += 1;
                    if count > MAX_ROM_CANDIDATES {
                        return Err(io::Error::other("Too many set members"));
                    }
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    if kind.is_dir() && dir == path {
                        folders.push(entry.path());
                    }
                    if !kind.is_file() || extension(&entry.path(), "chd") {
                        continue;
                    }
                    let size = entry.metadata()?.len();
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if marker_length(size) || accept(&name, size, None) {
                        add(&name, size, &mut File::open(entry.path())?)?;
                    }
                }
            }
            Ok(())
        } else if let Some(format) = ArchiveFormat::from_extension(path) {
            let candidate = |name: &str, size: u64, crc: Option<u32>| {
                let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
                accept(base, size, crc)
                    || (marker_length(size)
                        && crc.is_none_or(|value| {
                            [MARKER, CPS3_MARKER]
                                .iter()
                                .any(|m| Signature::of(m).crc32 == value)
                        }))
            };
            format.visit_set(File::open(path)?, &candidate, add)
        } else {
            let mut file = File::open(path)?;
            add("", file.metadata()?.len(), &mut file)
        }
    }
}
fn extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}
fn named(registry: &DriverRegistry, path: &Path) -> Option<&'static GameDef> {
    let name = if path.is_dir() {
        path.file_name()
    } else {
        path.file_stem()
    }?
    .to_str()?;
    registry
        .games
        .iter()
        .find(|game| game.set.set_name.eq_ignore_ascii_case(name))
}
/// Exclude firmware and peripheral archives before generic cartridge probing.
/// A Neo Geo inventory may contain machine records as well as games.
#[must_use]
pub fn support_archive(path: &Path) -> bool {
    if ArchiveFormat::from_extension(path).is_none() {
        return false;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = stem.to_ascii_lowercase();
    if matches!(name.as_str(), "qsound" | "qsound_hle" | "qsoundhle")
        || top_core::arcade::REGISTRY
            .auxiliary
            .iter()
            .any(|set| set.set_name == name)
    {
        return true;
    }
    crate::neogeo::inventory::builtin().is_ok_and(|inv| {
        inv.knows(&name)
            && !inv
                .named(&name)
                .any(|s| s.members.iter().any(|m| m.region == "P"))
    })
}

fn container(path: &Path) -> bool {
    matches!(
        ArchiveFormat::from_extension(path),
        Some(ArchiveFormat::Zip | ArchiveFormat::SevenZip)
    )
}
/// Return a library row before the host lists individual members. Only
/// explicitly named directories are sets, so a ROM root stays traversable.
#[must_use]
pub fn scan(registry: &'static DriverRegistry, path: &Path) -> Option<&'static GameDef> {
    if !container(path) && !extension(path, "arc") && !path.is_dir() {
        return None;
    }
    let candidate = named(registry, path);
    if let Some(game) = candidate
        && !matches!(game.set.set_name, TEST | CPS3_TEST)
        && !cps2::requires_program_match(game)
    {
        return Some(game);
    }
    if path.is_dir() && candidate.is_none() {
        return None;
    }
    let mut pool = Pool::default();
    let layouts = registry
        .games
        .iter()
        .filter_map(|g| registry.resolve(g.set).ok().map(|layout| (g, layout)))
        .collect::<Vec<_>>();
    // Discovery needs only the local program sockets. Leave firmware,
    // security media and graphics to the full audit.
    let programs = layouts
        .iter()
        .flat_map(|(_, layout)| layout.loads())
        .filter(|l| l.entry.region == RegionId::MainCpu);
    let mut sockets = Sockets::new(programs, false);
    pool.read(path, &mut sockets).ok()?;
    // A renamed split set must supply its own program sockets. Even
    // individual program chips can be shared across unrelated systems.
    let matches = layouts.iter().filter_map(|(game, layout)| {
        let mut programs = layout
            .loads()
            .iter()
            .filter(|l| {
                l.entry.region == RegionId::MainCpu
                    && l.signature.is_some()
                    && !l.entry.flags.contains(RomFlags::OPTIONAL)
                    && game.set.entries.iter().any(|e| std::ptr::eq(e, l.entry))
            })
            .peekable();
        (programs.peek().is_some()
            && programs.all(|l| pool.members.iter().any(|m| Some(m.sig) == l.signature)))
        .then_some((*game, layout))
    });
    // A verified name disambiguates a merged parent. An unrelated folder
    // must stay traversable, and a renamed archive can still match by content.
    if let Some(hint) = candidate.filter(|g| cps2::requires_program_match(g)) {
        if matches.clone().any(|(g, _)| std::ptr::eq(g, hint)) {
            return Some(hint);
        }
        if path.is_dir() {
            return None;
        }
    }
    if pool.cps3_marker
        && let Some(game) = registry.game(CPS3_TEST)
    {
        return (!pool.marker).then_some(game);
    }
    if pool.marker
        && let Some(game) = registry.game(TEST)
    {
        return Some(game);
    }
    let found = matches.collect::<Vec<_>>();
    match found[..] {
        [(game, _)] => Some(game),
        [] => None,
        _ => by_disc(path.parent().unwrap_or(Path::new("")), &found),
    }
}

/// Sets with the same chips differ only in the disc, so the disc beside the
/// archive says which one it is. Without a clear answer the archive is the
/// first set of the registry, and its start names the missing disc.
fn by_disc(root: &Path, sets: &[(&'static GameDef, &Layout)]) -> Option<&'static GameDef> {
    let (first, chips) = sets.first()?;
    if sets
        .iter()
        .any(|(_, l)| l.disks.is_empty() || l.loads() != chips.loads())
    {
        return None;
    }
    let mut present = sets
        .iter()
        .filter(|(g, l)| disks(root, g, l).is_ok_and(|found| found.len() == l.disks.len()));
    match (present.next(), present.next()) {
        (Some((game, _)), None) => Some(*game),
        _ => Some(*first),
    }
}

fn children(
    registry: &'static DriverRegistry,
    base: &GameDef,
) -> impl Iterator<Item = (&'static GameDef, Layout)> {
    let parent = base.set.set_name;
    registry
        .games
        .iter()
        .filter(move |g| g.set.archive_parent.or(g.set.parent) == Some(parent))
        .filter_map(move |g| registry.resolve(g.set).ok().map(|layout| (g, layout)))
}

/// The folders whose discs decide what the library lists for this archive, in
/// which `scan` found `set`: the children that `merged_games` adds, and the set
/// that `by_disc` took. Only those that exist: the first one has all the others,
/// so its own time changes when one of them appears. Empty when no disc decides.
#[must_use]
pub fn disk_folders(registry: &'static DriverRegistry, path: &Path, set: &str) -> Vec<PathBuf> {
    if !container(path) {
        return Vec::new();
    }
    let mut names = BTreeSet::new();
    let base = named(registry, path);
    if let Some(base) = base {
        names.extend(
            children(registry, base)
                .filter(|(_, layout)| !layout.disks.is_empty())
                .map(|(game, _)| game.set.set_name),
        );
        if !names.is_empty() {
            names.insert(base.set.set_name);
        }
    }
    // The chips gave this set, and not the name of the archive.
    if let Some(game) = registry.game(set)
        && base.is_none_or(|base| !std::ptr::eq(base, game))
    {
        for game in other_discs(registry, game) {
            names.insert(game.set.set_name);
            names.extend(game.set.archive_parent.or(game.set.parent));
        }
    }
    if names.is_empty() {
        return Vec::new();
    }
    let root = path.parent().unwrap_or(Path::new(""));
    std::iter::once(root.to_owned())
        .chain(names.into_iter().map(|name| root.join(name)))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// The sets among which `by_disc` chose this one, itself included. Empty when
/// the chips alone name it. Reads no archive.
fn other_discs(registry: &'static DriverRegistry, game: &GameDef) -> Vec<&'static GameDef> {
    let Ok(chips) = registry.resolve(game.set) else {
        return Vec::new();
    };
    if chips.disks.is_empty() {
        return Vec::new();
    }
    let same = |g: &&GameDef| {
        let layout = registry.resolve(g.set);
        layout.is_ok_and(|layout| layout.loads() == chips.loads())
    };
    let sets = registry.games.iter().filter(same).collect::<Vec<_>>();
    if sets.len() > 1 { sets } else { Vec::new() }
}

/// Find children with all required game sockets in a named parent.
/// Shared files can be under any sibling or at the root. Auxiliary BIOS
/// and device archives are checked by `resolve` with the firmware folder.
/// A child with disks needs all of them where `resolve` looks.
///
/// # Errors
/// Returns an error if the archive cannot be inspected within the set limits.
pub fn merged_games(
    registry: &'static DriverRegistry,
    path: &Path,
) -> io::Result<Vec<&'static GameDef>> {
    let Some(base) = named(registry, path).filter(|_| container(path) || path.is_dir()) else {
        return Ok(Vec::new());
    };
    let root = path.parent().unwrap_or(Path::new(""));
    let children = children(registry, base)
        .filter(|(g, l)| disks(root, g, l).is_ok_and(|found| found.len() == l.disks.len()))
        .map(|(game, layout)| {
            let required = layout
                .loads()
                .iter()
                .filter(|l| l.signature.is_some() && !l.entry.flags.contains(RomFlags::OPTIONAL))
                .filter(|l| {
                    !registry
                        .auxiliary
                        .iter()
                        .flat_map(|set| set.entries)
                        .any(|e| std::ptr::eq(e, l.entry))
                })
                .copied()
                .collect::<Vec<_>>();
            (game, required)
        })
        .filter(|(_, required)| !required.is_empty())
        .collect::<Vec<_>>();
    if children.is_empty() {
        return Ok(Vec::new());
    }
    let mut pool = Pool::default();
    let mut sockets = Sockets::new(children.iter().flat_map(|(_, loads)| loads), false);
    pool.read(path, &mut sockets)?;
    Ok(children
        .into_iter()
        .filter(|(_, loads)| complete(&pool, loads))
        .map(|(game, _)| game)
        .collect())
}

fn lookup(root: &Path, name: &str) -> impl Iterator<Item = PathBuf> {
    [
        root.join(format!("{name}.zip")),
        root.join(format!("{name}.7z")),
        root.join(name),
    ]
    .into_iter()
    .filter(|p| p.exists())
}
fn complete(pool: &Pool, loads: &[Load]) -> bool {
    loads
        .iter()
        .filter_map(|l| l.signature)
        .all(|sig| pool.members.iter().any(|m| m.sig == sig))
}

/// Resolve a game in a named folder, split set, merged archive or self-contained set.
/// A selection must be the container game, a descendant, or a set that differs
/// from it only in the disc.
///
/// # Errors
/// A refused marker, unknown selection, missing or mismatching member or disk,
/// invalid declaration, or unreadable archive.
pub fn resolve(
    registry: &'static DriverRegistry,
    path: &Path,
    firmware: &Path,
    selection: Option<&str>,
) -> Result<Resolved, Error> {
    // Explicit audits still diagnose incomplete named sets. If discovery
    // identified a different archive by signature, keep that selection.
    let base = match named(registry, path) {
        Some(game) if !cps2::requires_program_match(game) => Some(game),
        hint => scan(registry, path).or(hint),
    };
    let game = match selection {
        Some(name) => registry
            .game(name)
            .ok_or_else(|| Error::UnknownSet(name.into()))?,
        None => base.ok_or_else(|| {
            if extension(path, "arc") {
                Error::InvalidMarker
            } else {
                Error::UnknownSet(path.display().to_string())
            }
        })?,
    };
    let layout = registry.resolve(game.set)?;
    if let Some(base) = base
        && game.set.archive_parent != Some(base.set.set_name)
        && !layout.sets.iter().any(|s| s.set_name == base.set.set_name)
        && !other_discs(registry, base)
            .iter()
            .any(|g| std::ptr::eq(*g, game))
    {
        return Err(Error::UnknownSet(game.set.set_name.into()));
    }
    let root = path.parent().unwrap_or(Path::new(""));
    let mut pool = Pool::default();
    let mut sockets = Sockets::new(layout.loads(), true);
    pool.read(path, &mut sockets)?;
    if (game.set.set_name == TEST && !pool.marker)
        || (game.set.set_name == CPS3_TEST && !pool.cps3_marker)
    {
        return Err(Error::InvalidMarker);
    }
    let parents = game.set.archive_parent.into_iter();
    for name in parents.chain(layout.sets.iter().rev().skip(1).map(|s| s.set_name)) {
        let folders = std::iter::once(root).chain(
            (registry.game(name).is_none() && firmware != root && !firmware.as_os_str().is_empty())
                .then_some(firmware),
        );
        for other in folders.flat_map(|dir| lookup(dir, name)) {
            if complete(&pool, layout.loads()) {
                break;
            }
            if other != path {
                pool.read(&other, &mut sockets)?;
            }
        }
    }
    assemble_regions(&layout, &pool)?;
    let members = layout
        .loads()
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let sig = l.signature?;
            Some((i, pool.members.iter().find(|m| m.sig == sig)?.bytes.clone()))
        })
        .collect();
    let disks = disks(root, game, &layout)?;
    Ok(Resolved {
        game,
        members,
        disks,
    })
}

fn disks(root: &Path, game: &GameDef, layout: &Layout) -> Result<Vec<PathBuf>, Error> {
    let mut paths = Vec::new();
    for disk in &layout.disks {
        if disk.flags.contains(RomFlags::NO_DUMP) {
            continue;
        }
        let file = format!("{}.chd", disk.name);
        let parent = game.set.archive_parent.or(game.set.parent);
        let mut candidates = [Some(game.set.set_name), parent, Some("")]
            .into_iter()
            .flatten()
            .map(|dir| root.join(dir).join(&file));
        let Some(path) = candidates.find(|p| p.is_file()) else {
            if disk.flags.contains(RomFlags::OPTIONAL) {
                continue;
            }
            return Err(Error::MissingDisk(disk.name));
        };
        let mut file = File::open(&path)?;
        let header = chd::header::Header::try_read_header(&mut file)
            .map_err(|_| Error::WrongDisk(disk.name))?;
        if header.sha1() != Some(disk.sha1) {
            return Err(Error::WrongDisk(disk.name));
        }
        paths.push(path);
    }
    Ok(paths)
}
