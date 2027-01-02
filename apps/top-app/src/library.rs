// SPDX-License-Identifier: MPL-2.0
//! The library folders, the controller bindings and the hotkeys as the
//! settings pages show them. Scans run on a worker thread so a large folder
//! does not stop the window.
//!
//! # Which system a file is listed under
//!
//! The library lists a file only under a system. The strength of the
//! evidence decides (`Listed::candidate`):
//!
//! - A file identified as one system is listed there.
//! - A Neo Geo ZIP that supports MVS also has an Arcade row. The rows share
//!   the file and settings key but select different launch paths.
//! - A file with a header, signature or known hash that fits several systems
//!   is listed under one of them, chosen by a fixed order: the order of the
//!   library sidebar with Master System ahead of Game Gear (`preference`),
//!   or for a disc the order of the dialog that asks for its system.
//! - Any other file is not listed, counted or searched. A size, a file
//!   extension that names no system, a mapper byte pattern or an Atari 7800
//!   footer (its collision rate is unknown, U-1835) is a guess, and a chip
//!   dump from an arcade archive passes those checks as easily as a game does.
//! - Console firmware is not a game and is not listed. Small images are known
//!   by hash. A Mega CD BIOS is known by its size, exactly 128 KiB, and a CD
//!   system name in its header, because unlisted and patched revisions have no
//!   known hash. A cartridge of exactly that size whose header names the Mega
//!   CD is therefore left out as well. That risk is accepted; it was not
//!   checked against a catalogue of games.
//!
//! Each game inside an archive is its own row, so an archive with one game and
//! stray files lists the game alone, and one with no game lists nothing.
//!
//! Starting a file whose system the scan could not settle records the system
//! it ran as (`library-meta.toml`), and the file is listed there from then
//! on, including one the scan had left out.
pub(crate) mod built_in;
mod cache;
mod scanner;

use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use cache::FileEntry;
pub(crate) use cache::Stamp;
pub(crate) use scanner::{Saved, Scanner};
#[cfg(test)]
use std::thread;

use crate::{
    launch::report::file_name,
    pairing::{Overrides, Pair},
};
use top_activity::small_step;
use top_content::{
    ArchiveFormat, DiscFamily, Family, FamilyCandidates, FamilyError, Foreign, HEAD, Source,
    identify,
};
use top_runtime::content::{PBC_KEY, cartridge_system, family_choice};
use top_runtime::{
    config::Config,
    input::{Binding, Button, Control, Layout, Port, RowOverride},
};
use top_ui::{
    Key, Modifiers,
    game_list::{CartridgeDetails, System},
    settings::{BindingRow, Folder, HotkeyRow, LibraryFolders, PortBindings},
    shell::{Hotkey, Hotkeys, KeyboardShortcut},
};

// The head a scan reads holds the header in every container (Q90).
const _: () = assert!(HEAD >= top_session::CARTRIDGE_HEADER_PREFIX);

/// A listed game: its file, its size when scanned, and the territories
/// its header declares, for the Region column (Q90).
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct Listed {
    #[serde(with = "cache::SourceData")]
    pub source: Source,
    pub size: u64,
    #[serde(with = "cache::family")]
    pub family: Option<Family>,
    pub pbc: bool,
    pub disc: Option<ListedDisc>,
    /// Where a file the scan could not settle is listed: the preferred
    /// system its evidence fits, or the one it last ran as. A row with
    /// neither this nor a settled system is remembered but not listed.
    #[serde(default, with = "cache::system")]
    pub candidate: Option<System>,
    #[serde(default)]
    pub disc_members: Vec<crate::disc_target::Member>,
    pub xband_compatible: bool,
    #[serde(default)]
    pub snes_xband_fingerprint: Option<(u16, u16)>,
    #[serde(default)]
    pub snes_xband_incompatible_board: Option<String>,
    #[serde(with = "cache::Details")]
    pub details: CartridgeDetails,
    pub region: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum ListedDisc {
    MegaCd,
    X32Cd,
    NeoGeoCd,
    Tdo,
    PcFx,
    Psx,
    Dc,
    Marty,
    MartyFloppy,
    Pippin,
    MegaLd,
    PceLd,
    PceCd,
    JaguarCd,
    Ambiguous,
    Saturn,
}

pub(crate) fn is_spc_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("spc"))
}

pub(crate) fn is_nsf_path(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("nsf")
            || ext.eq_ignore_ascii_case("nsf2")
            || ext.eq_ignore_ascii_case("nsfe")
    })
}

pub(crate) fn is_gsf_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gsf") || ext.eq_ignore_ascii_case("minigsf"))
}

/// A file the Music tab plays on its own, listed by its tag title.
pub(crate) fn is_music_path(path: &Path) -> bool {
    is_spc_path(path) || is_nsf_path(path) || is_gsf_path(path)
}

impl Listed {
    pub(crate) fn supports_mvs_row(&self) -> bool {
        self.details
            .neogeo
            .as_ref()
            .is_some_and(|set| !set.aes_only)
            && self.source.member.is_none()
            && self
                .source
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    }

    pub(crate) fn is_mvs_row(&self) -> bool {
        self.family == Some(Family::Arcade) && self.details.neogeo.is_some()
    }

    pub fn title(&self) -> String {
        let disc_title = matches!(
            self.disc,
            Some(ListedDisc::MegaLd | ListedDisc::PceLd | ListedDisc::Pippin)
        );
        if (disc_title
            || matches!(self.family, Some(Family::Arcade | Family::CpsChanger))
            || is_music_path(&self.source.path))
            && let Some(title) = &self.details.header_name
        {
            return title.clone();
        }
        self.source.title()
    }

    /// The scan settled on one system.
    pub fn settled(&self) -> bool {
        self.pbc
            || self.family.is_some()
            || self.disc.is_some_and(|disc| disc != ListedDisc::Ambiguous)
    }

    /// The file has a system to be listed under.
    pub fn is_listed(&self) -> bool {
        self.settled() || self.candidate.is_some()
    }

    pub fn resolved_disc(&self, config: &Config) -> Option<ListedDisc> {
        if self.disc == Some(ListedDisc::MegaCd)
            && crate::disc_target::uses_32x_cd(&self.disc_members, config)
        {
            Some(ListedDisc::X32Cd)
        } else {
            self.disc
        }
    }
}

/// One folder's part of a scan.
#[derive(Debug)]
pub(crate) struct FolderScan {
    pub path: PathBuf,
    pub games: usize,
    /// The folder itself could not be listed.
    pub error: Option<io::Error>,
}

#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub games: Vec<Listed>,
    pub folders: Vec<FolderScan>,
}

/// Opens a file for a scan: a reader and the file's length.
type Open<'a> = &'a dyn Fn(&Path) -> io::Result<(Box<dyn Read>, u64)>;

fn open(path: &Path) -> io::Result<(Box<dyn Read>, u64)> {
    let file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    Ok((Box::new(file), len))
}

/// Legacy save migration only looks for cartridges.
pub(crate) fn scan_cartridges(folders: &[PathBuf], stop: &AtomicBool) -> Option<Scan> {
    scan_with(folders, stop, &open, false)
}

#[cfg(test)]
pub(crate) fn scan(folders: &[PathBuf], stop: &AtomicBool) -> Option<Scan> {
    scan_with(folders, stop, &open, true)
}

fn scan_with(folders: &[PathBuf], stop: &AtomicBool, open: Open<'_>, discs: bool) -> Option<Scan> {
    let mut result = Scan::default();
    let options = ScanOptions::default();
    for folder in folders {
        let mut summary = FolderScan {
            path: folder.clone(),
            games: 0,
            error: None,
        };
        let walk = walk(folder, stop)?;
        summary.error = walk.error;
        for path in walk.paths {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            if discs || !disc_scan_path(&path) {
                let found = inspect(&path, stop, open, &options, None);
                summary.games += found.listed();
                result.games.extend(found.games);
            }
        }
        result.folders.push(summary);
    }
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    result.games.sort_unstable_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then_with(|| a.is_mvs_row().cmp(&b.is_mvs_row()))
    });
    result
        .games
        .dedup_by(|a, b| a.source == b.source && a.is_mvs_row() == b.is_mvs_row());
    Some(result)
}

#[derive(Default)]
struct ScanOptions {
    choices: Overrides,
    systems: Overrides,
    revision: [u8; 32],
}

fn inspect(
    path: &Path,
    stop: &AtomicBool,
    open: Open<'_>,
    options: &ScanOptions,
    cached: Option<&FileEntry>,
) -> FileEntry {
    let stamp = Stamp::read(path);
    let mmi = crate::launch::mld::is_mmi(path);
    let disc = disc_scan_path(path);
    if let Some(cached) = cached
        && stamp.is_some()
        && cached.stamp == stamp
        && cached.build == cache::CLASSIFIER
        && (disc || cached.revision == options.revision)
        && cached.dependencies.iter().all(cache::Dependency::unchanged)
        && cached.sidecar.as_ref().is_none_or(cache::Dependency::same)
    {
        let mut found = cached.clone();
        if found.automatic_companion {
            for game in &mut found.games {
                game.details.disc = companion_badge(path, None);
            }
        }
        return found;
    }
    let _step = small_step!(Library, "Look into {}", file_name(path));
    let mut found = FileEntry {
        stamp,
        revision: options.revision,
        build: cache::CLASSIFIER.into(),
        ..FileEntry::default()
    };
    if mmi {
        match top_content::mmi::MediaInfo::probe(path) {
            Ok(info) => {
                let mut game = listed(
                    Source::file(path),
                    stamp.map_or(0, |stamp| stamp.size),
                    None,
                    None,
                );
                game.disc = Some(if info.system == top_content::mmi::LdSystem::LdRom2 {
                    ListedDisc::PceLd
                } else {
                    ListedDisc::MegaLd
                });
                game.details.header_name = Some(info.name);
                game.details.code = info.catalog_id;
                game.region = info.region_code.map(|code| match code.as_str() {
                    "U" => "USA".into(),
                    "J" => "Japan".into(),
                    _ => code,
                });
                found.games.push(game);
            }
            Err(_) => found.stamp = None,
        }
    } else if disc {
        if let Ok(game) = inspect_disc(path, stop, &mut found) {
            found.games.extend(game);
        } else {
            // A missing set or CUE member or transient I/O failure can recover.
            found.stamp = None;
        }
    } else {
        // Before it is read, so that a change in between is seen next time.
        found.sidecar =
            top_content::intv::description_path(&Source::file(path)).map(cache::Dependency::new);
        match classify(path, open, &options.choices, &options.systems) {
            Ok(Some(Classified::Archive(format))) => {
                match scan_archive(path, format, stop, &options.systems) {
                    Ok(games) => found.games = games,
                    Err(_) => found.stamp = None,
                }
            }
            Ok(Some(Classified::Game(game, automatic_companion))) => {
                found.automatic_companion = automatic_companion;
                if matches!(game.family, Some(Family::Arcade | Family::CpsChanger)) {
                    list_sets(&mut found, *game, top_runtime::family::arcade::merged_sets);
                } else {
                    found.games.push(*game);
                    found.add_mvs_row();
                }
            }
            Ok(None) => {}
            Err(_) => found.stamp = None,
        }
    }
    if stamp != Stamp::read(path) {
        found.stamp = None;
    }
    found
}

pub(crate) fn disc_scan_path(path: &Path) -> bool {
    crate::launch::mld::is_mmi(path)
        || crate::launch::ngcd::disc_extension(path)
        || crate::disc_target::is_playlist(path)
}

fn inspect_disc(
    path: &Path,
    stop: &AtomicBool,
    found: &mut FileEntry,
) -> io::Result<Option<Listed>> {
    use top_content::DiscIdentification;

    let cancelled = || stop.load(Ordering::Relaxed);
    let options = top_content::ImportOptions::cancelling(&cancelled);
    let size = found.stamp.map_or(0, |stamp| stamp.size);
    let playlist = crate::disc_target::is_playlist(path);
    let primary = if playlist {
        None
    } else {
        let canonical = fs::canonicalize(path)?;
        let evidence = probe_disc(&canonical, &options, &mut found.dependencies)?;
        Some((canonical, evidence))
    };
    let mut game = listed(Source::file(path), size, None, None);
    if let Some((canonical, evidence)) = &primary {
        game.disc = listed_disc(evidence.identification);
        if let DiscIdentification::Ambiguous { candidates } = evidence.identification {
            // The dialog that asks for the system offers them in this order.
            game.candidate = candidates.iter().find_map(disc_system);
        }
        if game.disc == Some(ListedDisc::Tdo) {
            game.details.header_name = crate::launch::tdo::opera_volume_name(evidence);
        }
        if game.disc == Some(ListedDisc::Pippin) {
            game.details.header_name = pippin_title(evidence);
        }
        if game.disc != Some(ListedDisc::MegaCd) {
            return Ok(game.disc.map(|_| game));
        }
        game.disc_members.push(crate::disc_target::Member::new(
            canonical,
            evidence.sega_target_hint,
        ));
        if let Some(parent) = canonical.parent() {
            // Adding a numbered sibling changes the set without changing this image.
            found
                .dependencies
                .push(cache::Dependency::new(parent.to_owned()));
        }
    }

    let paths = match top_runtime::mdcd::disc_set_paths(path) {
        Ok(paths) => paths,
        Err(_) if primary.is_some() => return Ok(Some(game)),
        Err(error) => return Err(error),
    };
    let mut sega = false;
    let mut other = None;
    for (index, member) in paths.into_iter().enumerate() {
        if primary.as_ref().is_some_and(|(path, _)| *path == member) {
            continue;
        }
        let evidence = match probe_disc(&member, &options, &mut found.dependencies) {
            Ok(evidence) => evidence,
            Err(error) if playlist => return Err(error),
            Err(_) => {
                // A healthy numbered disc keeps its row. Watch the broken
                // sibling's inputs so a repair can refresh the set's hint.
                if member
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("cue"))
                    && let Ok(paths) = top_content::cue_watch_paths(&member)
                {
                    found
                        .dependencies
                        .extend(paths.into_iter().map(cache::Dependency::new));
                }
                continue;
            }
        };
        if playlist && index == 0 {
            other = playlist_disc(evidence.identification);
            if other == Some(ListedDisc::Pippin) {
                game.details.header_name = pippin_title(&evidence);
            }
        }
        if other == Some(ListedDisc::Marty)
            && !top_content::marty::accepts_disc(index, evidence.identification)
        {
            return Ok(None);
        }
        if other.is_some() {
            continue;
        }
        if playlist && !evidence.allows_sega_tray() {
            return Ok(None);
        }
        sega |= evidence.identification == DiscIdentification::Identified(DiscFamily::Sega);
        game.disc_members.push(crate::disc_target::Member::new(
            &member,
            evidence.sega_target_hint,
        ));
    }
    if other.is_some() {
        game.disc = other;
        return Ok(Some(game));
    }
    if playlist && !sega {
        return Ok(None);
    }
    game.disc = Some(ListedDisc::MegaCd);
    Ok(Some(game))
}

/// These systems identify a playlist by its first disc. Mega CD checks
/// every member for compatibility with the tray.
fn playlist_disc(identification: top_content::DiscIdentification) -> Option<ListedDisc> {
    use ListedDisc::{Dc, Marty, PcFx, Pippin, Psx};

    listed_disc(identification).filter(|disc| matches!(disc, PcFx | Psx | Dc | Marty | Pippin))
}

/// Classic HFS does not store a script in the volume name. Use the
/// printable ASCII subset common to the Roman and Japanese discs and
/// fall back to the file title for names that need a script choice.
fn pippin_title(evidence: &top_content::DiscEvidence) -> Option<String> {
    let name = &evidence.pippin.as_ref()?.name;
    let text = std::str::from_utf8(name).ok()?.trim();
    (text.is_ascii() && !text.is_empty() && !text.chars().any(char::is_control))
        .then(|| text.to_owned())
}

fn listed_disc(identification: top_content::DiscIdentification) -> Option<ListedDisc> {
    use top_content::DiscIdentification::{Ambiguous, AudioOnly, Empty, Identified, Unidentified};

    match identification {
        Identified(DiscFamily::Sega) => Some(ListedDisc::MegaCd),
        Identified(DiscFamily::NeoGeoCd) => Some(ListedDisc::NeoGeoCd),
        Identified(DiscFamily::Tdo) => Some(ListedDisc::Tdo),
        Identified(DiscFamily::PceCd) => Some(ListedDisc::PceCd),
        Identified(DiscFamily::JaguarCd) => Some(ListedDisc::JaguarCd),
        Identified(DiscFamily::PcFx) => Some(ListedDisc::PcFx),
        Identified(DiscFamily::PlayStation) => Some(ListedDisc::Psx),
        Identified(DiscFamily::Dreamcast) => Some(ListedDisc::Dc),
        Identified(DiscFamily::Marty) => Some(ListedDisc::Marty),
        Identified(DiscFamily::Pippin) => Some(ListedDisc::Pippin),
        Ambiguous { .. } => Some(ListedDisc::Ambiguous),
        Identified(DiscFamily::Saturn) => Some(ListedDisc::Saturn),
        Identified(DiscFamily::Cdi) | Unidentified | AudioOnly | Empty => None,
    }
}

fn probe_disc(
    path: &Path,
    options: &top_content::ImportOptions<'_>,
    dependencies: &mut Vec<cache::Dependency>,
) -> io::Result<top_content::DiscEvidence> {
    dependencies.push(cache::Dependency::new(path.to_owned()));
    let probe = top_content::probe_disc_file(path, options).map_err(io::Error::other)?;
    dependencies.extend(probe.members.into_iter().map(cache::Dependency::new));
    Ok(probe.evidence)
}

#[derive(Default)]
struct Walk {
    paths: Vec<PathBuf>,
    error: Option<io::Error>,
}

/// List regular files, preserving partial results on I/O errors. An
/// incomplete traversal cannot mark the root fully covered or prune rows.
///
/// A symbolic link to a file is listed under its own path. A link to a folder
/// is not followed, so no link can make the walk loop.
fn walk(directory: &Path, stop: &AtomicBool) -> Option<Walk> {
    let mut walk = Walk::default();
    let mut links = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(dir) = pending.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        if top_runtime::family::scan_set(&dir).is_some() {
            walk.paths.push(dir);
            continue;
        }
        let listing = match fs::read_dir(dir) {
            Ok(listing) => listing,
            Err(error) => {
                walk.error.get_or_insert(error);
                continue;
            }
        };
        for entry in listing {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
                Ok((kind, path)) if kind.is_dir() => pending.push(path),
                Ok((kind, path)) if kind.is_file() => walk.paths.push(path),
                Ok((kind, path)) if kind.is_symlink() => links.push(path),
                Ok(_) => {}
                Err(error) => {
                    walk.error.get_or_insert(error);
                }
            }
        }
    }
    follow_links(directory, links, &mut walk.paths, stop)?;
    walk.paths.sort_unstable();
    Some(walk)
}

/// Add the links that lead to a file, once per file and only when the file
/// is outside `directory`: one inside it is already listed. A link that is
/// broken or loops is not an error, so it does not stop a rescan from
/// removing rows.
fn follow_links(
    directory: &Path,
    mut links: Vec<PathBuf>,
    paths: &mut Vec<PathBuf>,
    stop: &AtomicBool,
) -> Option<()> {
    if links.is_empty() {
        return Some(());
    }
    let root = directory.canonicalize().ok();
    // The same link wins on every scan.
    links.sort_unstable();
    let mut seen = HashSet::new();
    for link in links {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        if let Ok(target) = link.canonicalize()
            && target.is_file()
            && root.as_ref().is_none_or(|root| !target.starts_with(root))
            && seen.insert(target)
        {
            paths.push(link);
        }
    }
    Some(())
}

fn set_row(
    source: Source,
    size: u64,
    family: Family,
    info: &top_runtime::family::SetInfo,
) -> Listed {
    let mut game = listed(source, size, Some(family), None);
    game.details.header_name = Some(info.title.into());
    game.details.code = Some(info.set_name.into());
    if family == Family::Arcade {
        game.details.arcade_board = Some(info.board.into());
    }
    game.details.parent_set = info.parent_set.map(str::to_owned);
    game
}

// Match the loader's depth and ignore disk companions and host metadata.
fn set_size(path: &Path, nested: bool) -> io::Result<u64> {
    let mut size = 0_u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.')
            || path.extension().is_some_and(|s| {
                ["chd", "txt", "nfo", "xml", "png", "jpg"]
                    .iter()
                    .any(|ext| s.eq_ignore_ascii_case(ext))
            })
        {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_file() {
            size = size.saturating_add(entry.metadata()?.len());
        } else if nested && kind.is_dir() {
            size = size.saturating_add(set_size(&path, false)?);
        }
    }
    Ok(size)
}

type MergedSets = fn(&Path) -> io::Result<Vec<(Source, top_runtime::family::SetInfo)>>;

// A loose child may duplicate a verified member of a merged parent. Only
// suppress that revision when the parent actually supplies all its sockets.
fn sibling_sets(
    game: &Listed,
    directory: bool,
    has_children: bool,
    merged_sets: MergedSets,
) -> io::Result<HashSet<String>> {
    let mut siblings = HashSet::new();
    let Some(parent) = game.source.path.parent() else {
        return Ok(siblings);
    };
    for file in fs::read_dir(parent)? {
        let path = file?.path();
        if !matches!(
            ArchiveFormat::from_extension(&path),
            Some(ArchiveFormat::Zip | ArchiveFormat::SevenZip)
        ) || !path.is_file()
        {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        siblings.insert(name.to_ascii_lowercase());
        let matches = |code: &str| name.eq_ignore_ascii_case(code);
        if directory
            && (game.details.parent_set.as_deref().is_some_and(matches)
                || (has_children && game.details.code.as_deref().is_some_and(matches)))
            && let Ok(merged) = merged_sets(&path)
        {
            siblings.extend(merged.into_iter().map(|(_, set)| set.set_name.to_owned()));
        }
    }
    Ok(siblings)
}

fn list_sets(found: &mut FileEntry, game: Listed, merged_sets: MergedSets) {
    let path = &game.source.path;
    let directory = path.is_dir();
    // Before the sets are read, so that a change in between is seen next time.
    if game.family == Some(Family::Arcade) {
        let set = game.details.code.as_deref().unwrap_or_default();
        let folders = top_runtime::family::arcade::disk_folders(path, set);
        found
            .dependencies
            .extend(folders.into_iter().map(cache::Dependency::new));
    }
    let children = if game.family == Some(Family::Arcade) && game.size != 0 {
        merged_sets(path).unwrap_or_else(|_| {
            found.stamp = None;
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let mut siblings = HashSet::new();
    if (directory || !children.is_empty())
        && let Some(parent) = path.parent()
    {
        found
            .dependencies
            .push(cache::Dependency::new(parent.to_owned()));
        match sibling_sets(&game, directory, !children.is_empty(), merged_sets) {
            Ok(names) => siblings = names,
            Err(_) => found.stamp = None,
        }
    }
    // A folder cannot use its inode length as game size. Its chips can
    // change in place without touching that inode's timestamp either.
    let size = game.size;
    if directory {
        found.stamp = None;
    }
    if size != 0
        && !(directory
            && game
                .details
                .code
                .as_ref()
                .is_some_and(|name| siblings.contains(name)))
    {
        found.games.push(game);
    }
    for (source, info) in children {
        if !siblings.contains(info.set_name) {
            found
                .games
                .push(set_row(source, size, Family::Arcade, &info));
        }
    }
}

enum Classified {
    Game(Box<Listed>, bool),
    Archive(ArchiveFormat),
}

enum MusicCheck {
    NotMusic,
    Ignore,
    Track(Box<Listed>),
}

fn classify_music_track(path: &Path) -> MusicCheck {
    if is_spc_path(path) {
        let Ok(meta) = top_runtime::snes_spc::SpcFile::metadata_from_file(path) else {
            return MusicCheck::Ignore;
        };
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let mut game = listed(Source::file(path), size, Some(Family::Snes), None);
        game.details.header_name = meta.title.or(meta.game);
        game.details.publisher = meta.artist;
        game.details.console_badge = Some("SPC".into());
        game.details.file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return MusicCheck::Track(Box::new(game));
    }
    if is_nsf_path(path) {
        let Ok(meta) = top_runtime::nes_nsf::NsfFile::metadata_from_file(path) else {
            return MusicCheck::Ignore;
        };
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let mut game = listed(Source::file(path), size, Some(Family::Nes), None);
        game.details.console_badge = Some(meta.badge_label().into());
        game.details.header_name = meta.title;
        game.details.publisher = meta.artist;
        game.details.file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        game.region = Some(meta.region.label().into());
        return MusicCheck::Track(Box::new(game));
    }
    if is_gsf_path(path) {
        let Ok(meta) = top_runtime::gba_gsf::GsfTrackMetadata::from_file(path) else {
            return MusicCheck::Ignore;
        };
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let mut game = listed(Source::file(path), size, Some(Family::GameBoyAdvance), None);
        game.details.header_name = meta.title;
        game.details.publisher = meta.artist;
        game.details.console_badge = Some("GSF".into());
        game.details.file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return MusicCheck::Track(Box::new(game));
    }
    // A shared library is only ever loaded by the tracks that name it.
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gsflib"))
    {
        return MusicCheck::Ignore;
    }
    MusicCheck::NotMusic
}

/// Use the same identification evidence as Open and read its normalized metadata.
fn classify(
    path: &Path,
    open: Open<'_>,
    choices: &Overrides,
    systems: &Overrides,
) -> io::Result<Option<Classified>> {
    match classify_music_track(path) {
        MusicCheck::Track(game) => return Ok(Some(Classified::Game(game, false))),
        MusicCheck::Ignore => return Ok(None),
        MusicCheck::NotMusic => {}
    }
    if crate::launch::pcfx::is_huexe(path) {
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let mut game = listed(Source::file(path), size, None, None);
        game.disc = Some(ListedDisc::PcFx);
        game.details.file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return Ok(Some(Classified::Game(Box::new(game), false)));
    }
    if top_content::arcade::support_archive(path) {
        return Ok(None);
    }
    if let Some((family, info)) = top_runtime::family::scan_set(path) {
        let size = if path.is_dir() {
            set_size(path, true)?
        } else {
            fs::metadata(path)?.len()
        };
        let game = set_row(Source::file(path), size, family, &info);
        return Ok(Some(Classified::Game(Box::new(game), false)));
    }
    if let Some(info) = crate::launch::neogeo::scan_file(path) {
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let mut game = listed(Source::file(path), size, Some(Family::NeoGeo), None);
        game.details.header_name = Some(info.title);
        game.details.file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        game.details.code = Some(info.set.clone());
        game.details.parent_set.clone_from(&info.parent);
        game.details.year = info.year;
        game.details.publisher = info.publisher;
        game.details.neogeo = Some(top_ui::game_list::NeoGeoEntry {
            set: info.set,
            parent: info.parent,
            support: info.support,
            aes_only: info.aes_only,
        });
        return Ok(Some(Classified::Game(Box::new(game), false)));
    }
    classify_by_extension_or_prefix(path, open, choices, systems)
}

fn classify_by_extension_or_prefix(
    path: &Path,
    open: Open<'_>,
    choices: &Overrides,
    systems: &Overrides,
) -> io::Result<Option<Classified>> {
    if let Some(format) = ArchiveFormat::from_extension(path) {
        return Ok(Some(Classified::Archive(format)));
    }
    let (mut file, size) = open(path)?;
    let head = top_content::read_prefix(&mut file, size)?;
    if let Some(format) = ArchiveFormat::from_prefix(&head) {
        return Ok(Some(Classified::Archive(format)));
    }
    let source = Source::file(path);
    let system = systems.find(&source, &head, size);
    if system.is_none()
        && top_content::floppy::has_floppy_extension(path)
        && top_content::marty::floppy_title(path)?.is_some()
    {
        let mut game = listed(source, size, None, None);
        game.disc = Some(ListedDisc::MartyFloppy);
        return Ok(Some(Classified::Game(Box::new(game), false)));
    }
    let mut game = cartridge(source, &head, size, system);
    let mut automatic_companion = false;
    if let Some(game) = &mut game
        && game.family == Some(Family::MegaDrive)
        && !game.details.xband
    {
        let choice = choices.find(&game.source, &head, size);
        game.details.disc = companion_badge(path, choice);
        automatic_companion = choice.is_none();
    }
    Ok(game.map(|game| Classified::Game(Box::new(game), automatic_companion)))
}

fn companion_badge(path: &Path, choice: Option<&str>) -> Option<top_ui::game_list::DiscBadge> {
    Pair::resolve(path, choice, || top_runtime::mdcd::companion_cue(path)).badge()
}

const fn disc_system(family: DiscFamily) -> Option<System> {
    Some(match family {
        DiscFamily::Sega => System::MegaCd,
        DiscFamily::NeoGeoCd => System::NeoGeoCd,
        DiscFamily::Tdo => System::Tdo,
        DiscFamily::JaguarCd => System::JaguarCd,
        DiscFamily::PceCd => System::PcEngineCd,
        DiscFamily::PcFx => System::Pcfx,
        DiscFamily::PlayStation => System::Psx,
        DiscFamily::Dreamcast => System::Dc,
        DiscFamily::Marty => System::Marty,
        DiscFamily::Pippin => System::Pippin,
        DiscFamily::Saturn => System::Saturn,
        DiscFamily::Cdi => return None,
    })
}

/// A system's place in the fixed order that lists a file fitting several:
/// the sidebar's, with Master System ahead of Game Gear.
fn preference(system: System) -> (usize, bool) {
    let place = if system == System::GameGear {
        System::MasterSystem
    } else {
        system
    };
    let row = System::ROWS.iter().position(|&row| row == place);
    (row.unwrap_or(usize::MAX), place != system)
}

/// The system to list an unsettled cartridge under, if it shows positive
/// evidence of a game. See the module header.
fn candidate_system(error: FamilyError, evidence: Option<FamilyCandidates>) -> Option<System> {
    let (first, second) = match error {
        // One side at least is a header, a signature or a known hash.
        FamilyError::Ambiguous { first, second } => (first, second),
        // `TMR SEGA` with a region of neither console.
        FamilyError::Foreign(Foreign::NotCartridge)
            if evidence.is_some_and(|evidence| evidence.sega_header.is_some()) =>
        {
            (Family::MasterSystem, Family::GameGear)
        }
        // A size, a mapper suffix or pattern, or a 7800 footer (U-1835):
        // guesses.
        FamilyError::AmbiguousAtari | FamilyError::Foreign(_) => return None,
    };
    [first, second]
        .map(top_content::Family::system)
        .into_iter()
        .min_by_key(|&system| preference(system))
}

fn cartridge(source: Source, head: &[u8], size: u64, system: Option<&str>) -> Option<Listed> {
    let path = source.game_path();
    let declared = top_content::intv::declared(&source, size);
    let evidence = || top_content::identify_family(Some(path), head, size, None).ok();
    let mut candidate = None;
    let (family, pbc) = match cartridge_system(path, head, size, system, declared) {
        Ok(launch) => (Some(launch.payload.family), launch.pbc),
        Err(error @ (FamilyError::Ambiguous { .. } | FamilyError::AmbiguousAtari)) => {
            candidate = candidate_system(error, None);
            (None, false)
        }
        Err(FamilyError::Foreign(Foreign::OtherSystem(
            "Mega Drive" | "Game Gear" | "SG-1000" | "SC-3000" | "Atari 2600",
        ))) if system == Some(PBC_KEY) => {
            // Keep the row available so its rejected override can be edited.
            let family = match cartridge_system(path, head, size, None, declared) {
                Ok(launch) => Some(launch.payload.family),
                Err(error) => {
                    candidate = candidate_system(error, evidence());
                    None
                }
            };
            (family, false)
        }
        Err(error @ FamilyError::Foreign(Foreign::NotCartridge))
            if evidence().is_some_and(|evidence| evidence.sega_header.is_some()) =>
        {
            candidate = candidate_system(error, evidence());
            (None, false)
        }
        Err(_) => return None,
    };
    let raw = match family {
        Some(Family::S32x) => top_session::Image::header_from_prefix(head, size)
            .ok()
            .flatten(),
        Some(Family::MegaDrive) => identify(path, head, size).ok().flatten(),
        _ => None,
    };
    let mut game = listed(source, size, family, raw.as_ref());
    game.pbc = pbc;
    game.candidate = candidate;
    game.details.xband = top_content::is_xband(head, size);
    if family.is_some_and(Family::is_game_boy) {
        let ext = game
            .source
            .game_path()
            .extension()
            .and_then(std::ffi::OsStr::to_str);
        if let Some(info) = top_runtime::launch::gb::inspect_prefix(head, size, ext) {
            if system.is_none() {
                game.family = Some(if info.library_label_color {
                    Family::GameBoyColor
                } else {
                    Family::GameBoy
                });
            }
            game.details.sgb_enhanced = info.sgb_enhanced;
            if game.details.header_name.is_none() {
                game.details.header_name = info.header_name;
            }
        }
    }
    if family == Some(Family::GameBoyAdvance) {
        refine_gba_entry(&mut game, size);
    }
    if family == Some(Family::Jaguar) {
        game.details.no_boot_header =
            top_content::jaguar_headerless(game.source.game_path(), head, size);
    }
    if family == Some(Family::Lynx) && !refine_lynx_entry(&mut game, system) {
        return None;
    }
    if family == Some(Family::Snes) {
        refine_snes_entry(&mut game);
    }
    if family == Some(Family::Nes) && !refine_nes_entry(&mut game, system) {
        return None;
    }
    if family == Some(Family::Fds) && !refine_fds_entry(&mut game, system) {
        return None;
    }
    Some(game)
}

/// Badge a GBA multiboot image or Video pak. The hash catalog alone tells a
/// pak apart, so only a file of the pak size is read and hashed
/// (`top_cart::gba`).
fn refine_gba_entry(game: &mut Listed, size: u64) {
    let kind = top_content::gba::ImageKind::of(game.source.game_path());
    if let Some(badge) = kind.badge() {
        game.details.console_badge = Some(badge.into());
        return;
    }
    if size != top_content::gba::VIDEO_PAK_BYTES as u64 {
        return;
    }
    let Ok((bytes, _)) = game.source.read_library_payload() else {
        return;
    };
    let digest: [u8; 32] = <sha2::Sha256 as sha2::Digest>::digest(&bytes).into();
    if top_content::gba::catalog_record(&digest).is_some_and(|record| record.video_pak) {
        game.details.console_badge = Some("Video".into());
    }
}

/// Inspect a Super Nintendo library candidate (loose file or archive member)
/// to recognize stock SNES XBAND modems, compute the two-field OS header
/// fingerprint, and flag incompatible coprocessor boards (`xband.rs` notes 4, 8).
fn refine_snes_entry(game: &mut Listed) {
    let Ok((bytes, _)) = game.source.read_library_payload_bounded() else {
        return;
    };
    let file_name = game
        .source
        .game_path()
        .file_name()
        .and_then(std::ffi::OsStr::to_str);
    let ext = game
        .source
        .game_path()
        .extension()
        .and_then(std::ffi::OsStr::to_str);
    if let Some((_, spec)) = top_content::snes::identify_snes_xband(&bytes, ext) {
        game.details.xband = true;
        if game.region.is_none() {
            game.region = Some(match spec.profile {
                top_content::snes::XbandFirmwareProfile::UsaV101 => "USA".into(),
                top_content::snes::XbandFirmwareProfile::Japan => "Japan".into(),
            });
        }
        if game.details.header_name.is_none() {
            game.details.header_name = Some(match spec.profile {
                top_content::snes::XbandFirmwareProfile::UsaV101 => "XBAND (USA v1.0.1)".into(),
                top_content::snes::XbandFirmwareProfile::Japan => "XBAND (Japan)".into(),
            });
        }
        return;
    }
    if let Some(info) = top_content::snes::inspect_snes_xband_game(&bytes, file_name) {
        game.snes_xband_fingerprint = info.fingerprint;
        game.snes_xband_incompatible_board = match info.board {
            top_content::snes::SnesXbandBoardStatus::IncompatibleBoard(label) => {
                Some(label.to_owned())
            }
            top_content::snes::SnesXbandBoardStatus::Supported
            | top_content::snes::SnesXbandBoardStatus::SupportedNecDsp => None,
        };
    }
}

/// Validate a NES / Famicom library candidate through the shared staged loader
/// (`top_content::nes::resolve`) and attach console/region metadata badges
/// (ADR-0029 §§1.3, 6.2). Filters out non-cartridge audio/FDS files and
/// invalid images unless explicitly forced to `nes`.
fn refine_nes_entry(game: &mut Listed, system: Option<&str>) -> bool {
    use top_content::nes::loader::LoadError;

    let Ok((bytes, _)) = game.source.read_library_payload_bounded() else {
        return system == Some("nes");
    };
    match crate::launch::nes::inspect_library_entry(&bytes) {
        Ok((console, region, title)) => {
            if let Some(console) = console {
                game.details.console_badge = Some(console.into());
            }
            if let Some(region) = region {
                game.region = Some(region.into());
            }
            if game.details.header_name.is_none() {
                game.details.header_name = title;
            }
            true
        }
        Err(
            LoadError::UnsupportedConsole(_)
            | LoadError::UnsupportedBoard { .. }
            | LoadError::UnsupportedSubmapper { .. }
            | LoadError::UnsupportedUnifBoard(_),
        ) => true,
        Err(_) => system == Some("nes"),
    }
}

/// Validate a Famicom Disk System library candidate (`.fds` / `.qd`) through
/// the shared container resolver (`top_content::nes::resolve`) and attach
/// Famicom/NTSC metadata badges (ADR-0029 §§1.3–1.4, 6.2).
fn refine_fds_entry(game: &mut Listed, system: Option<&str>) -> bool {
    let Ok((bytes, _)) = game.source.read_library_payload_bounded() else {
        return system == Some("fds");
    };
    match crate::launch::nes::inspect_fds_library_entry(&bytes) {
        Ok((console, region)) => {
            if let Some(console) = console {
                game.details.console_badge = Some(console.into());
            }
            if let Some(region) = region {
                game.region = Some(region.into());
            }
            true
        }
        Err(_) => system == Some("fds"),
    }
}

/// Validate a Lynx library candidate (loose file or archive member) through
/// the single shared `top_content::lynx::resolve` resolver (ADR-0027 §6.2).
/// Keeps valid cartridges, ambiguous raw `.lyx` images (handled by the
/// explicit-geometry dialog on open), and unsupported-SD images; filters out
/// foreign/firmware/malformed files unless explicitly forced to `lynx`.
fn refine_lynx_entry(game: &mut Listed, system: Option<&str>) -> bool {
    use top_content::lynx::{ResolveError, ResolveOptions, resolve};

    let Ok((bytes, _)) = game.source.read_library_payload_bounded() else {
        return system == Some("lynx");
    };
    match resolve(&bytes, ResolveOptions::default()) {
        Ok(resolved) => {
            if game.details.header_name.is_none()
                && let Some(entry) = resolved.catalogue()
            {
                game.details.header_name = Some(entry.title.to_owned());
            }
            true
        }
        Err(ResolveError::AmbiguousRawGeometry(_) | ResolveError::UnsupportedHardware(_)) => true,
        Err(ResolveError::Foreign(_) | ResolveError::InvalidImage(_)) => system == Some("lynx"),
    }
}

fn scan_archive(
    path: &Path,
    format: ArchiveFormat,
    stop: &AtomicBool,
    systems: &Overrides,
) -> io::Result<Vec<Listed>> {
    let mut file = fs::File::open(path)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(6).read_to_end(&mut head)?;
    let format = ArchiveFormat::from_prefix(&head).unwrap_or(format);
    file.seek(SeekFrom::Start(0))?;
    let scan = format.scan_library(file, || stop.load(Ordering::Relaxed))?;
    let mut games = Vec::with_capacity(scan.members.len());
    for member in scan.members {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let source = Source {
            path: path.to_owned(),
            member: Some(member.id),
        };
        let prefix = format!(
            "{digest:x}",
            digest = sha2::digest::Output::<sha2::Sha256>::from(member.prefix_sha256)
        );
        let choice = systems.find_prefix(&source, &prefix, member.size <= HEAD as u64);
        let resolved = member.family.map(|evidence| {
            evidence.resolve_launch(family_choice(choice), choice == Some(PBC_KEY))
        });
        let candidate = match resolved {
            Some(Err(error)) => candidate_system(error, member.family),
            _ => None,
        };
        let launch = resolved.and_then(Result::ok);
        let mut game = listed(
            source,
            member.size,
            launch.map(|launch| launch.payload.family),
            member.header.as_ref(),
        );
        game.pbc = launch.is_some_and(|launch| launch.pbc);
        game.candidate = candidate;
        game.details.no_boot_header =
            game.family == Some(Family::Jaguar) && member.jaguar_headerless;
        game.details.xband = member
            .family
            .is_some_and(top_content::FamilyCandidates::is_xband);
        if game.family == Some(Family::Lynx) && !refine_lynx_entry(&mut game, choice) {
            continue;
        }
        if game.family == Some(Family::Snes) {
            refine_snes_entry(&mut game);
        }
        if game.family == Some(Family::Nes) && !refine_nes_entry(&mut game, choice) {
            continue;
        }
        if game.family == Some(Family::Fds) && !refine_fds_entry(&mut game, choice) {
            continue;
        }
        games.push(game);
    }
    Ok(games)
}

fn listed(source: Source, size: u64, family: Option<Family>, raw: Option<&[u8; 0x200]>) -> Listed {
    let header = raw
        .filter(|_| matches!(family, Some(Family::MegaDrive | Family::S32x)))
        .map(top_session::Header::new);
    let region = header
        .and_then(top_session::Header::territories)
        .map(|territories| territories.names().collect::<Vec<_>>().join(", "));
    let mut details = header.map(read_details).unwrap_or_default();
    if let Some(member) = &source.member {
        details.archive = Some(format!("{} / {}", source.path.display(), member.name()));
    }
    Listed {
        source,
        size,
        family,
        pbc: false,
        disc: None,
        candidate: None,
        disc_members: Vec::new(),
        xband_compatible: family == Some(Family::MegaDrive)
            && raw.is_some_and(top_content::xband_compatible),
        snes_xband_fingerprint: None,
        snes_xband_incompatible_board: None,
        details,
        region,
    }
}

/// Header fields in the normalized cartridge (crates/top-cart/src/lib.rs, ROM header, S1).
/// Accept UTF-8 homebrew and legacy Japanese titles. Padding and unreadable
/// fields supply no value, so the caller can fall back to the file name.
fn header_text(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    let text = std::str::from_utf8(bytes)
        .map(std::borrow::Cow::Borrowed)
        .ok()
        .or_else(|| {
            encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)
        })?;
    let text = text.trim();
    (!text.is_empty() && !text.chars().any(char::is_control))
        .then(|| text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn read_details(header: top_session::Header<'_>) -> CartridgeDetails {
    let bytes = header.bytes();
    let mut details = CartridgeDetails {
        header_name: header_text(&bytes[0x150..0x180])
            .or_else(|| header_text(&bytes[0x120..0x150])),
        code: header_text(header.product()),
        ..Default::default()
    };
    if let Some(copyright) = header_text(&bytes[0x110..0x120]) {
        let field = copyright
            .strip_prefix("(C)")
            .or_else(|| copyright.strip_prefix("(c)"))
            .unwrap_or(&copyright)
            .trim();
        // A date follows the maker; do not mistake the digits of T-1234 for a year.
        let date = field.char_indices().find_map(|(i, _)| {
            let digits = field.get(i..i + 4)?;
            let previous = field[..i].chars().next_back();
            let next = field[i + 4..].chars().next();
            let year = digits.parse::<u16>().ok()?;
            ((1900..=9999).contains(&year)
                && previous.is_none_or(|c| !c.is_ascii_digit() && c != '-')
                && next.is_none_or(|c| !c.is_ascii_digit()))
            .then_some((i, year))
        });
        let maker = date.map_or(field, |(i, year)| {
            details.year = Some(year);
            field[..i].trim()
        });
        if !maker.is_empty() {
            details.publisher = Some(maker.to_owned());
        }
    }
    details
}

fn folder_problem(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "Folder not found.".into(),
        io::ErrorKind::PermissionDenied => "Not allowed to read this folder.".into(),
        _ => format!("Could not be read: {error}."),
    }
}

/// The Game list page: each configured folder with what the last scan found.
pub(crate) fn folders_page(
    paths: &[PathBuf],
    last: &[FolderScan],
    scanning: bool,
    note: Option<String>,
) -> LibraryFolders {
    LibraryFolders {
        offline: false,
        own_titles: false,
        pictures: top_ui::settings::LibraryPictures::default(),
        folders: paths
            .iter()
            .map(|path| {
                let found = last.iter().find(|f| &f.path == path);
                let (status, problem) = match found {
                    None => ("Not scanned yet.".to_owned(), false),
                    Some(FolderScan {
                        error: Some(error), ..
                    }) => (folder_problem(error), true),
                    Some(folder) => (
                        match folder.games {
                            1 => "1 game".into(),
                            count => format!("{count} games"),
                        },
                        false,
                    ),
                };
                Folder {
                    path: path.display().to_string(),
                    status,
                    problem,
                }
            })
            .collect(),
        scanning,
        note,
    }
}

/// The Mega Drive pad's buttons in the order a pad is read, with the
/// `RetroPad` position each one is bound at (the session's mapping). The
/// last four are the 6-button pad's.
/// Add the second pad only for a linked desktop launch.
pub(crate) fn launch_bindings(bindings: Vec<Binding>, linked: bool) -> Vec<Binding> {
    if linked {
        top_runtime::input::linked_gg_bindings(bindings)
    } else {
        bindings
    }
}

pub(crate) const ROWS: [(Button, &str); 12] = [
    (Button::Up, "Up"),
    (Button::Down, "Down"),
    (Button::Left, "Left"),
    (Button::Right, "Right"),
    (Button::Y, "A"),
    (Button::B, "B"),
    (Button::A, "C"),
    (Button::Start, "Start"),
    (Button::L, "X"),
    (Button::X, "Y"),
    (Button::R, "Z"),
    (Button::Select, "Mode"),
];
const SIX_BUTTON_ROWS: usize = 8;

/// Each port, its title and the session option that picks its device.
pub(crate) const PORTS: [(Port, &str, &str); 2] = [
    (Port::One, "Port 1", "md_pad_1"),
    (Port::Two, "Port 2", "md_pad_2"),
];

const SMS_ROWS: [(Button, &str); 8] = [
    (Button::Up, "Up"),
    (Button::Down, "Down"),
    (Button::Left, "Left"),
    (Button::Right, "Right"),
    (Button::B, "Button 1"),
    (Button::A, "Button 2"),
    (Button::Start, "Pause"),
    (Button::Select, "Reset"),
];
const GG_ROWS: [(Button, &str); 7] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    SMS_ROWS[4],
    SMS_ROWS[5],
    (Button::Start, "Start"),
];

/// The Pocket's one pad: the stick, `B` and `A`, and Option. Power is the
/// console's own switch and has a hotkey, not a row.
const NGP_ROWS: [(Button, &str); 7] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::Start, "Option"),
];

/// Game Boy and Game Boy Color pad: D-pad, `B`, `A`, `Select`, and `Start`.
const GB_ROWS: [(Button, &str); 8] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
];

/// Game Boy Advance pad: the Game Boy rows plus `L` and `R`.
const GBA_ROWS: [(Button, &str); 10] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::L, "L"),
    (Button::R, "R"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
];

const NGCD_ROWS: [(Button, &str); 10] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::A, "A"),
    (Button::B, "B"),
    (Button::Y, "C"),
    (Button::X, "D"),
    (Button::Start, "Start"),
    (Button::Select, "Select"),
];

/// An Atari 2600 jack: the stick and its buttons. A Booster Grip, a Joystick
/// 2B+ and a Mega Drive pad use the second and third buttons.
const A26_ROWS: [(Button, &str); 7] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "Fire"),
    (Button::A, "Button 2"),
    (Button::Y, "Button 3"),
];
const A26_CONSOLE: [(Button, &str); 2] =
    [(Button::Start, "Game Reset"), (Button::Select, "Select")];

/// Every button an Atari 7800 jack can take: the stick and the `ProLine` pad's
/// two buttons, then those of a SNES pad on a SNES2Atari adapter, which the
/// page drops for every other controller.
const A78_ROWS: [(Button, &str); 12] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "Left button"),
    (Button::A, "Right button"),
    (Button::Y, "Y"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
    (Button::X, "X"),
    (Button::L, "L"),
    (Button::R, "R"),
];
const A78_CONSOLE: [(Button, &str); 3] = [
    (Button::Start, "Pause"),
    (Button::Select, "Select"),
    (Button::X, "Reset"),
];

/// A Jaguar port: the D-pad, the three fire buttons as they sit on the pad,
/// Option and Pause. The twelve keypad keys are on the keypad device rows.
const JAG_ROWS: [(Button, &str); 9] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::A, "A"),
    (Button::B, "B"),
    (Button::Y, "C"),
    (Button::Select, "Option"),
    (Button::Start, "Pause"),
];

/// An Odyssey² joystick: four directions and one button.
const ODYSSEY2_ROWS: [(Button, &str); 5] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "Fire"),
];

/// Atari Lynx controls: D-pad, B, A, Option 1, Option 2 and Pause.
const LYNX_ROWS: [(Button, &str); 9] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::L, "Option 1"),
    (Button::R, "Option 2"),
    (Button::Start, "Pause"),
];

/// The Game.com's keys: D-pad, A to D, Menu, Pause, Sound and Power.
const GAMECOM_ROWS: [(Button, &str); 12] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::A, "A"),
    (Button::B, "B"),
    (Button::X, "C"),
    (Button::Y, "D"),
    (Button::Select, "Menu"),
    (Button::Start, "Pause"),
    (Button::L, "Sound"),
    (Button::R, "Power"),
];

/// A Super Nintendo / Super Famicom standard controller (12 buttons).
const SNES_ROWS: [(Button, &str); 12] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::Y, "Y"),
    (Button::A, "A"),
    (Button::X, "X"),
    (Button::L, "L"),
    (Button::R, "R"),
    (Button::Start, "Start"),
    (Button::Select, "Select"),
];

/// Standard 12-button `RetroPad` layout for hosted libretro cores.
const LIBRETRO_ROWS: [(Button, &str); 12] = SNES_ROWS;
/// A NES / Famicom standard controller (8 buttons on Port 1; plus Famicom Mic on Port 2).
const NES_PORT1_ROWS: [(Button, &str); 8] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
];

const NES_PORT2_ROWS: [(Button, &str); 9] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "B"),
    (Button::A, "A"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
    (Button::X, "Mic (Famicom)"),
];

/// The PC Engine pad. III to VI reach only the Avenue pads.
const PCE_ROWS: [(Button, &str); 12] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::B, "II"),
    (Button::A, "I"),
    (Button::Select, "Select"),
    (Button::Start, "Run"),
    (Button::Y, "III"),
    (Button::L, "IV"),
    (Button::X, "V"),
    (Button::R, "VI"),
];

/// The PC-FX pad's rows; its MODE switches bind on the pad's device page.
const PCFX_ROWS: [(Button, &str); 12] = [
    SMS_ROWS[0],
    SMS_ROWS[1],
    SMS_ROWS[2],
    SMS_ROWS[3],
    (Button::A, "I"),
    (Button::B, "II"),
    (Button::Y, "III"),
    (Button::X, "IV"),
    (Button::L, "V"),
    (Button::R, "VI"),
    (Button::Select, "Select"),
    (Button::Start, "Run"),
];

type ButtonRows = &'static [(Button, &'static str)];

pub(crate) fn binding_section(
    layout: Layout,
    index: usize,
) -> Option<(Port, &'static str, ButtonRows)> {
    if layout == Layout::MasterSystem && index == 2 {
        return Some((Port::One, "Console", &SMS_ROWS[6..]));
    }
    if layout == Layout::Atari2600 && index == 2 {
        return Some((Port::One, "Console", &A26_CONSOLE));
    }
    if layout == Layout::Atari7800 && index == 2 {
        return Some((Port::One, "Console", &A78_CONSOLE));
    }
    let &(port, ..) = PORTS.get(index).filter(|_| index < layout.ports())?;
    let rows = match layout {
        Layout::MegaDrive => ROWS.as_slice(),
        Layout::MasterSystem => &SMS_ROWS[..6],
        Layout::GameGear => GG_ROWS.as_slice(),
        Layout::NeoGeoCd | Layout::NeoGeo => NGCD_ROWS.as_slice(),
        Layout::Atari2600 => A26_ROWS.as_slice(),
        Layout::Atari7800 => A78_ROWS.as_slice(),
        Layout::Jaguar => JAG_ROWS.as_slice(),
        Layout::NeoGeoPocket => NGP_ROWS.as_slice(),
        Layout::GameBoy => GB_ROWS.as_slice(),
        Layout::GameBoyAdvance => GBA_ROWS.as_slice(),
        Layout::Lynx => LYNX_ROWS.as_slice(),
        Layout::Gamecom => GAMECOM_ROWS.as_slice(),
        Layout::Odyssey2 => ODYSSEY2_ROWS.as_slice(),
        Layout::Snes => SNES_ROWS.as_slice(),
        Layout::PcEngine => PCE_ROWS.as_slice(),
        Layout::PcFx => PCFX_ROWS.as_slice(),
        Layout::Libretro => LIBRETRO_ROWS.as_slice(),
        Layout::Nes => {
            if port == Port::Two {
                NES_PORT2_ROWS.as_slice()
            } else {
                NES_PORT1_ROWS.as_slice()
            }
        }
        Layout::Declared => return None,
    };
    Some((port, port_title(layout, port), rows))
}

pub(crate) fn control_section(
    layout: Layout,
    index: usize,
    pbc_md_pad: Option<bool>,
) -> Option<(Port, &'static str, ButtonRows)> {
    const PBC_SMS: ButtonRows = &[
        ROWS[0],
        ROWS[1],
        ROWS[2],
        ROWS[3],
        (Button::B, "Button 1"),
        (Button::A, "Button 2"),
        (Button::Select, "Converter Pause"),
    ];
    const PBC_MD: ButtonRows = &[
        ROWS[0],
        ROWS[1],
        ROWS[2],
        ROWS[3],
        ROWS[4],
        ROWS[5],
        ROWS[6],
        ROWS[7],
        (Button::Select, "Converter Pause"),
    ];
    let (port, title, mut rows) = binding_section(layout, index)?;
    if layout == Layout::MegaDrive
        && let Some(md_pad) = pbc_md_pad
    {
        rows = if md_pad { PBC_MD } else { PBC_SMS };
        if port == Port::Two {
            rows = &rows[..rows.len() - 1];
        }
    }
    Some((port, title, rows))
}

fn port_title(layout: Layout, port: Port) -> &'static str {
    match (layout, port) {
        (
            Layout::MegaDrive
            | Layout::Snes
            | Layout::Libretro
            | Layout::Nes
            | Layout::Jaguar
            | Layout::Odyssey2
            | Layout::PcFx,
            Port::One,
        ) => "Port 1",
        (
            Layout::MegaDrive
            | Layout::Snes
            | Layout::Libretro
            | Layout::Nes
            | Layout::Jaguar
            | Layout::Odyssey2
            | Layout::PcFx,
            Port::Two,
        ) => "Port 2",
        (Layout::MasterSystem, Port::One) => "Pad 1",
        (Layout::MasterSystem, Port::Two) => "Pad 2",
        (Layout::GameGear, _) => "Game Gear pad",
        (Layout::NeoGeoPocket, _) => "Pocket pad",
        (Layout::GameBoy, _) => "Game Boy pad",
        (Layout::GameBoyAdvance, _) => "Game Boy Advance pad",
        (Layout::Lynx, _) => "Atari Lynx controls",
        (Layout::Gamecom, _) => "Game.com controls",
        (Layout::PcEngine, _) => "PC Engine pad",
        (Layout::NeoGeoCd | Layout::NeoGeo, Port::One) => "Player 1",
        (Layout::NeoGeoCd | Layout::NeoGeo, Port::Two) => "Player 2",
        (Layout::Atari2600 | Layout::Atari7800, Port::One) => "Left jack",
        (Layout::Atari2600 | Layout::Atari7800, Port::Two) => "Right jack",
        (Layout::Declared, _) => "",
    }
}

/// A pad button's name on its port, as messages use it: "A on port 1".
pub(crate) fn row_name(layout: Layout, port: Port, button: Button) -> String {
    if layout == Layout::GameGear && port == Port::Two {
        let action = GG_ROWS
            .iter()
            .find(|(candidate, _)| *candidate == button)
            .map_or("a button", |(_, label)| label);
        return format!(
            "{action} on {}",
            top_runtime::content::seat_label(top_session::GgSeat::B)
        );
    }
    if layout == Layout::MasterSystem
        && port == Port::One
        && let Some((_, label)) = SMS_ROWS[6..]
            .iter()
            .find(|(candidate, _)| *candidate == button)
    {
        return (*label).into();
    }
    let console = match layout {
        Layout::Atari2600 => Some(A26_CONSOLE.as_slice()),
        Layout::Atari7800 => Some(A78_CONSOLE.as_slice()),
        _ => None,
    };
    // The console's buttons are named on the left jack's rows; on the 7800 the
    // right jack's rows keep their own Start, Select and X names for a
    // SNES2Atari adapter.
    if let Some(rows) = console
        && (layout != Layout::Atari7800 || port == Port::One)
        && let Some((_, label)) = rows.iter().find(|(candidate, _)| *candidate == button)
    {
        return (*label).into();
    }
    let index = port as usize;
    let action = binding_section(layout, index)
        .and_then(|(_, _, rows)| rows.iter().find(|(b, _)| *b == button))
        .map_or("?", |(_, action)| action);
    format!("{action} on {}", port_title(layout, port).to_lowercase())
}

/// A controller button by its position, so it reads the same on every pad.
pub(crate) fn pad_label(slot: u8, button: Button) -> String {
    let position = match button {
        Button::B => "South",
        Button::Y => "West",
        Button::A => "East",
        Button::X => "North",
        Button::Select => "Back",
        Button::Start => "Start",
        Button::Up => "D-pad up",
        Button::Down => "D-pad down",
        Button::Left => "D-pad left",
        Button::Right => "D-pad right",
        Button::L => "Left shoulder",
        Button::R => "Right shoulder",
        Button::L2 => "Left trigger",
        Button::R2 => "Right trigger",
        Button::L3 => "Left stick",
        Button::R3 => "Right stick",
    };
    format!("Controller {} {position}", u16::from(slot) + 1)
}

/// Names a control: `key` names a keyboard usage, which the platform knows.
pub(crate) fn control_label(control: Control, key: &impl Fn(u16) -> String) -> String {
    match control {
        Control::Key(usage) => key(usage),
        Control::Gamepad(slot, button) => pad_label(slot, button),
    }
}

fn row_controls(bindings: &[Binding], port: Port, button: Button) -> Vec<Control> {
    let mut controls: Vec<_> = bindings
        .iter()
        .filter(|b| b.port == port && b.button == button)
        .map(|b| b.control)
        .collect();
    controls.sort_unstable();
    controls.dedup();
    controls
}

fn describe(controls: &[Control], key: &impl Fn(u16) -> String) -> String {
    if controls.is_empty() {
        return "none".into();
    }
    controls
        .iter()
        .map(|&control| control_label(control, key))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What one Controls page shows.
pub(crate) struct BindingsView<'a, K, H> {
    /// The bindings in effect on the page: global, or a game's.
    pub bindings: &'a [Binding],
    /// On a game's page, the global bindings it inherits from.
    pub global: Option<&'a [Binding]>,
    /// On a game's page, the rows it stores its own. A row is the game's
    /// while its override is stored, even if it matches the global row.
    pub stored: &'a [RowOverride],
    /// Whether each port's device has the 6-button pad's buttons.
    pub six_button: [bool; 2],
    pub sms_reset: bool,
    pub pbc_md_pad: Option<bool>,
    /// Names a key.
    pub key: &'a K,
    /// The hotkey action a key also triggers.
    pub hotkey: &'a H,
}

/// The Controls page's ports and rows.
#[allow(clippy::too_many_lines)] // One port layout per system.
pub(crate) fn bindings_page<K, H>(
    view: &BindingsView<'_, K, H>,
    layout: Layout,
) -> Vec<PortBindings>
where
    K: Fn(u16) -> String,
    H: Fn(u16) -> Option<&'static str>,
{
    let BindingsView {
        bindings,
        global,
        stored,
        six_button,
        sms_reset,
        pbc_md_pad,
        key,
        hotkey,
    } = *view;
    (0..3)
        .filter_map(|index| {
            let (port, title, mut rows) = control_section(layout, index, pbc_md_pad)?;
            if layout == Layout::MasterSystem && index == 2 && !sms_reset {
                rows = &rows[..1];
            }
            let device = match layout {
                Layout::MegaDrive => pbc_md_pad.is_none().then(|| PORTS[index].2.into()),
                Layout::MasterSystem => top_session::SMS_PORT_KEYS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::Atari2600 => top_session::A2600_PORT_KEYS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::Atari7800 => top_runtime::launch::a7800::A7800_PORT_KEYS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::Snes => top_session::SNES_PORT_KEYS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::Nes => top_session::NES_PORT_KEYS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::PcEngine => Some(crate::launch::pce::PCE_PORT_KEY.into()),
                Layout::PcFx => crate::launch::pcfx::PORTS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::Jaguar => crate::launch::jag::PORTS
                    .get(index)
                    .map(|key| (*key).into()),
                Layout::GameGear
                | Layout::NeoGeoCd
                | Layout::NeoGeo
                | Layout::NeoGeoPocket
                | Layout::GameBoy
                | Layout::GameBoyAdvance
                | Layout::Lynx
                | Layout::Gamecom
                | Layout::Odyssey2
                | Layout::Libretro
                | Layout::Declared => None,
            };
            let mark_six =
                layout == Layout::MegaDrive && pbc_md_pad.is_none() && !six_button[index];
            Some((port, title, rows, device, mark_six))
        })
        .map(|(port, title, rows, device, mark_six)| PortBindings {
            title: title.into(),
            device,
            rows: rows
                .iter()
                .enumerate()
                .map(|(index, &(button, action))| {
                    let mine = row_controls(bindings, port, button);
                    let join = |keys: bool| {
                        let names: Vec<_> = mine
                            .iter()
                            .filter(|c| c.is_key() == keys)
                            .map(|&c| control_label(c, key))
                            .collect();
                        (!names.is_empty()).then(|| names.join(", "))
                    };
                    let mut warnings = Vec::new();
                    for &control in &mine {
                        let name = control_label(control, key);
                        if let Control::Key(usage) = control
                            && let Some(action) = hotkey(usage)
                        {
                            warnings.push(format!("{name} is also the {action} hotkey."));
                        }
                        for other in bindings.iter().filter(|b| {
                            b.control == control && (b.port, b.button) != (port, button)
                        }) {
                            warnings.push(format!(
                                "{name} also presses {}.",
                                row_name(layout, other.port, other.button)
                            ));
                        }
                    }
                    let overrides = global
                        .filter(|_| {
                            stored
                                .iter()
                                .any(|row| (row.port, row.button) == (port, button))
                        })
                        .map(|global| describe(&row_controls(global, port, button), key));
                    BindingRow {
                        action: action.into(),
                        keyboard: join(true),
                        controller: join(false),
                        warning: (!warnings.is_empty()).then(|| warnings.join(" ")),
                        inactive: mark_six && index >= SIX_BUTTON_ROWS,
                        overrides,
                        pressed: false,
                        badge: None,
                        analog: false,
                        adjust: false,
                    }
                })
                .collect(),
        })
        .collect()
}

/// "Reset this game to global" on the Controls page: drop every binding
/// override the game stores and its choice of device on each port, so
/// nothing on the page stays the game's own. Returns whether anything
/// was stored.
pub(crate) fn reset_game_controls(config: &mut Config, game: &str) -> bool {
    let mut changed = config.game_bindings.remove(game).is_some();
    if let Some(options) = config.game_options.get_mut(game) {
        changed |= options.remove(top_session::GUN_CROSSHAIR_KEY).is_some();
        changed |= options.remove(top_session::GUN_SHOT_MARKER_KEY).is_some();
        for (_, _, device) in PORTS {
            changed |= options.remove(device).is_some();
        }
        if options.is_empty() {
            config.game_options.remove(game);
        }
    }
    changed
}

/// A shortcut as the config stores it and the Hotkeys page shows it:
/// "Space", "Ctrl+Shift+F5".
pub(crate) fn shortcut_text(shortcut: KeyboardShortcut) -> String {
    let m = shortcut.modifiers;
    let mut text = String::new();
    for (held, name) in [
        (m.ctrl, "Ctrl+"),
        (m.alt, "Alt+"),
        (m.shift, "Shift+"),
        (m.mac_cmd, "Cmd+"),
    ] {
        if held {
            text.push_str(name);
        }
    }
    text.push_str(shortcut.logical_key.name());
    text
}

/// The reverse of [`shortcut_text`]. `None` for text this build cannot read.
pub(crate) fn parse_shortcut(text: &str) -> Option<KeyboardShortcut> {
    parse_shortcut_on(text, cfg!(target_os = "macos"))
}

/// [`parse_shortcut`] with the platform's modifier convention given, so the
/// macOS round trip is tested on every host.
fn parse_shortcut_on(text: &str, mac: bool) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    let mut parts: Vec<_> = text.split('+').collect();
    // "Plus" is a key name of its own, so the key is always the last part.
    let key = Key::from_name(parts.pop()?)?;
    for part in parts {
        match part {
            "Ctrl" => modifiers.ctrl = true,
            "Alt" => modifiers.alt = true,
            "Shift" => modifiers.shift = true,
            "Cmd" => modifiers.mac_cmd = true,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(
        top_ui::host_modifiers(modifiers, mac),
        key,
    ))
}

/// The config's hotkey table applied over the defaults. A row this build
/// cannot read is left at its default and named in the returned list.
pub(crate) fn load_hotkeys(
    saved: &std::collections::BTreeMap<String, String>,
) -> (Hotkeys, Vec<String>) {
    let mut hotkeys = Hotkeys::default();
    let mut unreadable = Vec::new();
    for action in Hotkey::ALL {
        let Some(text) = saved.get(action.id()) else {
            continue;
        };
        let shortcut = if text.is_empty() {
            None
        } else if let Some(shortcut) = parse_shortcut(text) {
            Some(shortcut)
        } else {
            unreadable.push(format!(
                "Hotkey {} \u{201c}{text}\u{201d} could not be read, so its default is used.",
                action.title()
            ));
            continue;
        };
        if hotkeys.bind(action, shortcut).is_err() {
            unreadable.push(format!(
                "Hotkey {} \u{201c}{text}\u{201d} is reserved for moving between \
                 controls, so its default is used.",
                action.title()
            ));
        }
    }
    if !saved.contains_key(Hotkey::JustifierReload.id())
        && hotkeys.binding(Hotkey::JustifierReload).is_none()
    {
        for key in [
            Key::L,
            Key::G,
            Key::T,
            Key::Y,
            Key::U,
            Key::I,
            Key::O,
            Key::K,
            Key::J,
            Key::H,
            Key::N,
            Key::M,
            Key::B,
            Key::V,
            Key::C,
            Key::Z,
            Key::X,
        ] {
            let shortcut = KeyboardShortcut::new(Modifiers::NONE, key);
            if hotkeys.action(shortcut).is_none() {
                let _ = hotkeys.bind(Hotkey::JustifierReload, Some(shortcut));
                break;
            }
        }
    }
    (hotkeys, unreadable)
}

/// Write an edit of the hotkey table into the config's `saved` table, so
/// that [`load_hotkeys`] gives `live` back (reference 342 review).
///
/// Each action in `changed` is stored where it differs from its default
/// and dropped where it matches. That alone is not enough: the loader
/// starts from the defaults and lets each stored shortcut take its key
/// from the action holding it, so what one action loads as depends on the
/// others. An action whose key was taken, by a stored entry or by an
/// edit, has no entry of its own; when the entry that took it moves on,
/// the loader would give the default back. So every action that would
/// load as anything but its live shortcut is stored explicitly too, ""
/// for none. Every other entry keeps what the file has, including text
/// this build cannot read, which runs as the default.
pub(crate) fn store_hotkeys(
    live: &Hotkeys,
    saved: &mut std::collections::BTreeMap<String, String>,
    changed: &[Hotkey],
) {
    let defaults = Hotkeys::default();
    let text = |action| live.binding(action).map(shortcut_text).unwrap_or_default();
    for &action in changed {
        if live.binding(action) == defaults.binding(action) {
            saved.remove(action.id());
        } else {
            saved.insert(action.id().into(), text(action));
        }
    }
    // Each pass stores, as it is live, every action that would load as
    // something else. A stored live shortcut loads as itself unless a
    // later entry takes it, and that entry then differs from its own
    // live shortcut, so the loop ends within one pass per action.
    for _ in Hotkey::ALL {
        let (loaded, _) = load_hotkeys(saved);
        let differing: Vec<Hotkey> = Hotkey::ALL
            .into_iter()
            .filter(|&action| loaded.binding(action) != live.binding(action))
            .collect();
        if differing.is_empty() {
            return;
        }
        for action in differing {
            saved.insert(action.id().into(), text(action));
        }
    }
}

/// The Hotkeys page: each action's shortcut, and a warning where its key
/// also presses a pad button. `pad` finds the row a plain key presses.
pub(crate) fn hotkey_rows(
    hotkeys: &Hotkeys,
    pad: &impl Fn(Key) -> Option<String>,
) -> Vec<HotkeyRow> {
    Hotkey::ALL
        .iter()
        .map(|&action| {
            let shortcut = hotkeys.binding(action);
            let warning = shortcut
                .filter(|s| s.modifiers.is_none())
                .and_then(|s| pad(s.logical_key).map(|row| (s, row)))
                .map(|(s, row)| format!("{} also presses {row}.", s.logical_key.name()));
            HotkeyRow {
                action: action.title().into(),
                key: shortcut.map(shortcut_text),
                warning,
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) fn pack(path: &Path, members: &[(&str, Vec<u8>)]) {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, bytes) in members {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn the_pocket_pad_lists_every_direction_and_button_in_pad_order() {
        let (_, title, rows) = binding_section(Layout::NeoGeoPocket, 0).expect("the Pocket pad");
        assert_eq!(title, "Pocket pad");
        let names: Vec<_> = rows.iter().map(|(_, name)| *name).collect();
        assert_eq!(names, ["Up", "Down", "Left", "Right", "B", "A", "Option"]);
        // One pad: no second port and no console section.
        assert!(binding_section(Layout::NeoGeoPocket, 1).is_none());
        // Every default binding drives one of these rows.
        let defaults = Layout::NeoGeoPocket.defaults();
        for (button, name) in rows {
            assert!(
                defaults.iter().any(|binding| binding.button == *button),
                "{name} has a default binding"
            );
        }
    }

    #[test]
    fn the_game_boy_pad_lists_every_direction_and_button_in_pad_order() {
        let (_, title, rows) = binding_section(Layout::GameBoy, 0).expect("the Game Boy pad");
        assert_eq!(title, "Game Boy pad");
        let names: Vec<_> = rows.iter().map(|(_, name)| *name).collect();
        assert_eq!(
            names,
            ["Up", "Down", "Left", "Right", "B", "A", "Select", "Start"]
        );
        // One pad: no second port and no console section.
        assert!(binding_section(Layout::GameBoy, 1).is_none());
        // Every default binding drives one of these rows.
        let defaults = Layout::GameBoy.defaults();
        for (button, name) in rows {
            assert!(
                defaults.iter().any(|binding| binding.button == *button),
                "{name} has a default binding"
            );
        }
    }

    #[test]
    fn the_lynx_controls_list_every_direction_and_button_in_order() {
        let (_, title, rows) = binding_section(Layout::Lynx, 0).expect("the Atari Lynx controls");
        assert_eq!(title, "Atari Lynx controls");
        let names: Vec<_> = rows.iter().map(|(_, name)| *name).collect();
        assert_eq!(
            names,
            [
                "Up", "Down", "Left", "Right", "B", "A", "Option 1", "Option 2", "Pause"
            ]
        );
        assert!(binding_section(Layout::Lynx, 1).is_none());
        let defaults = Layout::Lynx.defaults();
        for (button, name) in rows {
            assert!(
                defaults.iter().any(|binding| binding.button == *button),
                "{name} has a default binding"
            );
        }
    }

    #[test]
    fn lynx_library_scan_and_archive_use_shared_resolver() {
        let scratch = crate::launch::tests::Scratch::new("lynx-scan");
        let mut lnx = vec![0u8; 64 + 64 * 1024];
        lnx[0..4].copy_from_slice(b"LYNX");
        lnx[4..6].copy_from_slice(&256u16.to_le_bytes());
        lnx[8..10].copy_from_slice(&1u16.to_le_bytes());
        fs::write(scratch.0.join("loose.lnx"), &lnx).unwrap();

        // Ambiguous unlisted 512 KiB raw .lyx stays visible so opening it prompts for geometry.
        fs::write(scratch.0.join("ambiguous.lyx"), vec![0xa5u8; 512 * 1024]).unwrap();

        // Corrupt .lnx header (bad version) is filtered out by the shared resolver.
        let mut corrupt = lnx.clone();
        corrupt[8..10].copy_from_slice(&99u16.to_le_bytes());
        fs::write(scratch.0.join("corrupt.lnx"), &corrupt).unwrap();

        // Valid .lnx inside a ZIP archive is resolved via the same shared resolver.
        let archive = scratch.0.join("packed.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        writer
            .start_file("archived.lnx", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, &lnx).unwrap();
        writer
            .start_file("bad.lnx", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, &corrupt).unwrap();
        writer.finish().unwrap();

        let scanned = scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
        let mut names: Vec<_> = scanned
            .games
            .iter()
            .map(|game| {
                (
                    game.source
                        .game_path()
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    game.family,
                )
            })
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            names,
            [
                ("ambiguous.lyx".into(), Some(Family::Lynx)),
                ("archived.lnx".into(), Some(Family::Lynx)),
                ("loose.lnx".into(), Some(Family::Lynx)),
            ]
        );
    }

    #[test]
    fn game_boy_cartridge_scan_sets_system_and_sgb_enhanced_flag() {
        let make_gb = |title: &str, cgb: u8, sgb: bool| {
            let mut rom = vec![0_u8; 0x8000];
            rom[0x100] = 0x18;
            rom[0x101] = 0xFE;
            rom[0x104..0x134].copy_from_slice(&[
                0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C,
                0x00, 0x0D, 0x00, 0x08, 0x11, 0x1F, 0x88, 0x89, 0x00, 0x0E, 0xDC, 0xCC, 0x6E, 0xE6,
                0xDD, 0xDD, 0xD9, 0x99, 0xBB, 0xBB, 0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC, 0xDD, 0xDC,
                0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
            ]);
            let bytes = title.as_bytes();
            let len = bytes.len().min(15);
            rom[0x134..0x134 + len].copy_from_slice(&bytes[..len]);
            rom[0x143] = cgb;
            if sgb {
                rom[0x146] = 0x03;
                rom[0x14B] = 0x33;
            }
            let mut sum = 0_u8;
            for &byte in &rom[0x134..=0x14C] {
                sum = sum.wrapping_sub(byte).wrapping_sub(1);
            }
            rom[0x14D] = sum;
            rom
        };

        let dir = tempfile::tempdir().unwrap();
        let dmg_sgb = dir.path().join("SgbTitle.gb");
        let dual_gb = dir.path().join("DualBlackCart.gb");
        let cgb_only = dir.path().join("ColorOnly.gbc");
        fs::write(&dmg_sgb, make_gb("SGB DEMO", 0x00, true)).unwrap();
        fs::write(&dual_gb, make_gb("DUAL DEMO", 0x80, true)).unwrap();
        fs::write(&cgb_only, make_gb("CGB DEMO", 0xC0, false)).unwrap();

        let stop = AtomicBool::new(false);
        let options = ScanOptions::default();
        let dmg_row = inspect(&dmg_sgb, &stop, &open, &options, None);
        assert_eq!(dmg_row.games.len(), 1);
        assert_eq!(dmg_row.games[0].family, Some(Family::GameBoy));
        assert!(dmg_row.games[0].details.sgb_enhanced);
        assert_eq!(
            dmg_row.games[0].details.header_name.as_deref(),
            Some("SGB DEMO")
        );

        // Dual-mode cartridges with a .gb extension still file under Game Boy Color.
        let dual_row = inspect(&dual_gb, &stop, &open, &options, None);
        assert_eq!(dual_row.games.len(), 1);
        assert_eq!(dual_row.games[0].family, Some(Family::GameBoyColor));
        assert!(dual_row.games[0].details.sgb_enhanced);

        let gbc_row = inspect(&cgb_only, &stop, &open, &options, None);
        assert_eq!(gbc_row.games.len(), 1);
        assert_eq!(gbc_row.games[0].family, Some(Family::GameBoyColor));
        assert!(!gbc_row.games[0].details.sgb_enhanced);
    }

    #[test]
    fn a_jaguar_image_without_its_boot_header_is_marked_beside_the_whole_one() {
        let mut code = vec![0; 0x8_0000 - 0x2000];
        code[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
        let mut whole = vec![0xff; 0x2000];
        whole[0x400..0x404].fill(4);
        whole[0x404..0x408].copy_from_slice(&0x0080_2000_u32.to_be_bytes());
        whole.extend_from_slice(&code);

        let dir = tempfile::tempdir().unwrap();
        for (name, bytes, marked) in [("Demo.j64", &whole, false), ("Demo.rom", &code, true)] {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            let stop = AtomicBool::new(false);
            let row = inspect(&path, &stop, &open, &ScanOptions::default(), None);
            assert_eq!(row.games[0].family, Some(Family::Jaguar), "{name}");
            assert_eq!(row.games[0].title(), "Demo");
            assert_eq!(row.games[0].details.no_boot_header, marked, "{name}");
        }

        // An archive holds one or both. The rows say the same there.
        let archive = dir.path().join("Demo.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        for (name, bytes) in [("Demo.j64", &whole), ("Demo.rom", &code)] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut writer, bytes).unwrap();
        }
        writer.finish().unwrap();
        let systems = Overrides::default();
        let rows = scan_archive(
            &archive,
            ArchiveFormat::Zip,
            &AtomicBool::new(false),
            &systems,
        )
        .unwrap();
        let marks: Vec<_> = rows
            .iter()
            .map(|game| (game.family, game.details.no_boot_header))
            .collect();
        assert_eq!(
            marks,
            [(Some(Family::Jaguar), false), (Some(Family::Jaguar), true)]
        );
    }

    /// ADR-0066 rule B4 and §3.2: the `.cfg` makes a plain image a row, and
    /// each change of it reads the row again.
    #[test]
    fn a_description_beside_a_plain_image_makes_it_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Program.bin");
        let bytes = [0x01, 0x23].repeat(0x2000);
        fs::write(&image, &bytes).unwrap();
        let description = dir.path().join("Program.cfg");

        let stop = AtomicBool::new(false);
        let options = ScanOptions::default();
        let scan = |cached| inspect(&image, &stop, &open, &options, cached);
        let family = |row: &FileEntry| row.games.first().and_then(|game| game.family);
        let alone = scan(None);
        assert_ne!(family(&alone), Some(Family::Intellivision));
        assert_eq!(scan(Some(&alone)), alone, "still absent");

        fs::write(&description, "[mapping]\n$0000 - $1FFF = $5000\n").unwrap();
        let described = scan(Some(&alone));
        assert_eq!(family(&described), Some(Family::Intellivision));
        assert_eq!(scan(Some(&described)), described);
        let source = Source::file(&image);
        let key = crate::game_key(&bytes);
        let started = crate::launch::resolve(&source, &bytes, &Config::default(), &key).unwrap();
        assert_eq!(started.payload.family, Family::Intellivision);

        // A map past the end of the image is not one of this image.
        fs::write(&description, "[mapping]\n$0000 - $2FFF = $5000\n").unwrap();
        assert_ne!(family(&scan(Some(&described))), Some(Family::Intellivision));
        fs::remove_file(&description).unwrap();
        assert_eq!(scan(Some(&described)), alone);
    }

    #[test]
    fn marty_scan_lists_boot_media_and_rejects_a_mixed_playlist() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let inspect_file = |name: &str| {
            let row = inspect(
                &dir.join(name),
                &AtomicBool::new(false),
                &open,
                &ScanOptions::default(),
                None,
            );
            row.games.first().and_then(|game| game.disc)
        };
        let mut bytes = vec![0; 32 * 2048];
        fs::write(dir.join("data.iso"), &bytes).unwrap();
        bytes[..4].copy_from_slice(b"IPL4");
        fs::write(dir.join("boot.iso"), &bytes).unwrap();
        fs::write(dir.join("title.m3u"), "boot.iso\ndata.iso\n").unwrap();
        assert_eq!(inspect_file("boot.iso"), Some(ListedDisc::Marty));
        assert_eq!(inspect_file("title.m3u"), Some(ListedDisc::Marty));
        bytes[..14].copy_from_slice(b"SEGADISCSYSTEM");
        fs::write(dir.join("data.iso"), &bytes).unwrap();
        assert_eq!(inspect_file("title.m3u"), None);
        bytes.resize(1_261_568, 0);
        fs::write(dir.join("other.img"), &bytes).unwrap();
        assert_ne!(inspect_file("other.img"), Some(ListedDisc::MartyFloppy));
        bytes[..4].copy_from_slice(b"IPL4");
        fs::write(dir.join("boot.xdf"), &bytes).unwrap();
        assert_eq!(inspect_file("boot.xdf"), Some(ListedDisc::MartyFloppy));
    }

    #[test]
    fn a_saturn_disc_uses_the_same_settings_for_the_library_and_boot() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("disc.iso");
        let mut bytes = vec![0; 32 * 2048];
        bytes[..16].copy_from_slice(b"SEGA SEGASATURN ");
        fs::write(&image, bytes).unwrap();
        let row = inspect(
            &image,
            &AtomicBool::new(false),
            &open,
            &ScanOptions::default(),
            None,
        );
        let game = &row.games[0];
        assert_eq!(game.disc, Some(ListedDisc::Saturn));
        assert_eq!(disc_system(DiscFamily::Saturn), Some(System::Saturn));
        let folders = crate::folders::Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        let key = crate::launch::settings_key(&config, &folders, game.source.clone(), game.disc)
            .unwrap()
            .0
            .key;
        assert!(key.starts_with("saturn-disc-"));
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert("saturn.region".into(), "japan".into());
        let refusal = crate::launch::stage_disc(
            &config,
            &folders,
            &game.source,
            &crate::load_trace::Trace::for_test(),
            false,
        )
        .err()
        .expect("no firmware");
        assert_eq!(refusal.key, Some(key));
        assert_eq!(refusal.problem.firmware_system, Some(System::Saturn));
        assert!(
            refusal
                .problem
                .summary
                .contains("df94c5b4d47eb3cc404d88b33a8fda237eaf4720")
        );
    }

    #[test]
    fn pippin_library_uses_the_volume_title_and_first_disc_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("one.iso");
        let playlist = dir.path().join("set.m3u");
        let mut bytes = vec![0; 32 * 2048];
        bytes[..8].copy_from_slice(b"ER\x02\0\0\0\0\x80");
        bytes[512..514].copy_from_slice(b"PM");
        for (at, value) in [(516, 1_u32), (520, 3), (524, 125), (3064, 4), (3068, 512)] {
            bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        bytes[560..569].copy_from_slice(b"Apple_HFS");
        bytes[1536..1538].copy_from_slice(b"LK");
        bytes[2560..2562].copy_from_slice(b"BD");
        bytes[2596..2602].copy_from_slice(b"\x05Orbit");
        fs::write(&image, &bytes).unwrap();
        fs::write(&playlist, "one.iso\n").unwrap();
        let stop = AtomicBool::new(false);
        let options = ScanOptions::default();
        let folders =
            crate::folders::Folders::load(dir.path().join("data"), dir.path().join("old")).unwrap();
        let config = Config::default();
        let key = |path: &Path| {
            let row = inspect(path, &stop, &open, &options, None);
            let game = &row.games[0];
            assert_eq!(game.disc, Some(ListedDisc::Pippin));
            assert_eq!(game.title(), "Orbit");
            assert!(game.is_listed());
            crate::launch::settings_key(&config, &folders, game.source.clone(), game.disc)
                .unwrap()
                .0
                .key
        };
        let first = key(&image);
        assert!(first.starts_with("pippin-disc-"));
        assert_eq!(key(&playlist), first);
        for path in [&image, &playlist] {
            let source = Source::file(path);
            let trace = crate::load_trace::Trace::for_test();
            let refusal = crate::launch::stage_disc(&config, &folders, &source, &trace, false)
                .err()
                .unwrap();
            assert_eq!(
                refusal.problem.message(),
                "Apple Pippin disc launch is not available."
            );
        }
        bytes[4096] = 1;
        fs::write(&image, &bytes).unwrap();
        assert_ne!(key(&image), first);
        bytes[2597] = 0xff;
        fs::write(&image, &bytes).unwrap();
        let row = inspect(&image, &stop, &open, &options, None);
        assert_eq!(row.games[0].title(), row.games[0].source.title());
        assert_eq!(row.games[0].disc, Some(ListedDisc::Pippin));
        assert_eq!(disc_system(DiscFamily::Pippin), Some(System::Pippin));
        assert_eq!(
            top_content::Profile::from_key("apple.pippin")
                .unwrap()
                .key(),
            "apple.pippin"
        );
    }

    #[test]
    fn numbered_disc_row_survives_a_broken_sibling_and_tracks_its_repair() {
        use crate::disc_target::tests::cue;

        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        fs::create_dir(&media).unwrap();
        let (first, _) = cue(&media, "Set (Disc 1)", false);
        let (second, second_bin) = cue(&media, "Set (Disc 2)", true);
        let nested = media.join("Tracks");
        fs::create_dir(&nested).unwrap();
        let repaired = nested.join("Enhanced.bin");
        let bytes = fs::read(&second_bin).unwrap();
        fs::remove_file(second_bin).unwrap();
        fs::write(
            &second,
            "FILE \"tracks/ENHANCED.BIN\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n",
        )
        .unwrap();

        let stop = AtomicBool::new(false);
        let options = ScanOptions::default();
        let config = Config::default();
        let row = inspect(&first, &stop, &open, &options, None);
        assert!(row.stamp.is_some());
        assert!(row.dependencies.iter().all(cache::Dependency::unchanged));
        assert_eq!(
            row.games[0].resolved_disc(&config),
            Some(ListedDisc::MegaCd)
        );
        assert_eq!(inspect(&first, &stop, &open, &options, Some(&row)), row);
        assert!(
            inspect(&second, &stop, &open, &options, None)
                .games
                .is_empty()
        );

        let refusal = crate::launch::stage(&config, dir.path(), &first)
            .err()
            .unwrap();
        assert!(refusal.problem.summary.contains("MissingMember"));
        assert!(refusal.problem.summary.contains("ENHANCED.BIN"));

        assert!(row.dependencies.iter().all(cache::Dependency::unchanged));
        fs::write(repaired, bytes).unwrap();
        assert!(
            row.dependencies
                .iter()
                .any(|dependency| !dependency.unchanged())
        );
        let refreshed = inspect(&first, &stop, &open, &options, Some(&row));
        assert_eq!(
            refreshed.games[0].resolved_disc(&config),
            Some(ListedDisc::X32Cd)
        );
    }

    #[test]
    fn sega_32x_cd_library_cache_preserves_hint_and_applies_persisted_choice() {
        use crate::disc_target::tests::cue;
        use std::{collections::BTreeMap, sync::Arc};
        use top_runtime::config::ConfigFile;
        use top_ui::game_list::DiscTargetChoice;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Sega - Mega CD & Sega CD (Mega-CD 32X)");
        fs::create_dir(&root).unwrap();
        let (ordinary, _) = cue(&root, "Ordinary", false);
        let (first, _) = cue(&root, "Combined (Disc 1)", false);
        let (second, _) = cue(&root, "Combined (Disc 2)", true);
        let playlist = root.join("Combined.m3u");
        fs::write(&playlist, "Combined (Disc 1).cue\nCombined (Disc 2).bin\n").unwrap();
        let stop = AtomicBool::new(false);
        let options = ScanOptions::default();
        let rows = [&ordinary, &first, &second, &playlist].map(|path| {
            let scanned = inspect(path, &stop, &open, &options, None);
            assert_eq!(scanned.games.len(), 1);
            (path.clone(), Arc::new(scanned))
        });
        let config_path = dir.path().join("settings.toml");
        let mut config = ConfigFile::open_desktop(config_path.clone()).unwrap();
        let files = BTreeMap::from(rows);
        let cache_path = dir.path().join("library.json");
        cache::write(&cache_path, &files, std::slice::from_ref(&root)).unwrap();
        let (cached, _) = cache::read(&cache_path, &[root]).unwrap();
        let row = |path| &cached[path].games[0];
        let folders = crate::folders::Folders::legacy(dir.path().into());
        crate::launch::no_disc_tests::x32cd_bios(&mut config.settings, dir.path());
        assert_eq!(
            row(&ordinary).resolved_disc(&config.settings),
            Some(ListedDisc::MegaCd)
        );
        for path in [&first, &second, &playlist] {
            assert_eq!(
                row(path).resolved_disc(&config.settings),
                Some(ListedDisc::X32Cd)
            );
            let staged =
                crate::launch::stage_game(&config.settings, &folders, &row(path).source, None)
                    .unwrap();
            assert!(staged.is_x32cd());
        }

        for member in &row(&playlist).disc_members {
            member.set_choice(&mut config.settings, DiscTargetChoice::MegaCd);
        }
        config.save().unwrap();
        drop(config);
        let mut config = ConfigFile::open_desktop(config_path).unwrap();
        for path in [&first, &second, &playlist] {
            assert_eq!(
                row(path).resolved_disc(&config.settings),
                Some(ListedDisc::MegaCd)
            );
            let staged =
                crate::launch::stage_game(&config.settings, &folders, &row(path).source, None)
                    .unwrap();
            assert!(!staged.is_x32cd());
        }
        row(&ordinary).disc_members[0].set_choice(&mut config.settings, DiscTargetChoice::X32Cd);
        assert_eq!(
            row(&ordinary).resolved_disc(&config.settings),
            Some(ListedDisc::X32Cd)
        );
        row(&ordinary).disc_members[0].set_choice(&mut config.settings, DiscTargetChoice::Auto);
        assert_eq!(
            row(&ordinary).resolved_disc(&config.settings),
            Some(ListedDisc::MegaCd)
        );
    }

    use super::*;

    use top_runtime::input::{RowOverride, assign, default_bindings, effective};

    #[test]
    #[ignore = "requires the private image in TOP_XBAND_ROM"]
    fn xband_library_requires_the_complete_board_hash() {
        let path = PathBuf::from(std::env::var_os("TOP_XBAND_ROM").unwrap());
        let Ok(Some(Classified::Game(game, _))) =
            classify(&path, &open, &Overrides::default(), &Overrides::default())
        else {
            panic!("XBAND missing from library")
        };
        assert_eq!(game.family, Some(Family::MegaDrive));
        assert!(game.details.xband);
        let mut bytes = fs::read(&path).unwrap();
        let size = bytes.len() as u64;
        let scratch = crate::launch::tests::Scratch::new("private-xband");
        let archive = scratch.0.join("renamed.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        writer
            .start_file("unrelated.bin", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, &bytes).unwrap();
        writer.finish().unwrap();
        let scanned = scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
        assert_eq!(scanned.games.len(), 1);
        assert_eq!(scanned.games[0].family, Some(Family::MegaDrive));
        assert!(scanned.games[0].details.xband);
        for source in [&path, &archive] {
            let staged = crate::launch::stage(&Config::default(), &scratch.0, source).unwrap();
            assert_eq!(staged.board.short, "XBAND + SRAM");
        }
        let misleading = Path::new("unrelated.32x");
        let resolved = cartridge_system(misleading, &bytes, size, None, None).unwrap();
        assert_eq!(resolved.payload.family, Family::MegaDrive);
        assert!(cartridge_system(misleading, &bytes, size, Some(PBC_KEY), None).is_err());
        assert!(
            identify(Path::new("renamed.bin"), &bytes, size)
                .unwrap()
                .is_none()
        );
        *bytes.last_mut().unwrap() ^= 1;
        assert!(identify(Path::new("renamed.bin"), &bytes, size).is_err());
    }

    fn key(usage: u16) -> String {
        match usage {
            0x04 => "A".into(),
            0x16 => "S".into(),
            0x2c => "Space".into(),
            0x28 => "Return".into(),
            other => format!("K{other:x}"),
        }
    }

    fn hotkey(usage: u16) -> Option<&'static str> {
        (usage == 0x2c).then_some("Pause / Resume")
    }

    fn page(bindings: &[Binding], global: Option<&[Binding]>, six: [bool; 2]) -> Vec<PortBindings> {
        game_page(bindings, global, &[], six)
    }

    fn game_page(
        bindings: &[Binding],
        global: Option<&[Binding]>,
        stored: &[RowOverride],
        six: [bool; 2],
    ) -> Vec<PortBindings> {
        bindings_page(
            &BindingsView {
                bindings,
                global,
                stored,
                six_button: six,
                sms_reset: false,
                pbc_md_pad: None,
                key: &key,
                hotkey: &hotkey,
            },
            Layout::MegaDrive,
        )
    }

    #[test]
    fn reload_binding_defaults_and_saved_rewind_conflicts_round_trip() {
        let plain = |key| Some(KeyboardShortcut::new(Modifiers::NONE, key));
        let (defaults, _) = load_hotkeys(&std::collections::BTreeMap::default());
        assert_eq!(defaults.binding(Hotkey::JustifierReload), plain(Key::R));
        let mut saved = [("rewind_hold".into(), "R".into())].into();
        let (mut live, _) = load_hotkeys(&saved);
        assert_eq!(live.binding(Hotkey::RewindHold), plain(Key::R));
        assert_eq!(live.binding(Hotkey::JustifierReload), plain(Key::L));
        assert_eq!(
            live.bind(Hotkey::JustifierReload, plain(Key::R)).unwrap(),
            Some(Hotkey::RewindHold)
        );
        store_hotkeys(
            &live,
            &mut saved,
            &[Hotkey::JustifierReload, Hotkey::RewindHold],
        );
        let (loaded, _) = load_hotkeys(&saved);
        assert_eq!(loaded.binding(Hotkey::JustifierReload), plain(Key::R));
        assert_eq!(loaded.binding(Hotkey::RewindHold), None);
    }

    #[test]
    fn rows_show_keys_and_buttons_by_name_in_pad_order() {
        let ports = page(&default_bindings(), None, [true, false]);
        let one = &ports[0];
        let names: Vec<_> = one.rows.iter().map(|row| row.action.as_str()).collect();
        assert_eq!(
            names,
            [
                "Up", "Down", "Left", "Right", "A", "B", "C", "Start", "X", "Y", "Z", "Mode"
            ]
        );
        assert_eq!(one.device.as_deref(), Some("md_pad_1"));
        let a = &one.rows[4];
        assert_eq!(a.keyboard.as_deref(), Some("A"));
        assert_eq!(a.controller.as_deref(), Some("Controller 1 West"));
        assert_eq!((a.warning.as_ref(), a.overrides.as_ref()), (None, None));
        // A 3-button pad has no X, Y, Z or Mode: those rows are quieter.
        assert!(!one.rows[8].inactive);
        assert!(ports[1].rows[8].inactive && ports[1].rows[11].inactive);
        assert!(!ports[1].rows[7].inactive);
    }

    #[test]
    fn rows_warn_about_hotkeys_and_shared_controls() {
        let mut bindings = default_bindings();
        assign(&mut bindings, Control::Key(0x2c), Port::One, Button::Start);
        bindings.push(Binding::new(Control::Key(0x04), Port::Two, Button::A));
        let ports = page(&bindings, None, [true; 2]);
        assert_eq!(
            ports[0].rows[7].warning.as_deref(),
            Some("Space is also the Pause / Resume hotkey.")
        );
        assert_eq!(
            ports[0].rows[4].warning.as_deref(),
            Some("A also presses C on port 2.")
        );
    }

    #[test]
    fn a_games_rows_say_which_ones_override_the_global_layer() {
        let global = default_bindings();
        let overrides = [RowOverride::new(
            Port::One,
            Button::Start,
            vec![Control::Key(0x2c)],
        )];
        let game = effective(&global, &overrides);
        let ports = game_page(&game, Some(&global), &overrides, [true; 2]);
        assert_eq!(
            ports[0].rows[7].overrides.as_deref(),
            Some("Return, Controller 1 Start")
        );
        assert_eq!(ports[0].rows[7].keyboard.as_deref(), Some("Space"));
        assert!(
            ports[0]
                .rows
                .iter()
                .enumerate()
                .all(|(i, row)| i == 7 || row.overrides.is_none())
        );
    }

    /// The reference 342 review's case: the game's Start row has its own key, then
    /// the global Start row is made to match. The override is still
    /// stored, so the row stays the game's and offers Use global.
    #[test]
    fn a_stored_override_matching_the_global_row_is_still_the_games() {
        let mut global = default_bindings();
        let overrides = [RowOverride::new(
            Port::One,
            Button::Start,
            vec![Control::Key(0x2c)],
        )];
        top_runtime::input::clear_row(&mut global, Port::One, Button::Start);
        assign(&mut global, Control::Key(0x2c), Port::One, Button::Start);
        let game = effective(&global, &overrides);
        let ports = game_page(&game, Some(&global), &overrides, [true; 2]);
        assert_eq!(ports[0].rows[7].overrides.as_deref(), Some("Space"));
        // Rows the game does not store are inherited.
        assert!(ports[1].rows.iter().all(|row| row.overrides.is_none()));
    }

    /// The reference 342 review's case: the whole-game reset also drops the game's
    /// device on each port, and works when that is the only override.
    #[test]
    fn resetting_a_games_controls_drops_its_port_devices() {
        let mut config = Config::default();
        let game = "synthetic-content-key";
        config.game_options.insert(
            game.into(),
            [("md_pad_2", "6"), ("md_region", "us")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .into(),
        );
        assert!(reset_game_controls(&mut config, game));
        assert_eq!(
            config.game_options[game].keys().collect::<Vec<_>>(),
            ["md_region"]
        );
        assert!(!reset_game_controls(&mut config, game));
        config.game_bindings.insert(
            game.into(),
            vec![RowOverride::new(Port::One, Button::Start, Vec::new())],
        );
        config.game_options.insert(
            game.into(),
            [("md_pad_1".to_owned(), "6".to_owned())].into(),
        );
        assert!(reset_game_controls(&mut config, game));
        assert!(config.game_bindings.is_empty());
        assert!(config.game_options.is_empty());
    }

    /// The review's case (reference 342): on macOS, SDL reports physical Control as
    /// `ctrl` without `command`. A saved Ctrl+F5 must still match it after a
    /// reload, on every platform's convention.
    #[test]
    fn modifiers_round_trip_on_every_platform() {
        let held = |ctrl, alt, shift, mac_cmd| Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd,
            command: false,
        };
        for mac in [false, true] {
            let mut cases = vec![
                held(true, false, false, false),
                held(true, false, true, false),
                held(false, true, false, false),
                held(false, false, false, false),
            ];
            if mac {
                cases.push(held(false, false, false, true));
                cases.push(held(true, false, false, true));
            }
            for case in cases {
                // As the platform layer reports the event.
                let event = top_ui::host_modifiers(case, mac);
                let shortcut = KeyboardShortcut::new(event, Key::F5);
                let text = shortcut_text(shortcut);
                let reloaded = parse_shortcut_on(&text, mac).unwrap();
                assert_eq!(reloaded, shortcut, "{text} on mac={mac}");
                assert!(
                    event.matches_exact(reloaded.modifiers),
                    "{text} on mac={mac}"
                );
            }
        }
        // A saved shortcut the table cannot take is named, not dropped.
        let saved = [("toggle_pause".to_owned(), "Tab".to_owned())].into();
        let (hotkeys, unreadable) = load_hotkeys(&saved);
        assert_eq!(
            hotkeys.binding(Hotkey::TogglePause),
            Hotkeys::default().binding(Hotkey::TogglePause)
        );
        assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    }

    #[test]
    fn saved_playback_hotkeys_keep_their_keys_when_defaults_change() {
        let saved = [
            ("toggle_pause".to_owned(), "Space".to_owned()),
            ("fast_forward_hold".to_owned(), "Tab".to_owned()),
            ("rewind_hold".to_owned(), "R".to_owned()),
        ]
        .into();
        let (hotkeys, unreadable) = load_hotkeys(&saved);
        assert!(unreadable.is_empty());
        for (action, key) in [
            (Hotkey::TogglePause, Key::Space),
            (Hotkey::FastForwardHold, Key::Tab),
            (Hotkey::RewindHold, Key::R),
        ] {
            assert_eq!(
                hotkeys.binding(action),
                Some(KeyboardShortcut::new(Modifiers::NONE, key))
            );
        }
        assert_eq!(hotkeys.binding(Hotkey::Reset), None);
    }

    #[test]
    fn playback_defaults_do_not_conflict_with_default_pad_keys() {
        for (usage, _) in top_runtime::input::DEFAULT_KEYS {
            assert!(![0x2b, 0x2c, 0x2a, 0x13].contains(&usage));
        }
    }

    #[test]
    fn shortcuts_round_trip_through_the_config_and_name_pad_conflicts() {
        for text in ["Space", "F5", "Ctrl+Shift+F5", "Alt+Period", "Cmd+P"] {
            let shortcut = parse_shortcut(text).unwrap();
            assert_eq!(shortcut_text(shortcut), text);
        }
        assert_eq!(parse_shortcut("Hyper+Q"), None);
        assert_eq!(parse_shortcut("NoSuchKey"), None);
        let saved = [
            ("toggle_pause".to_owned(), "P".to_owned()),
            ("screenshot".to_owned(), String::new()),
            ("advance_frame".to_owned(), "Bogus".to_owned()),
        ]
        .into();
        let (hotkeys, unreadable) = load_hotkeys(&saved);
        assert_eq!(
            hotkeys.binding(Hotkey::TogglePause),
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::P))
        );
        assert_eq!(hotkeys.binding(Hotkey::Screenshot), None);
        assert_eq!(
            hotkeys.binding(Hotkey::AdvanceFrame),
            Hotkeys::default().binding(Hotkey::AdvanceFrame)
        );
        assert_eq!(unreadable.len(), 1);
        let rows = hotkey_rows(&hotkeys, &|key| {
            (key == Key::P).then(|| "Start on port 1".into())
        });
        assert_eq!(rows[Hotkey::TogglePause as usize].key.as_deref(), Some("P"));
        assert_eq!(
            rows[Hotkey::TogglePause as usize].warning.as_deref(),
            Some("P also presses Start on port 1.")
        );
        assert_eq!(rows[Hotkey::Screenshot as usize].key, None);
    }

    #[cfg(unix)]
    #[test]
    fn a_scan_follows_links_to_files_and_never_to_folders() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut cart = vec![0; 0x200];
        cart[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        fs::write(outside.path().join("far.md"), &cart).unwrap();
        fs::write(root.join("near.md"), &cart).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        // The first of two links to one file is listed.
        symlink(outside.path().join("far.md"), root.join("a.md")).unwrap();
        symlink(outside.path().join("far.md"), root.join("sub/b.md")).unwrap();
        // Already listed, broken, looping, and folders.
        symlink(root.join("near.md"), root.join("again.md")).unwrap();
        symlink(root.join("missing.md"), root.join("broken.md")).unwrap();
        symlink(root.join("self.md"), root.join("self.md")).unwrap();
        symlink(root, root.join("sub/loop")).unwrap();
        symlink(outside.path(), root.join("folder")).unwrap();

        let found = scan(&[root.to_owned()], &AtomicBool::new(false)).unwrap();
        assert!(found.folders[0].error.is_none());
        let sources: Vec<_> = found.games.iter().map(|game| game.source.clone()).collect();
        assert_eq!(
            sources,
            [
                Source::file(root.join("a.md")),
                Source::file(root.join("near.md"))
            ]
        );
    }

    #[test]
    fn cps1_cabinet_and_changer_sets_have_separate_library_rows() {
        let root = tempfile::tempdir().unwrap();
        for name in ["ffight", "sfzch"] {
            let folder = root.path().join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("part.bin"), [0; 32]).unwrap();
        }
        let found = scan(&[root.path().to_owned()], &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 2);
        for (name, family) in [("ffight", Family::Arcade), ("sfzch", Family::CpsChanger)] {
            let path = root.path().join(name);
            let row = found
                .games
                .iter()
                .find(|row| row.family == Some(family))
                .unwrap();
            assert_eq!(row.source, Source::file(&path));
            let config = top_runtime::config::Config::default();
            // The folder is recognized, but neither path accepts a partial set.
            assert!(crate::launch::stage(&config, root.path(), &path).is_err());
            assert!(
                crate::launch::family::headless_set(&config, &path)
                    .unwrap()
                    .is_err()
            );
        }
    }

    #[test]
    fn cps3_diagnostic_launches_as_one_arcade_cabinet() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cps3_test");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("cabinet.arc"), top_content::arcade::CPS3_MARKER).unwrap();
        let roots = [directory.path().to_owned()];
        let found = scan(&roots, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 1);
        let row = &found.games[0];
        assert_eq!(row.family, Some(Family::Arcade));
        assert_eq!(row.source, Source::file(&folder));
        let config = top_runtime::config::Config::default();
        let staged = crate::launch::stage(&config, directory.path(), &folder).unwrap();
        assert_eq!(staged.system_label(), "Arcade");
        assert_eq!(
            staged.key,
            crate::launch::cartridge_key(&row.source).unwrap().unwrap()
        );
        assert!(
            crate::launch::family::headless_set(&config, &folder)
                .unwrap()
                .is_ok()
        );
        let protected = directory.path().join("sfiii3n");
        fs::create_dir(&protected).unwrap();
        fs::write(
            protected.join("diagnostic.arc"),
            top_content::arcade::CPS3_MARKER,
        )
        .unwrap();
        assert!(crate::launch::stage(&config, directory.path(), &protected).is_err());
    }

    #[test]
    fn arcade_set_directory_is_one_playable_library_row() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("test_board");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("board.arc"), top_content::arcade::MARKER).unwrap();
        let roots = [directory.path().to_owned()];
        let found = scan(&roots, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 1);
        let row = &found.games[0];
        assert_eq!(row.family, Some(Family::Arcade));
        assert_eq!(row.source, Source::file(&folder));
        let key = crate::launch::cartridge_key(&row.source).unwrap().unwrap();
        let staged = crate::launch::stage(
            &top_runtime::config::Config::default(),
            directory.path(),
            &folder,
        )
        .unwrap();
        assert_eq!(staged.system_label(), "Arcade");
        assert_eq!(staged.key, key);
        let id = staged.content_id(None).unwrap();
        assert_eq!(id.profile.key(), "arcade");
        assert_eq!(
            id.media,
            [top_runtime::attachment::image_medium(
                "cartridge",
                top_content::arcade::MARKER,
            )]
        );
    }

    #[test]
    fn atomiswave_set_and_its_firmware_are_one_playable_library_row() {
        use top_core::arcade::romset::atomiswave::{DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES};

        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("aw_diag");
        let firmware = directory.path().join("awbios_diag");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&firmware).unwrap();
        fs::write(folder.join("aw_diag.prog"), DIAGNOSTIC_CART_BYTES).unwrap();
        fs::write(firmware.join("awbios_diag.ic23"), DIAGNOSTIC_BIOS_BYTES).unwrap();
        let roots = [directory.path().to_owned()];
        let found = scan(&roots, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 1);
        let row = &found.games[0];
        assert_eq!(row.family, Some(Family::Arcade));
        assert_eq!(row.source, Source::file(&folder));
        assert_eq!(row.details.arcade_board.as_deref(), Some("atomiswave"));
        let key = crate::launch::cartridge_key(&row.source).unwrap().unwrap();
        let config = top_runtime::config::Config::default();
        let staged = crate::launch::stage(&config, directory.path(), &folder).unwrap();
        assert_eq!(staged.system_label(), "Arcade");
        assert_eq!(staged.key, key);
    }

    #[test]
    fn a_scan_lists_cartridges_and_reports_a_missing_folder() {
        let dir = std::env::temp_dir().join(format!("top-app-library-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let mut cart = vec![0; 0x200];
        cart[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        fs::write(dir.join("sub/game.md"), &cart).unwrap();
        let mut x32 = cart.clone();
        x32[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        fs::write(dir.join("other.32x"), &x32).unwrap();
        fs::write(dir.join("pack.zip"), b"PK\x03\x04").unwrap();
        fs::write(dir.join("track02.wav"), b"RIFF").unwrap();
        let missing = dir.join("gone");
        let found = scan(&[dir.clone(), missing.clone()], &AtomicBool::new(false)).unwrap();
        assert_eq!(
            found.games,
            [
                Listed {
                    family: Some(Family::S32x),
                    pbc: false,
                    disc: None,
                    candidate: None,
                    disc_members: Vec::new(),
                    xband_compatible: false,
                    snes_xband_fingerprint: None,
                    snes_xband_incompatible_board: None,
                    source: Source::file(dir.join("other.32x")),
                    size: 0x200,
                    details: CartridgeDetails::default(),
                    region: None,
                },
                Listed {
                    family: Some(Family::MegaDrive),
                    pbc: false,
                    disc: None,
                    candidate: None,
                    disc_members: Vec::new(),
                    xband_compatible: false,
                    snes_xband_fingerprint: None,
                    snes_xband_incompatible_board: None,
                    source: Source::file(dir.join("sub/game.md")),
                    size: 0x200,
                    details: CartridgeDetails::default(),
                    region: None,
                }
            ]
        );
        let page = folders_page(
            &[dir.clone(), missing, "new".into()],
            &found.folders,
            true,
            None,
        );
        assert_eq!(page.folders[0].status, "2 games");
        assert!(!page.folders[0].problem);
        assert_eq!(page.folders[1].status, "Folder not found.");
        assert!(page.folders[1].problem);
        assert_eq!(page.folders[2].status, "Not scanned yet.");
        assert!(page.scanning);
        fs::remove_dir_all(&dir).unwrap();
    }

    pub(crate) const UNRELATED_BINARY: &str = "download.bin";

    pub(crate) fn mixed_library(directory: &Path) -> [PathBuf; 2] {
        fs::create_dir_all(directory).unwrap();
        let cart = crate::load_error::tests::synthetic_cartridge();
        let homebrew = crate::load_error::tests::synthetic_headerless();
        let mut unrelated = vec![0; 128 * 1024];
        let mut state = 0x1234_5678_u32;
        for byte in &mut unrelated {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = state.to_be_bytes()[0];
        }
        // A 64-bit ELF prefix looks like a reset PC of $010100 if only
        // bytes 4–7 are checked against the length of this file.
        unrelated[..8].copy_from_slice(b"\x7fELF\x02\x01\x01\0");
        let mut firmware = cart.clone();
        firmware.resize(128 * 1024, 0);
        firmware[0x150..0x160].copy_from_slice(b"MEGA-CD BOOT ROM");
        let mut picture = cart.clone();
        picture[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut audio = cart.clone();
        audio[..8].copy_from_slice(b"fLaC\0\0\0\x22");
        audio[0x100..0x200].fill(0);
        for (name, bytes) in [
            ("game.md", cart.as_slice()),
            ("homebrew", &homebrew),
            ("x.md", b"# Not a game\n"),
            ("notes.bin", "Hello, wörld — ✓\n".as_bytes()),
            ("document.pdf", b"%PDF-1.7\n"),
            ("archive.zip", b"PK\x03\x04"),
            (UNRELATED_BINARY, &unrelated),
            ("cd.bin", &firmware),
            ("picture.bin", &picture),
            ("track.flac", &audio),
            ("svp.bin", &cart[..2048]),
        ] {
            fs::write(directory.join(name), bytes).unwrap();
        }
        [directory.join("game.md"), directory.join("homebrew")]
    }

    #[test]
    fn loose_and_archived_files_share_identification_in_scan_and_open() {
        use std::io::{Cursor, Write as _};
        use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

        let scratch = crate::launch::tests::Scratch::new("library-content");
        let expected = mixed_library(&scratch.0);
        let roots = std::slice::from_ref(&scratch.0);
        let stop = AtomicBool::new(false);
        let found = scan(roots, &stop).unwrap();
        let listed: Vec<_> = found
            .games
            .iter()
            .map(|game| game.source.path.as_path())
            .collect();
        assert_eq!(listed, expected);

        let config = Config::default();
        let root = scratch.0.join("config");
        let mut files: Vec<_> = fs::read_dir(&scratch.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        // Direct Open must skip unrelated members that precede both games.
        files.sort();
        files.sort_by_key(|path| listed.contains(&path.as_path()));
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for path in files {
            let opened = crate::launch::stage(&config, &root, &path);
            assert_eq!(opened.is_ok(), listed.contains(&path.as_path()), "{path:?}");
            archive
                .start_file(
                    path.file_name().unwrap().to_str().unwrap(),
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .unwrap();
            archive.write_all(&fs::read(path).unwrap()).unwrap();
        }
        for name in ["stray.sg", "stray.sc"] {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(b"unsupported").unwrap();
        }
        let path = scratch.0.join("mixed.zip");
        fs::write(&path, archive.finish().unwrap().into_inner()).unwrap();

        let found = scan(roots, &stop).unwrap();
        assert!(found.folders.iter().all(|folder| folder.error.is_none()));
        let members: Vec<_> = found
            .games
            .iter()
            .filter(|game| game.source.path == path)
            .collect();
        assert_eq!(
            members
                .iter()
                .map(|game| game.source.game_path().as_os_str())
                .collect::<Vec<_>>(),
            // Loose extensionless homebrew stays supported; archive members
            // additionally require a conventional cartridge extension.
            expected
                .into_iter()
                .filter(|path| top_content::has_rom_extension(path))
                .map(|path| path.file_name().unwrap().to_owned())
                .collect::<Vec<_>>()
        );
        let folders = crate::folders::Folders::legacy(root.clone());
        for game in &members {
            let opened = crate::launch::stage_game(&config, &folders, &game.source, None).unwrap();
            let loose = fs::read(scratch.0.join(game.source.game_path())).unwrap();
            assert_eq!(opened.key, crate::game_key(&loose));
        }
        let opened = crate::launch::stage(&config, &root, &path).unwrap();
        assert_eq!(opened.locator.file(), Some(&members[0].source));
    }

    #[test]
    fn pbc_uses_one_payload_override_for_loose_and_archived_content() {
        use std::io::Write as _;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let dir = crate::launch::tests::Scratch::new("pbc-launch");
        let rom = dir.0.join("fixture.sms");
        let zip = dir.0.join("fixture.zip");
        let mut bytes = vec![0; 0x8000];
        bytes[0] = 0x76;
        bytes[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        bytes[0x7fff] = 0x4c;
        fs::write(&rom, &bytes).unwrap();
        let mut archive = ZipWriter::new(fs::File::create(&zip).unwrap());
        archive
            .start_file("fixture.sms", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(&bytes).unwrap();
        archive.finish().unwrap();

        let root = dir.0.join("config");
        let mut config = Config::default();
        for path in [&rom, &zip] {
            let staged = crate::launch::stage(&config, &root, path).unwrap();
            assert_eq!(staged.family, Family::MasterSystem);
            assert!(!staged.is_pbc());
        }

        let key = crate::game_key(&bytes);
        config.game_boards.insert(key.clone(), "sms-sega".into());
        let sms = crate::launch::stage(&config, &root, &rom).unwrap();
        config.game_options.entry(key.clone()).or_default().insert(
            top_runtime::content::CARTRIDGE_SYSTEM.into(),
            PBC_KEY.into(),
        );
        for path in [&rom, &zip] {
            let staged = crate::launch::stage(&config, &root, path).unwrap();
            assert_eq!(staged.family, Family::MegaDrive);
            assert!(staged.is_pbc());
            assert_eq!(staged.key, key);
            assert_eq!(staged.files.save, sms.files.save);
            assert_ne!(staged.files.slots, sms.files.slots);
            assert!(
                staged
                    .board
                    .full
                    .contains("Picture timing is approximate in this build")
            );
        }
        let mut scanner = Scanner::default();
        scanner
            .start_paired(
                vec![dir.0.clone()],
                Overrides::default(),
                Overrides::indexed(
                    &config,
                    top_runtime::content::CARTRIDGE_SYSTEM,
                    top_runtime::content::CARTRIDGE_SYSTEM_PREFIX,
                ),
            )
            .unwrap();
        finish(&mut scanner);
        let matching: Vec<_> = scanner
            .listed()
            .into_iter()
            .map(|(_, game)| game)
            .filter(|game| game.source.path == rom || game.source.path == zip)
            .collect();
        assert_eq!(matching.len(), 2);
        assert!(matching.iter().all(|game| game.pbc));

        config
            .game_options
            .get_mut(&key)
            .unwrap()
            .insert(crate::pairing::OPTION.into(), "attached.cue".into());
        let refused = crate::launch::stage(&config, &root, &rom).err().unwrap();
        assert!(refused.problem.summary.contains("Detach the CD"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("top-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn finish(scanner: &mut Scanner) {
        while !scanner.poll() {
            thread::yield_now();
        }
    }

    #[test]
    fn rar_library_members_reopen_through_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.RAR");
        fs::write(
            &path,
            include_bytes!("../../../crates/top-content/tests/fixtures/rar5.rar"),
        )
        .unwrap();
        let found = scan(&[dir.path().to_owned()], &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 2);
        for game in &found.games {
            assert_eq!(game.family, Some(Family::MegaDrive));
            let (bytes, source) = crate::launch::read(&game.source).unwrap();
            assert_eq!(source, game.source);
            assert_eq!(source.path, path);
            let mark = match source.game_path().to_str().unwrap() {
                "first.md" => 1,
                "second.md" => 2,
                other => panic!("unexpected RAR member {other}"),
            };
            assert_eq!(bytes.last(), Some(&mark));
        }
    }

    #[test]
    fn solid_archive_rescans_reuse_results_and_keep_member_ids() {
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.7z");
        let cart = crate::load_error::tests::synthetic_cartridge();
        let mut writer = ArchiveWriter::new(fs::File::create(&path).unwrap()).unwrap();
        writer
            .push_archive_entries(
                vec![
                    ArchiveEntry::new_file("sub/First.md"),
                    ArchiveEntry::new_file("Second.bin"),
                ],
                vec![
                    SourceReader::new(cart.as_slice()),
                    SourceReader::new(cart.as_slice()),
                ],
            )
            .unwrap();
        writer.finish().unwrap();

        let roots = vec![dir.path().to_owned()];
        let mut scanner = Scanner::default();
        scanner.start(roots.clone()).unwrap();
        finish(&mut scanner);
        let cached = scanner.cached_file(&path).unwrap();
        let entries = |scanner: &mut Scanner| {
            scanner
                .listed()
                .into_iter()
                .map(|(id, game)| (id, game.source.clone()))
                .collect::<Vec<_>>()
        };
        let first = entries(&mut scanner);
        assert_eq!(first.len(), 2);
        assert_ne!(first[0].0, first[1].0);
        assert_eq!(first[0].1.game_path(), Path::new("First.md"));
        assert_eq!(first[1].1.game_path(), Path::new("Second.bin"));
        assert_eq!(
            scanner.listed()[0].1.details.archive.as_deref(),
            Some(format!("{} / sub/First.md", path.display()).as_str())
        );

        scanner.start(roots.clone()).unwrap();
        finish(&mut scanner);
        assert!(std::sync::Arc::ptr_eq(
            &cached,
            &scanner.cached_file(&path).unwrap()
        ));
        assert_eq!(entries(&mut scanner), first);

        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(
            file.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(2),
        )
        .unwrap();
        scanner.start(roots).unwrap();
        finish(&mut scanner);
        assert!(!std::sync::Arc::ptr_eq(
            &cached,
            &scanner.cached_file(&path).unwrap()
        ));
        assert_eq!(entries(&mut scanner), first);
    }

    #[test]
    fn a_replaced_scan_stops_at_its_next_file() {
        let dir = scratch("stop");
        let image = crate::load_error::tests::synthetic_cartridge();
        for index in 0..4 {
            fs::write(dir.join(format!("{index}.bin")), &image).unwrap();
        }
        assert!(scan(std::slice::from_ref(&dir), &AtomicBool::new(true)).is_none());
        let found = scan(std::slice::from_ref(&dir), &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 4);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The images the review found skipped (reference 341) are listed, with their
    /// size and the territories their header declares (Q90) from the scan;
    /// the adapter header survives word swapping.
    #[test]
    fn the_scan_lists_what_the_loader_runs() {
        let dir = scratch("formats");
        let mut images = crate::load_error::tests::mega_drive_images();
        // A neutral image with unknown 8-bit region now asks for a system.
        images
            .iter_mut()
            .find(|(name, _)| *name == "headerless.bin")
            .unwrap()
            .1 = crate::load_error::tests::synthetic_headerless();
        for (name, image) in &images {
            fs::write(dir.join(name), image).unwrap();
        }
        let mut x32 = crate::load_error::tests::synthetic_cartridge();
        x32[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        let swapped: Vec<u8> = x32.chunks(2).flat_map(|p| [p[1], p[0]]).collect();
        fs::write(dir.join("x32.bin"), swapped).unwrap();
        // A large image is listed from its first bytes, with its full size.
        let image = crate::load_error::tests::synthetic_cartridge();
        let path = dir.join("big.bin");
        fs::write(&path, &image[..0x100]).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(64 << 20)
            .unwrap();
        let mut scanner = Scanner::default();
        scanner.start(vec![dir.clone()]).unwrap();
        finish(&mut scanner);
        let mut expected: Vec<_> = images
            .iter()
            .map(|(name, image)| Listed {
                family: Some(Family::MegaDrive),
                pbc: false,
                disc: None,
                candidate: None,
                disc_members: Vec::new(),
                xband_compatible: false,
                snes_xband_fingerprint: None,
                snes_xband_incompatible_board: None,
                source: Source::file(dir.join(name)),
                size: image.len() as u64,
                // The synthetic header declares `J`; one image has none.
                details: CartridgeDetails::default(),
                region: (*name != "headerless.bin").then(|| "Japan".into()),
            })
            .collect();
        expected.push(Listed {
            family: Some(Family::MegaDrive),
            pbc: false,
            disc: None,
            candidate: None,
            disc_members: Vec::new(),
            xband_compatible: false,
            snes_xband_fingerprint: None,
            snes_xband_incompatible_board: None,
            source: Source::file(dir.join("big.bin")),
            size: 64 << 20,
            details: CartridgeDetails::default(),
            region: None,
        });
        expected.push(Listed {
            family: Some(Family::S32x),
            pbc: false,
            disc: None,
            candidate: None,
            disc_members: Vec::new(),
            xband_compatible: false,
            snes_xband_fingerprint: None,
            snes_xband_incompatible_board: None,
            source: Source::file(dir.join("x32.bin")),
            size: x32.len() as u64,
            details: CartridgeDetails::default(),
            region: Some("Japan".to_owned()),
        });
        expected.sort_unstable_by(|a, b| a.source.cmp(&b.source));
        assert_eq!(
            scanner
                .listed()
                .into_iter()
                .map(|(_, game)| game.clone())
                .collect::<Vec<_>>(),
            expected
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A scan reads each file's first [`HEAD`] bytes and its length, and
    /// no more: a 64 MiB image costs 32 KiB (reference 341 review).
    #[test]
    fn a_scan_reads_only_the_head_of_each_file() {
        use std::{cell::RefCell, collections::HashMap, rc::Rc};
        struct Counting {
            inner: Box<dyn Read>,
            read: Rc<RefCell<u64>>,
        }
        impl Read for Counting {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.inner.read(buf)?;
                *self.read.borrow_mut() += n as u64;
                Ok(n)
            }
        }
        let dir = scratch("head");
        let image = crate::load_error::tests::synthetic_cartridge();
        let path = dir.join("big.bin");
        fs::write(&path, &image[..0x100]).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(64 << 20)
            .unwrap();
        let small = crate::load_error::tests::synthetic_cartridge()[..0x400].to_vec();
        fs::write(dir.join("small.bin"), &small).unwrap();
        let counts: Rc<RefCell<HashMap<PathBuf, Rc<RefCell<u64>>>>> = Rc::default();
        let counting = |path: &Path| -> io::Result<(Box<dyn Read>, u64)> {
            let (inner, len) = open(path)?;
            let read = Rc::clone(counts.borrow_mut().entry(path.to_owned()).or_default());
            Ok((Box::new(Counting { inner, read }), len))
        };
        let found = scan_with(
            std::slice::from_ref(&dir),
            &AtomicBool::new(false),
            &counting,
            true,
        )
        .unwrap();
        let read = |name: &str| *counts.borrow()[&dir.join(name)].borrow();
        assert_eq!(read("big.bin"), HEAD as u64);
        assert_eq!(read("small.bin"), small.len() as u64);
        assert_eq!(
            found.games,
            [
                Listed {
                    family: Some(Family::MegaDrive),
                    pbc: false,
                    disc: None,
                    candidate: None,
                    disc_members: Vec::new(),
                    xband_compatible: false,
                    snes_xband_fingerprint: None,
                    snes_xband_incompatible_board: None,
                    source: Source::file(dir.join("big.bin")),
                    size: 64 << 20,
                    details: CartridgeDetails::default(),
                    region: None,
                },
                Listed {
                    family: Some(Family::MegaDrive),
                    pbc: false,
                    disc: None,
                    candidate: None,
                    disc_members: Vec::new(),
                    xband_compatible: false,
                    snes_xband_fingerprint: None,
                    snes_xband_incompatible_board: None,
                    source: Source::file(dir.join("small.bin")),
                    size: 0x400,
                    details: CartridgeDetails::default(),
                    region: Some("Japan".into()),
                }
            ]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    fn swap(bytes: &[u8]) -> Vec<u8> {
        bytes.chunks(2).flat_map(|p| [p[1], p[0]]).collect()
    }

    fn copier(body: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file.extend(body);
        file
    }

    fn interleave(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for block in raw.as_chunks::<0x4000>().0 {
            for lane in [1, 0] {
                out.extend(block.iter().skip(lane).step_by(2));
            }
        }
        out
    }

    fn smd(raw: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file[..3].copy_from_slice(&[u8::try_from(raw.len() / 0x4000).unwrap(), 3, 0]);
        file[8..11].copy_from_slice(&[0xaa, 0xbb, 6]);
        file.extend(interleave(raw));
        file
    }

    fn copier_swapped(raw: &[u8]) -> Vec<u8> {
        copier(&swap(raw))
    }

    type Encode = fn(&[u8]) -> Vec<u8>;

    /// A file name, its bytes, and what both scan and Open must name it:
    /// `None` for a Mega Drive cartridge that starts.
    type Case = (String, Vec<u8>, Option<top_content::Foreign>);

    /// Each container the loader detects, holding a Mega Drive or a 32X
    /// cartridge, with and without a Master System tag at file offset
    /// `$7ff0`, plus a vector-only Mega Drive image.
    fn format_cases() -> Vec<Case> {
        use crate::load_error::tests::{synthetic_cartridge, synthetic_headerless};
        use top_content::Foreign;
        let containers: [(&str, Encode); 6] = [
            ("raw", <[u8]>::to_vec),
            ("swapped", swap),
            ("copier", copier),
            ("copier-swapped", copier_swapped),
            ("smd", smd),
            ("bare-smd", interleave),
        ];
        let md = synthetic_cartridge();
        let mut x32 = md.clone();
        x32[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        let mut cases = Vec::new();
        for (system, payload, expected) in [("md", &md, None), ("32x", &x32, Some(Foreign::S32x))] {
            for (container, encode) in containers {
                for tagged in [false, true] {
                    let mut file = encode(payload);
                    if tagged {
                        file[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
                    }
                    let tag = if tagged { "-tagged" } else { "" };
                    cases.push((format!("{system}-{container}{tag}.bin"), file, expected));
                }
            }
        }
        cases.push(("md-headerless.bin".into(), synthetic_headerless(), None));
        let mut split = smd(&md);
        split[2] = 0x40;
        cases.push((
            "split.smd".into(),
            split,
            Some(Foreign::InvalidImage(top_session::ImageError::PartChain)),
        ));
        cases
    }

    /// The same files through a library scan and through Open, which
    /// must name each alike, as [`format_cases`] expects. Six of these
    /// disagreed before both used one detection path (reference 341: a 32 KiB
    /// prefix of a copier image hid its copier header). The scan reads
    /// each listed container's territory field through that path too (Q90).
    #[test]
    fn scan_and_open_agree_on_every_container() {
        let cases = format_cases();
        let dir = scratch("agree");
        let files = dir.join("files");
        fs::create_dir_all(&files).unwrap();
        for (name, bytes, _) in &cases {
            fs::write(files.join(name), bytes).unwrap();
        }
        let found = scan(std::slice::from_ref(&files), &AtomicBool::new(false)).unwrap();
        let config = top_runtime::config::Config::default();
        let root = dir.join("config");
        for (name, bytes, expected) in &cases {
            let path = files.join(name);
            let game = found.games.iter().find(|game| game.source.path == path);
            let listed = game.is_some();
            let opened = crate::launch::stage(&config, &root, &path);
            if *expected == Some(Foreign::S32x) {
                assert_eq!(game.unwrap().family, Some(Family::S32x), "{name}");
                assert!(
                    opened
                        .err()
                        .unwrap()
                        .problem
                        .detail
                        .contains("32X 68000 (M)"),
                    "{name}"
                );
                continue;
            }
            if let Some(foreign) = expected {
                assert!(!listed, "{name}: scan skips it");
                let refusal = opened.err().expect("Open refuses it").problem;
                assert_eq!(
                    refusal,
                    Box::new(crate::load_error::foreign_problem(*foreign)),
                    "{name}: Open"
                );
                continue;
            }
            assert!(listed, "{name}: scan lists it");
            let region = (!name.contains("headerless")).then(|| "Japan".to_owned());
            assert_eq!(game.unwrap().region, region, "{name}: region");
            let refusal = opened.err().map(|refusal| refusal.problem.detail);
            assert_eq!(refusal, None, "{name}: Open starts it");
            let loaded = top_session::MdSettings::default().load(
                bytes,
                top_session::Format::Auto,
                Box::new([]),
                &[],
                std::num::NonZeroU64::MIN,
            );
            assert!(loaded.is_ok(), "{name}: the loader runs it");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::{tests::pack, *};
    #[test]
    fn header_titles_licensee_and_year_are_optional() {
        let mut bytes = [0; 512];
        bytes[0x110..0x120].copy_from_slice(b"(C)T-1994 1997.A");
        bytes[0x120..0x126].copy_from_slice(b"Garden");
        bytes[0x183..0x18b].copy_from_slice(b"HB-025  ");
        let details = read_details(top_session::Header::new(&bytes));
        assert_eq!(details.header_name.as_deref(), Some("Garden"));
        assert_eq!(details.publisher.as_deref(), Some("T-1994"));
        assert_eq!(details.year, Some(1997));
        assert_eq!(details.code.as_deref(), Some("HB-025"));
        bytes[0x150..0x15a].copy_from_slice(b"Moon  Base");
        assert_eq!(
            read_details(top_session::Header::new(&bytes))
                .header_name
                .as_deref(),
            Some("Moon Base")
        );
        assert_eq!(
            read_details(top_session::Header::new(&[0; 512])),
            CartridgeDetails::default()
        );
    }

    #[test]
    fn library_scan_lists_valid_nsf_and_nsfe_files_under_nes_family() {
        let dir = tempfile::tempdir().unwrap();
        let nsf_path = dir.path().join("chiptune.nsf");
        let mut nsf = vec![0u8; 128];
        nsf[..5].copy_from_slice(b"NESM\x1a");
        nsf[5] = 1;
        nsf[6] = 1;
        nsf[7] = 1;
        nsf[8..10].copy_from_slice(&0x8000u16.to_le_bytes());
        nsf[10..12].copy_from_slice(&0x8000u16.to_le_bytes());
        nsf[12..14].copy_from_slice(&0x8003u16.to_le_bytes());
        nsf[0x0e..0x17].copy_from_slice(b"8-Bit Jam");
        nsf[0x2e..0x36].copy_from_slice(b"Composer");
        nsf.extend_from_slice(&[0x60; 8]);
        fs::write(&nsf_path, &nsf).unwrap();

        let scanned = scan(&[dir.path().to_path_buf()], &AtomicBool::new(false)).unwrap();
        let entry = scanned
            .games
            .iter()
            .find(|g| g.source.path == nsf_path)
            .expect("NSF file should be listed by library scan");
        assert_eq!(entry.family, Some(Family::Nes));
        assert_eq!(entry.title(), "8-Bit Jam");
        assert_eq!(entry.details.publisher.as_deref(), Some("Composer"));
        assert_eq!(entry.details.console_badge.as_deref(), Some("NSF"));
        assert_eq!(entry.region.as_deref(), Some("NTSC"));
    }

    /// Synthetic bytes with no header, signature or known hash.
    fn chip(size: usize, seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..size)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // The high bit keeps the bytes from reading as text.
                state.to_be_bytes()[0] | 0x80
            })
            .collect()
    }

    /// File shapes of an arcade set: a cartridge-sized `.bin`, a board
    /// position as the extension, a large mask ROM, no extension at all.
    fn arcade_chips() -> Vec<(&'static str, Vec<u8>)> {
        let mirrored = chip(4096, 9).repeat(2);
        let mut footer = chip(20 * 1024, 10);
        let end = footer.len() - 8;
        footer[end..].copy_from_slice(&[0xff, 0xc7, 0, 0xc0, 0, 0xc0, 0, 0xc0]);
        vec![
            ("m_boot.bin", chip(2048, 1)),
            ("g_boot.bin", chip(256, 2)),
            ("s_boot.bin", chip(1024, 3)),
            ("315-0000.bin", chip(8192, 4)),
            ("eeprom.bin", chip(128, 5)),
            ("epr-00000a.7", chip(128 << 10, 6)),
            ("opr00000", chip(128 << 10, 7)),
            ("epr-00001.14", chip(512 << 10, 8)),
            ("mpr-00002.32", chip(2 << 20, 11)),
            ("dsp4.bin", chip(4096, 12)),
            ("dsp64.bin", chip(64 << 10, 13)),
            ("dsp512.bin", chip(512 << 10, 14)),
            ("mirrored.bin", mirrored),
            ("footer.bin", footer),
            ("suffix.F8S", chip(8192, 15)),
        ]
    }

    fn drain(scanner: &mut Scanner, root: &Path) {
        scanner.start(vec![root.to_owned()]).unwrap();
        while scanner.scanning() {
            scanner.poll_updates();
            thread::yield_now();
        }
    }

    #[test]
    fn arcade_library_prefers_archives_counts_loose_chips_and_hides_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["sf2ce", "sfiii3", "jojoba", "sf2m7", "sf2rb"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        fs::write(root.join("sf2ce/s92e_23b.8f"), [0; 1024]).unwrap();
        fs::write(root.join("sfiii3/disk.chd"), [0; 4096]).unwrap();
        fs::write(root.join("jojoba/disk.CHD"), [0; 4096]).unwrap();
        fs::write(root.join("sf2rb/.DS_Store"), [0; 512]).unwrap();
        fs::write(root.join("sf2rb/readme.txt"), b"fixture").unwrap();
        fs::write(root.join("sf2m7/u222-2i"), [0; 8192]).unwrap();
        fs::write(root.join("sf2m7/u196-2i"), [0; 8192]).unwrap();
        for name in [
            "sf2ce", "sfiii3", "jojoba", "sfzch", "neogeo", "aes", "qsound",
        ] {
            pack(
                &root.join(format!("{name}.zip")),
                &[("game.md", crate::load_error::tests::synthetic_cartridge())],
            );
        }
        let found = scan(&[root.to_owned()], &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 5);
        let row = |code: &str| {
            found
                .games
                .iter()
                .find(|row| row.details.code.as_deref() == Some(code))
                .unwrap()
        };
        for code in ["sf2ce", "sfiii3", "jojoba"] {
            let item = row(code);
            assert_eq!(item.source, Source::file(root.join(format!("{code}.zip"))));
            assert!(item.size > 0);
        }
        assert_eq!(row("sf2ce").title(), "Street Fighter II': Champion Edition");
        assert_eq!(
            row("sf2m7").title(),
            "Street Fighter II': Champion Edition (M7)"
        );
        assert_eq!(row("sf2m7").details.parent_set.as_deref(), Some("sf2ce"));
        assert_eq!(row("sf2m7").size, 16384);
        assert!(row("sfzch").title().contains("Street Fighter Zero"));
    }

    #[test]
    fn arcade_merged_parent_suppresses_only_its_verified_loose_clone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = root.join("sf2ce.zip");
        pack(&archive, &[("sf2m7/fixture", vec![1])]);
        let loose = root.join("sf2m7");
        let other = root.join("sf2m5");
        for folder in [&loose, &other] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("fixture"), [1]).unwrap();
        }
        // Supply the result of socket verification without retail media.
        let merged: MergedSets = |path| {
            if path.is_dir() {
                return Ok(Vec::new());
            }
            let child = Source::merged_set(path, "sf2m7");
            let (_, info) = top_runtime::family::source_set(&child).unwrap();
            Ok(vec![(child, info)])
        };
        let mut found = FileEntry::default();
        for path in [&archive, &loose, &other] {
            let (family, info) = top_runtime::family::scan_set(path).unwrap();
            let game = set_row(Source::file(path), 1, family, &info);
            list_sets(&mut found, game, merged);
        }
        let sources: Vec<_> = found.games.into_iter().map(|g| g.source).collect();
        assert_eq!(
            sources,
            [
                Source::file(&archive),
                Source::merged_set(&archive, "sf2m7"),
                Source::file(&other),
            ]
        );
    }

    #[test]
    fn a_disc_added_later_makes_the_archive_of_its_set_read_again() {
        // The archive, the set that its row names and the folder of the disc.
        // The chips of a renamed archive fit both revisions, so the disc of
        // the older one gives the row another set.
        for (file, set, older) in [
            ("jojoba.zip", "jojoba", "jojoba"),
            ("renamed.zip", "sfiii3", "sfiii3r1"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let named = dir.path().join(format!("{set}.zip"));
            let archive = dir.path().join(file);
            let folder = dir.path().join(older);
            pack(&named, &[("unrelated", vec![0])]);
            fs::create_dir(&folder).unwrap();
            let (family, info) = top_runtime::family::scan_set(&named).unwrap();
            fs::rename(&named, &archive).unwrap();
            let game = set_row(Source::file(&archive), 1, family, &info);
            let mut found = FileEntry::default();
            list_sets(&mut found, game, |_| Ok(Vec::new()));
            let unchanged = || found.dependencies.iter().all(cache::Dependency::unchanged);
            assert!(!found.dependencies.is_empty(), "{file}");
            assert!(unchanged());
            fs::write(folder.join("disc.chd"), [0]).unwrap();
            // The time of a folder can be too coarse for two quick changes.
            #[cfg(unix)]
            fs::File::open(&folder)
                .unwrap()
                .set_modified(std::time::SystemTime::UNIX_EPOCH)
                .unwrap();
            assert!(!unchanged(), "{file}");
        }
    }

    #[test]
    fn arcade_merged_selection_uses_clone_key_and_reports_its_own_missing_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sf2ce.zip");
        pack(&path, &[("unrelated", vec![0])]);
        let child = Source::merged_set(&path, "sf2m7");
        let parent = Source::file(&path);
        let key = |source| crate::launch::cartridge_key(source).unwrap().unwrap();
        assert_eq!(key(&child), crate::game_key(b"sf2m7"));
        assert_ne!(key(&child), key(&parent));
        let config = top_runtime::config::Config::default();
        let folders = crate::folders::Folders::legacy(dir.path().to_owned());
        let error = crate::launch::family::stage_set(&config, &folders, &child, None, None)
            .unwrap()
            .err()
            .unwrap();
        assert!(
            error.problem.detail.contains("u222-2i"),
            "{:?}",
            error.problem
        );
        assert!(top_runtime::family::source_set(&Source::merged_set(&path, "sf2ee")).is_none());
    }

    #[test]
    fn neogeo_zip_keeps_distinct_arcade_and_console_ids_across_scans() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("mslug.ZIP");
        pack(&path, &[("fixture", vec![0])]);
        let found = scan(&[root.to_owned(), root.to_owned()], &AtomicBool::new(false)).unwrap();
        assert_eq!(found.games.len(), 2);
        assert_eq!(found.games[0].family, Some(Family::NeoGeo));
        assert_eq!(found.games[1].family, Some(Family::Arcade));
        assert_eq!(found.games[0].details, found.games[1].details);
        assert_eq!(found.games[0].details.neogeo.as_ref().unwrap().set, "mslug");

        let mut scanner = Scanner::default();
        drain(&mut scanner, root);
        let ids = |scanner: &mut Scanner| {
            scanner
                .listed()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        let before = ids(&mut scanner);
        assert_eq!(before.len(), 2);
        assert_ne!(before[0], before[1]);
        assert_eq!(scanner.id_for(&Source::file(&path)), before[0]);
        assert_eq!(scanner.neogeo_sources().len(), 1);
        drain(&mut scanner, root);
        assert_eq!(ids(&mut scanner), before);
        for (id, game) in before.into_iter().zip(&found.games) {
            assert_eq!(scanner.game_of(id), Some(game));
            assert_eq!(scanner.source_of(id), Some(&Source::file(&path)));
        }
    }

    #[test]
    fn neogeo_cached_zips_expand_once_except_for_aes_only_sets() {
        let dir = tempfile::tempdir().unwrap();
        let roots = [dir.path().to_owned()];
        let cache_path = dir.path().join("library.json");
        let mut files = cache::Files::new();
        // The current catalogue has no AES-only recipe. Exercise the exact
        // scan metadata the recipe flag supplies, including an old snapshot.
        for (name, aes_only) in [
            ("home.zip", true),
            ("both.zip", false),
            ("image.neo", false),
        ] {
            let path = dir.path().join(name);
            let mut game = listed(Source::file(&path), 1, Some(Family::NeoGeo), None);
            game.details.neogeo = Some(top_ui::game_list::NeoGeoEntry {
                aes_only,
                set: name.into(),
                ..Default::default()
            });
            let file = FileEntry {
                games: vec![game],
                ..FileEntry::default()
            };
            files.insert(path, file.into());
        }
        for _ in 0..2 {
            cache::write(&cache_path, &files, &roots).unwrap();
            (files, _) = cache::read(&cache_path, &roots).unwrap();
            let families = |name| {
                files[&dir.path().join(name)]
                    .games
                    .iter()
                    .map(|row| row.family.unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(families("home.zip"), [Family::NeoGeo]);
            assert_eq!(families("image.neo"), [Family::NeoGeo]);
            assert_eq!(families("both.zip"), [Family::NeoGeo, Family::Arcade]);
        }
    }

    fn sega_header(region: u8) -> Vec<u8> {
        let mut bytes = vec![0; 0x8000];
        bytes[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        bytes[0x7fff] = region << 4 | 0xc;
        bytes
    }

    #[test]
    fn arcade_chip_dumps_are_not_listed_beside_a_game() {
        let scratch = crate::launch::tests::Scratch::new("library-arcade-chips");
        let mut members = arcade_chips();
        for (name, bytes) in &members {
            fs::write(scratch.0.join(name), bytes).unwrap();
        }
        pack(&scratch.0.join("arcade.zip"), &members);
        members.push(("game.sms", sega_header(4)));
        pack(&scratch.0.join("mixed.zip"), &members);

        let found = scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
        // The scan does meet the "possible Atari image" guess, loose and packed.
        for name in ["m_boot.bin", "footer.bin", "mirrored.bin", "suffix.F8S"] {
            let rows = found
                .games
                .iter()
                .filter(|game| game.source.game_path().ends_with(name));
            assert_eq!(rows.count(), 3, "{name}");
        }
        assert_eq!(found.folders[0].games, 1);

        let mut scanner = Scanner::default();
        drain(&mut scanner, &scratch.0);
        let listed: Vec<_> = scanner
            .listed()
            .into_iter()
            .map(|(_, game)| (game.source.game_path().to_owned(), game.family))
            .collect();
        assert_eq!(
            listed,
            [("game.sms".into(), Some(Family::MasterSystem))],
            "one game among the stray files"
        );
        assert_eq!(scanner.folders[0].games, 1);
    }

    #[test]
    fn shared_evidence_lists_a_file_under_the_preferred_system() {
        let scratch = crate::launch::tests::Scratch::new("library-shared-evidence");
        let cases = [
            // The name says one console, the header another.
            ("a.sms", sega_header(6), System::MasterSystem),
            ("b.gg", sega_header(4), System::MasterSystem),
            ("c.sg", sega_header(6), System::GameGear),
            // A Sega 8-bit header that names neither console.
            ("d.bin", sega_header(0), System::MasterSystem),
        ];
        for (name, bytes, _) in &cases {
            fs::write(scratch.0.join(name), bytes).unwrap();
        }
        pack(
            &scratch.0.join("pack.zip"),
            &cases.clone().map(|(name, bytes, _)| (name, bytes)),
        );
        let mut scanner = Scanner::default();
        drain(&mut scanner, &scratch.0);
        let listed = scanner.listed();
        assert_eq!(listed.len(), 2 * cases.len());
        for (_, game) in listed {
            let name = game.source.game_path();
            let (_, _, system) = cases.iter().find(|case| name.ends_with(case.0)).unwrap();
            assert!(!game.settled(), "{name:?}");
            assert_eq!(game.candidate, Some(*system), "{name:?}");
        }
        assert_eq!(scanner.folders[0].games, 2 * cases.len());
    }

    #[test]
    fn a_file_is_listed_under_the_system_it_ran_as() {
        let scratch = crate::launch::tests::Scratch::new("library-ran-as");
        let root = scratch.0.join("games");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("both.sms"), sega_header(6)).unwrap();
        fs::write(root.join("settled.sms"), sega_header(4)).unwrap();
        fs::write(root.join("chip.bin"), chip(4096, 1)).unwrap();
        fs::write(root.join("other.bin"), chip(4096, 2)).unwrap();
        fs::write(root.join("blank.iso"), vec![0; 2048 * 32]).unwrap();
        pack(&root.join("set.zip"), &arcade_chips());

        let cache = scratch.0.join("library.json");
        let mut scanner = Scanner::load(cache.clone(), std::slice::from_ref(&root));
        drain(&mut scanner, &root);
        let names = |scanner: &mut Scanner| -> Vec<_> {
            scanner
                .listed()
                .into_iter()
                .map(|(_, game)| {
                    let name = game.source.game_path().to_string_lossy();
                    let name = name.rsplit(['/', '\\']).next().unwrap().to_owned();
                    (name, game.candidate)
                })
                .collect()
        };
        let both = |system| ("both.sms".to_owned(), Some(system));
        let settled = ("settled.sms".to_owned(), None);
        assert_eq!(
            names(&mut scanner),
            [both(System::MasterSystem), settled.clone()]
        );

        scanner.place(|source| {
            let name = source.game_path().file_name()?.to_str()?;
            match name {
                "both.sms" | "settled.sms" => Some(System::GameGear),
                "chip.bin" | "dsp4.bin" => Some(System::Atari2600),
                "blank.iso" => Some(System::Pcfx),
                _ => None,
            }
        });
        let placed = [
            ("blank.iso".to_owned(), Some(System::Pcfx)),
            both(System::GameGear),
            ("chip.bin".to_owned(), Some(System::Atari2600)),
            ("dsp4.bin".to_owned(), Some(System::Atari2600)),
            settled,
        ];
        assert_eq!(names(&mut scanner), placed);
        assert_eq!(scanner.folders[0].games, placed.len());
        // The snapshot keeps the placement for the next start.
        drop(scanner);
        let mut reopened = Scanner::load(cache, std::slice::from_ref(&root));
        assert_eq!(names(&mut reopened), placed);
        assert_eq!(reopened.folders[0].games, placed.len());
    }
}
