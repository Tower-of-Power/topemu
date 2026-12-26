// SPDX-License-Identifier: MPL-2.0
//! Host discovery of whole ROM sets (ADR-0075 §3). Containers are only
//! search locations. A member's signature, never its path, supplies identity.

use crate::archive::{ArchiveFormat, MAX_ROM_CANDIDATES};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    fmt,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};
use top_core::arcade::{
    DriverRegistry, GameDef, Layout, MemberSource, RegionId, RomFlags, Signature, assemble_regions,
};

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
    UnsupportedCartridge(&'static str),
    MissingDisk(&'static str),
    WrongDisk(&'static str),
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
            Self::UnsupportedCartridge(set) => {
                write!(f, "Unsupported security cartridge for {set}")
            }
            Self::MissingDisk(name) => write!(f, "Missing disk {name}.chd"),
            Self::WrongDisk(name) => write!(f, "Wrong disk {name}.chd"),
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
#[derive(Debug)]
pub struct Resolved {
    pub game: &'static GameDef,
    pub members: Vec<(usize, Arc<[u8]>)>,
    pub disks: Vec<PathBuf>,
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
impl Pool {
    fn read(
        &mut self,
        path: &Path,
        accept: impl Fn(&str, u64, Option<u32>) -> bool,
    ) -> io::Result<()> {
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
            if accept(name, size, None) {
                self.members.push(Member {
                    name: name.into(),
                    sig: Signature::of(&bytes),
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
    if !container(path) {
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
    if let Some(game) =
        named(registry, path).filter(|g| !matches!(g.set.set_name, TEST | CPS3_TEST))
    {
        return Some(game);
    }
    if path.is_dir() && named(registry, path).is_none() {
        return None;
    }
    let mut pool = Pool::default();
    let layouts = registry
        .games
        .iter()
        .filter_map(|g| registry.resolve(g.set).ok().map(|layout| (g, layout)))
        .collect::<Vec<_>>();
    pool.read_layouts(path, &layouts).ok()?;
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
    // A renamed split set must supply its own program sockets. Even
    // individual program chips can be shared across unrelated systems.
    let mut matches = layouts.iter().filter_map(|(game, layout)| {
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
        .then_some(*game)
    });
    let game = matches.next()?;
    matches.next().is_none().then_some(game)
}

impl Pool {
    fn read_layouts(&mut self, path: &Path, layouts: &[(&GameDef, Layout)]) -> io::Result<()> {
        let mut lengths = BTreeSet::new();
        let mut directory = BTreeSet::new();
        for sig in layouts
            .iter()
            .flat_map(|(_, l)| l.loads())
            .filter_map(|l| l.signature)
        {
            lengths.insert(sig.length as u64);
            directory.insert((sig.length as u64, sig.crc32));
        }
        self.read(path, |_, size, crc| match crc {
            Some(crc) => directory.contains(&(size, crc)),
            None => lengths.contains(&size),
        })
    }
}

/// Find complete children of a named parent by verified sockets. Merged
/// collections can place a shared file under any sibling or at the root.
/// A split child remains discoverable under its own container.
///
/// # Errors
/// Returns an error if the archive cannot be inspected within the set limits.
pub fn merged_games(
    registry: &'static DriverRegistry,
    path: &Path,
) -> io::Result<Vec<&'static GameDef>> {
    let Some(base) = named(registry, path).filter(|_| extension(path, "zip") || path.is_dir())
    else {
        return Ok(Vec::new());
    };
    let layouts = registry
        .games
        .iter()
        .filter(|g| g.set.archive_parent.or(g.set.parent) == Some(base.set.set_name))
        .filter_map(|g| registry.resolve(g.set).ok().map(|layout| (g, layout)))
        .filter(|(_, l)| l.disks.is_empty())
        .collect::<Vec<_>>();
    if layouts.is_empty() {
        return Ok(Vec::new());
    }
    let mut pool = Pool::default();
    pool.read_layouts(path, &layouts)?;
    Ok(layouts
        .into_iter()
        .filter(|(_, layout)| complete(&pool, layout, false))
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
fn complete(pool: &Pool, layout: &Layout, include_optional: bool) -> bool {
    layout
        .loads()
        .iter()
        .filter(|l| include_optional || !l.entry.flags.contains(RomFlags::OPTIONAL))
        .filter_map(|l| l.signature)
        .all(|sig| pool.members.iter().any(|m| m.sig == sig))
}

/// Resolve a game in a named folder, split set, merged archive or self-contained set.
/// A selection must be the container game or a descendant.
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
    let base = named(registry, path).or_else(|| scan(registry, path));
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
    {
        return Err(Error::UnknownSet(game.set.set_name.into()));
    }
    let root = path.parent().unwrap_or(Path::new(""));
    let mut pool = Pool::default();
    // Keep at most one bad namesake per socket for diagnostics. Thousands
    // of unrelated same-sized clone chips must not exhaust the decode cap.
    let diagnostics = RefCell::new(BTreeSet::new());
    let wanted = |name: &str, size: u64, crc: Option<u32>| {
        layout.loads().iter().any(|l| {
            l.signature.is_some_and(|sig| {
                (sig.length as u64 == size && crc.is_none_or(|c| sig.crc32 == c))
                    || (l.entry.name.eq_ignore_ascii_case(name)
                        && (crc.is_none() || diagnostics.borrow_mut().insert(l.entry.name)))
            })
        })
    };
    pool.read(path, wanted)?;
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
            if complete(&pool, &layout, true) {
                break;
            }
            if other != path {
                pool.read(&other, wanted)?;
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
