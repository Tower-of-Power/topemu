// SPDX-License-Identifier: MPL-2.0
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use md5::Md5;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_content::{Family, Source};
use top_runtime::config::Config;
use top_ui::{
    game_list::{CartridgeHashes, GameId},
    settings::DataFolder,
};

use super::LocalGame;
use crate::{folders::Folders, library::Stamp};

pub(super) struct Job {
    pub id: GameId,
    pub source: Source,
    pub family: Option<Family>,
    // Both launch targets of a Neo Geo ZIP share this key and the cached hashes.
    pub neogeo_key: Option<String>,
    pub disc: Option<DiscKind>,
    pub media: Media,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DiscKind {
    Tdo,
    PceCd,
    JaguarCd,
}

pub(super) enum Media {
    Read,
    // A row restored at startup can reuse its saved hash without opening media.
    Saved(Option<Stamp>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
enum CartridgeLayout {
    Raw,
    Sega,
    Snes,
    Nes,
    HuCard,
    Jaguar,
}

impl From<Option<Family>> for CartridgeLayout {
    fn from(family: Option<Family>) -> Self {
        match family {
            Some(Family::MegaDrive | Family::S32x) => Self::Sega,
            Some(Family::Snes) => Self::Snes,
            Some(Family::Nes) => Self::Nes,
            Some(Family::PcEngine | Family::SuperGrafx) => Self::HuCard,
            Some(Family::Jaguar) => Self::Jaguar,
            _ => Self::Raw,
        }
    }
}

/// A versioned on-disk index. Keys include the full source path and archive
/// member identity but store neither, so undecodable paths round-trip too.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
struct CachedHash {
    stamp: Stamp,
    normalize_md: bool,
    #[serde(default)]
    cartridge_layout: Option<CartridgeLayout>,
    #[serde(default)]
    tdo: bool,
    #[serde(default)]
    pce_cd: bool,
    crc32: u32,
    md5: [u8; 16],
    sha1: [u8; 20],
    save_key: String,
}

impl CachedHash {
    fn disc_kind(&self) -> Option<DiscKind> {
        if self.tdo {
            Some(DiscKind::Tdo)
        } else if self.pce_cd {
            Some(DiscKind::PceCd)
        } else if crate::launch::jag::cd_game_key(&self.save_key) {
            Some(DiscKind::JaguarCd)
        } else {
            None
        }
    }
}

fn source_key(source: &Source) -> String {
    let path_bytes = source.path.as_os_str().as_encoded_bytes();
    let mut sha = Sha256::new();
    sha.update(path_bytes.len().to_le_bytes());
    sha.update(path_bytes);
    if let Some(member) = &source.member {
        sha.update(member.index().to_le_bytes());
        sha.update(member.name().as_bytes());
    }
    format!("{:x}", sha.finalize())
}

fn digests(payload: &[u8]) -> CartridgeHashes {
    let (mut crc32, mut md5, mut sha1) = (crc32fast::Hasher::new(), Md5::new(), Sha1::new());
    for block in payload.chunks(64 * 1024) {
        crc32.update(block);
        md5.update(block);
        sha1.update(block);
    }
    CartridgeHashes {
        crc32: crc32.finalize(),
        md5: md5.finalize().into(),
        sha1: sha1.finalize().into(),
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static PAYLOAD_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn lookup(job: &Job, prev: Option<&CachedHash>) -> io::Result<CachedHash> {
    lookup_with(job, prev, None)
}

fn lookup_with(
    job: &Job,
    prev: Option<&CachedHash>,
    disc: Option<(&top_content::StreamOptions, &AtomicBool)>,
) -> io::Result<CachedHash> {
    let stamp = match job.media {
        Media::Read => Stamp::read(&job.source.path),
        Media::Saved(stamp) => stamp,
    }
    .ok_or(io::ErrorKind::NotFound)?;
    let layout = CartridgeLayout::from(job.family);
    if let Some(prev) = prev.filter(|entry| {
        entry.stamp == stamp
            && entry.cartridge_layout.unwrap_or(CartridgeLayout::Raw) == layout
            && (!entry.normalize_md || entry.cartridge_layout.is_some())
            && entry.disc_kind() == job.disc
            // Older indexes keyed a Neo Geo set by its bytes.
            && job.neogeo_key.as_ref().is_none_or(|key| key == &entry.save_key)
            // CUE/ISO file stamps only cover the sheet file, not sibling binary tracks,
            // so `Media::Read` re-probes discs instead of reusing a single-file stamp.
            && (job.disc.is_none() || matches!(job.media, Media::Saved(_)))
    }) {
        return Ok(prev.clone());
    }
    if matches!(job.media, Media::Saved(_)) {
        return Err(io::ErrorKind::NotFound.into());
    }
    if let Some(kind) = job.disc {
        let (stream, stop) = disc.ok_or(io::ErrorKind::InvalidInput)?;
        return hash_disc(&job.source.path, kind, stamp, stream, stop);
    }
    #[cfg(test)]
    PAYLOAD_READS.set(PAYLOAD_READS.get() + 1);
    let bytes = if let Some((_, set)) = top_runtime::family::source_set(&job.source) {
        set.descriptor.to_vec()
    } else {
        job.source.read_library_payload_bounded()?.0
    };
    let payload = cartridge_payload(&bytes, &job.source, layout)?;
    let CartridgeHashes { crc32, md5, sha1 } = digests(&payload);
    let save_key = job
        .neogeo_key
        .clone()
        .unwrap_or_else(|| crate::game_key(&bytes));
    if Some(stamp) != Stamp::read(&job.source.path) {
        return Err(io::Error::other("Cartridge changed while hashing"));
    }
    Ok(CachedHash {
        stamp,
        normalize_md: layout != CartridgeLayout::Raw,
        cartridge_layout: Some(layout),
        tdo: false,
        pce_cd: false,
        crc32,
        md5,
        sha1,
        save_key,
    })
}

fn hash_disc(
    path: &Path,
    kind: DiscKind,
    stamp: Stamp,
    stream: &top_content::StreamOptions,
    stop: &AtomicBool,
) -> io::Result<CachedHash> {
    use top_content::{DiscFamily, DiscIdentification};

    let cancelled = || stop.load(Ordering::Acquire);
    let options = top_content::ImportOptions::cancelling(&cancelled);
    let disc = top_content::stream_disc(path, &options, stream).map_err(io::Error::other)?;
    let family = match kind {
        DiscKind::Tdo => Some(DiscFamily::Tdo),
        DiscKind::PceCd => Some(DiscFamily::PceCd),
        DiscKind::JaguarCd => None,
    };
    if let Some(family) = family
        && top_content::identify_disc(Some(&disc))
            .map_err(io::Error::other)?
            .identification
            != DiscIdentification::Identified(family)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if Stamp::read(path) != Some(stamp) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (sha1, save_key) = match kind {
        DiscKind::Tdo => (
            disc.data_track_raw_sha1().ok_or(io::ErrorKind::NotFound)?,
            crate::launch::tdo::disc_key(&disc),
        ),
        DiscKind::PceCd => {
            let sha1 = disc.pce_cd_sha1().map_err(io::Error::other)?;
            (sha1, crate::launch::pcecd::key_of(sha1))
        }
        DiscKind::JaguarCd => (
            disc.manifest()
                .jaguar_cd_sha1
                .ok_or(io::ErrorKind::NotFound)?,
            crate::launch::jag::disc_key(&disc),
        ),
    };
    Ok(CachedHash {
        stamp,
        normalize_md: false,
        cartridge_layout: None,
        tdo: kind == DiscKind::Tdo,
        pce_cd: kind == DiscKind::PceCd,
        crc32: 0,
        md5: [0; 16],
        sha1,
        save_key,
    })
}

fn cartridge_payload<'a>(
    bytes: &'a [u8],
    source: &Source,
    layout: CartridgeLayout,
) -> io::Result<Cow<'a, [u8]>> {
    Ok(match layout {
        CartridgeLayout::Sega => Cow::Owned(
            top_session::Image::load(bytes, top_session::Format::Auto)
                .map_err(|error| io::Error::other(format!("Invalid cartridge image: {error:?}")))?
                .into_bytes(),
        ),
        CartridgeLayout::Jaguar => {
            Cow::Borrowed(top_runtime::launch::jag::Cartridge::normalized_bytes(bytes))
        }
        CartridgeLayout::Snes => {
            let opts = top_content::snes::SnesLoadOptions {
                file_name: source
                    .game_path()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(ToOwned::to_owned),
                ..top_content::snes::SnesLoadOptions::default()
            };
            match top_content::snes::resolve_snes_desktop(bytes, &opts) {
                Ok(resolved) => Cow::Owned(resolved.rom.into_vec()),
                Err(_) => Cow::Borrowed(bytes),
            }
        }
        CartridgeLayout::HuCard => {
            // Headerless CPU-order image; an ambiguous dump is hashed as stored.
            match top_content::pce::prepare_hucard(bytes, top_content::pce::Options::default(), &[])
            {
                Ok(prepared) => Cow::Owned(prepared.rom),
                Err(_) => Cow::Borrowed(bytes),
            }
        }
        CartridgeLayout::Nes => {
            match top_content::nes::resolve(
                bytes,
                &top_content::nes::container::HardwareFields::default(),
            ) {
                Ok(resolved) => match resolved.media {
                    top_content::nes::loader::Load::Cartridge(cart) => {
                        let mut raw =
                            Vec::with_capacity(cart.chips.prg_len() + cart.chips.chr_len());
                        for chip in cart.chips.prg.iter().chain(&cart.chips.chr) {
                            raw.extend_from_slice(chip);
                        }
                        Cow::Owned(raw)
                    }
                    top_content::nes::loader::Load::Other(_) => Cow::Borrowed(bytes),
                },
                Err(_) => Cow::Borrowed(bytes),
            }
        }
        CartridgeLayout::Raw => Cow::Borrowed(bytes),
    })
}

struct Saves<'a> {
    folders: &'a Folders,
    config: &'a Config,
    named: HashMap<String, String>,
    battery: HashSet<(String, String)>,
    nes_battery: HashSet<String>,
    fds_delta: HashSet<String>,
    gb_battery: HashSet<String>,
    lynx_durable: HashSet<String>,
    gba_battery: HashSet<String>,
    states: HashSet<(String, String)>,
    tdo: crate::launch::tdo::SlotLookup,
}

fn hashed_saves(dir: &Path, extension: &str, separator: char) -> HashSet<(String, String)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let (system, tail) = name.to_str()?.strip_suffix(extension)?.split_once('-')?;
            let (key, _) = tail.split_once(separator)?;
            // A PC Engine CD is keyed by its program data, not a payload.
            (key.len() == 64 || crate::launch::pcecd::game_key(key))
                .then(|| (system.to_owned(), key.to_owned()))
        })
        .collect()
}

fn nes_battery_saves(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let stem = name.to_str()?.strip_suffix(".sav")?.strip_prefix("nes-")?;
            let key = stem.split_once('-').map_or(stem, |(k, _)| k);
            (key.len() == 64).then(|| key.to_owned())
        })
        .collect()
}

fn fds_delta_saves(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let key = name.to_str()?.strip_suffix(".fdsd")?.strip_prefix("fds-")?;
            (key.len() == 64).then(|| key.to_owned())
        })
        .collect()
}

fn gb_battery_saves(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let stem = name.to_str()?.strip_suffix(".sav")?;
            let (key, _) = stem.split_once('-')?;
            (key.len() == 64).then(|| key.to_owned())
        })
        .collect()
}

fn lynx_durable_saves(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let stem = name
                .strip_suffix(".e2p")
                .or_else(|| name.strip_suffix(".nvram"))?;
            let key = stem.strip_prefix("lynx-")?;
            (key.len() == 64).then(|| key.to_owned())
        })
        .collect()
}

fn gba_battery_saves(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let stem = name.to_str()?.strip_suffix(".sav")?.strip_prefix("gba-")?;
            let (key, _) = stem.split_once('-')?;
            (key.len() == 64).then(|| key.to_owned())
        })
        .collect()
}

impl<'a> Saves<'a> {
    fn read(folders: &'a Folders, config: &'a Config) -> Self {
        let saves_dir = folders.path(DataFolder::Saves, config);
        Self {
            folders,
            config,
            named: folders.library_save_names(config),
            battery: hashed_saves(&saves_dir, ".srm", '-'),
            nes_battery: nes_battery_saves(&saves_dir),
            fds_delta: fds_delta_saves(&saves_dir),
            gb_battery: gb_battery_saves(&saves_dir),
            lynx_durable: lynx_durable_saves(&saves_dir),
            gba_battery: gba_battery_saves(&saves_dir),
            states: hashed_saves(&folders.path(DataFolder::States, config), ".state", '.'),
            tdo: crate::launch::tdo::SlotLookup::new(config, folders),
        }
    }

    fn profiled_save(&self, job: &Job, key: &str) -> Option<bool> {
        let battery = || {
            self.folders.library_has_battery(
                self.config,
                key,
                self.named.get(key).map(String::as_str),
            )
        };
        if job.family == Some(Family::S32x) || crate::launch::x32cd_game_key(key) {
            return Some(
                battery()
                    || crate::launch::mars_library_slots(self.folders, self.config, key)
                        .is_some_and(|slots| slots.iter().any(|p| p.is_file())),
            );
        }
        // Only Exact can fall through to the unscoped, indexed slots.
        if (job.family == Some(Family::Jaguar) || job.disc == Some(DiscKind::JaguarCd))
            && let Some(tag) = crate::launch::jag::library_slot_profile(self.config, key)
        {
            let states = self.folders.path(DataFolder::States, self.config);
            return Some(
                battery()
                    || crate::folders::GameFiles::profile_slots(&states, key, tag)
                        .is_ok_and(|slots| slots.iter().any(|p| p.is_file())),
            );
        }
        None
    }

    fn has(&mut self, job: &Job, key: &str) -> bool {
        // Backup RAM belongs to the console, so only states are a disc's own.
        if job.disc == Some(DiscKind::PceCd) {
            return self.states.contains(&("pce".to_owned(), key.to_owned()));
        }
        if job.disc == Some(DiscKind::Tdo) {
            return self.tdo.has_slot(self.folders, self.config, key);
        }
        if let Some(found) = self.profiled_save(job, key) {
            return found;
        }
        match job.family {
            Some(
                family
                @ (Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000),
            ) => {
                let key = key.to_owned();
                let identity = (family.key().to_owned(), key.clone());
                self.battery.contains(&identity)
                    || self.states.contains(&identity)
                    || (family == Family::MasterSystem
                        && self.states.contains(&("pbc".to_owned(), key)))
            }
            Some(Family::GameBoy | Family::GameBoyColor) => {
                self.gb_battery.contains(key)
                    || self.states.contains(&("gb".to_owned(), key.to_owned()))
            }
            Some(Family::GameBoyAdvance) => {
                self.gba_battery.contains(key)
                    || self.states.contains(&("gba".to_owned(), key.to_owned()))
            }
            Some(Family::Lynx) => {
                self.lynx_durable.contains(key)
                    || self.states.contains(&("lynx".to_owned(), key.to_owned()))
            }
            // These never save, so no save file is looked for.
            Some(
                family @ (Family::Gamecom
                | Family::Odyssey2
                | Family::Intellivision
                | Family::Channelf),
            ) => self
                .states
                .contains(&(family.key().to_owned(), key.to_owned())),
            // Its cards are in the build and are never hashed.
            Some(Family::Odyssey) => false,
            // The name of its save file holds the kind of memory.
            Some(Family::N64) => {
                self.states.contains(&("n64".to_owned(), key.to_owned()))
                    || crate::launch::n64::save_files(self.folders, self.config, key)
                        .save
                        .is_file()
            }
            Some(Family::PcEngine | Family::SuperGrafx) => {
                self.states.contains(&("pce".to_owned(), key.to_owned()))
            }
            Some(Family::Snes) => {
                let identity = ("snes".to_owned(), key.to_owned());
                self.battery.contains(&identity) || self.states.contains(&identity)
            }
            Some(Family::Nes) => {
                self.nes_battery.contains(key)
                    || self.states.contains(&("nes".to_owned(), key.to_owned()))
            }
            Some(Family::Fds) => {
                self.fds_delta.contains(key)
                    || self.states.contains(&("fds".to_owned(), key.to_owned()))
            }
            None
            | Some(
                Family::MegaDrive
                | Family::S32x
                | Family::Atari2600
                | Family::Atari5200
                | Family::Atari7800
                | Family::Atari8Bit
                | Family::Jaguar
                | Family::NeoGeo
                | Family::NeoGeoCd
                | Family::Pcfx
                | Family::Tdo
                | Family::NeoGeoPocket
                | Family::NeoGeoPocketColor
                | Family::Psx
                | Family::Dc,
            ) => self.folders.library_has_save(
                self.config,
                key,
                self.named.get(key).map(String::as_str),
            ),
            Some(family) => {
                let state = (family.key().to_owned(), key.to_owned());
                self.states.contains(&state)
                    || crate::launch::own_save_files(self.folders, self.config, family, key)
                        .save
                        .is_file()
            }
        }
    }
}

pub(super) fn run(
    jobs: Vec<Job>,
    priority: &Mutex<Vec<GameId>>,
    stop: &AtomicBool,
    dir: &Path,
    folders: &Folders,
    config: &Config,
    mut publish: impl FnMut(GameId, LocalGame) -> bool,
) {
    if jobs.is_empty() || stop.load(Ordering::Acquire) {
        return;
    }
    let index = dir.join("index-v1.json");
    // The second read is for an index that is moved in between.
    let previous: HashMap<String, CachedHash> = fs::read(folders.where_cached(&index))
        .or_else(|_| fs::read(&index))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut current = HashMap::with_capacity(jobs.len());
    let has_saved = jobs.iter().any(|job| matches!(job.media, Media::Saved(_)));
    let mut order: VecDeque<_> = jobs.iter().map(|job| job.id).collect();
    let mut pending: HashMap<_, _> = jobs.into_iter().map(|job| (job.id, job)).collect();
    let mut saves = Saves::read(folders, config);
    let disc = crate::launch::ngcd::stream_options(folders);
    let mut cancelled = false;
    while !pending.is_empty() && !stop.load(Ordering::Acquire) {
        let preferred = priority
            .lock()
            .ok()
            .and_then(|ids| ids.iter().find_map(|id| pending.remove(id)));
        let Some(job) = preferred.or_else(|| {
            loop {
                if let Some(job) = pending.remove(&order.pop_front()?) {
                    break Some(job);
                }
            }
        }) else {
            break;
        };
        let key = source_key(&job.source);
        let cached = current.get(&key).or_else(|| previous.get(&key));
        if let Ok(result) = lookup_with(&job, cached, Some((&disc, stop))) {
            let hashes = CartridgeHashes {
                crc32: result.crc32,
                md5: result.md5,
                sha1: result.sha1,
            };
            let local = LocalGame {
                hashes,
                has_saves: saves.has(&job, &result.save_key),
                save_key: result.save_key.as_str().into(),
            };
            current.insert(key, result);
            if !publish(job.id, local) {
                cancelled = true;
                break;
            }
        }
    }
    if cancelled || has_saved || stop.load(Ordering::Acquire) {
        // Preserve unvisited stamps on interruption. A replacement worker
        // reads this merged index after this worker releases its cache lock.
        if current
            .iter()
            .all(|(key, value)| previous.get(key) == Some(value))
        {
            return;
        }
        let mut merged = previous;
        merged.extend(current);
        write_index(&index, &merged);
    } else if current != previous {
        write_index(&index, &current);
    }
}

fn write_index(path: &Path, entries: &HashMap<String, CachedHash>) {
    if let Some(dir) = path.parent()
        && let Ok(bytes) = serde_json::to_vec(entries)
        && fs::create_dir_all(dir).is_ok()
    {
        let _ = top_runtime::atomic_replace(path, &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write as _, time::Duration};

    #[test]
    fn library_hashes_use_the_canonical_payload_and_invalidate_saved_stamps() {
        let dir = tempfile::tempdir().unwrap();
        let loose = dir.path().join("Fixture.md");
        let archive = dir.path().join("Fixture.zip");
        let mut payload = vec![0; 0x4000];
        payload[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let mut swapped = payload.clone();
        for word in swapped.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
        let mut container = vec![0; 512];
        container.extend(&swapped);
        fs::write(&loose, &container).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("Fixture.md", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&payload).unwrap();
        zip.finish().unwrap();
        let job = |file: &Path| Job {
            id: GameId(1),
            source: Source::file(file),
            family: Some(Family::MegaDrive),
            neogeo_key: None,
            disc: None,
            media: Media::Read,
        };
        let loose = job(&loose);
        let archived = lookup(&job(&archive), None).unwrap();
        let cached = lookup(&loose, None).unwrap();
        assert_eq!(cached.crc32, 0xbb44_7895);
        assert_eq!(
            cached.md5,
            [
                0x32, 0x4c, 0x35, 0x81, 0xa9, 0x05, 0xe2, 0xa3, 0xcd, 0xf6, 0xfa, 0xd0, 0x71, 0x8e,
                0x6d, 0x13
            ]
        );
        assert_eq!(
            cached.sha1,
            [
                0x05, 0x22, 0x3d, 0x72, 0x1c, 0x46, 0x4c, 0x7d, 0xc0, 0x98, 0x26, 0x9e, 0x36, 0x71,
                0xfe, 0x4a, 0xef, 0xf8, 0x5d, 0x6d
            ]
        );
        assert_eq!(cached.sha1, archived.sha1);

        let file = fs::File::options()
            .write(true)
            .open(&loose.source.path)
            .unwrap();
        container[600] ^= 1;
        fs::write(&loose.source.path, &container).unwrap();
        let changed = file.metadata().unwrap().modified().unwrap() + Duration::from_secs(10);
        file.set_modified(changed).unwrap();
        let new_date = lookup(&loose, Some(&cached)).unwrap();
        assert_ne!(cached.sha1, new_date.sha1);
        file.set_len(container.len() as u64 + 2).unwrap();
        file.set_modified(changed).unwrap();
        let new_size = lookup(&loose, Some(&new_date)).unwrap();
        assert_ne!(new_date.sha1, new_size.sha1);
    }

    #[test]
    fn tdo_library_save_marks_follow_the_selected_profile_and_leave_cartridges_unchanged() {
        fn make_saves<'a>(folders: &'a Folders, config: &'a Config) -> Saves<'a> {
            let mut saves = Saves::read(folders, config);
            saves.tdo = crate::launch::tdo::SlotLookup::with_firmware_digests(
                top_content::firmware::tdo::TdoModel::PanasonicFz1Usa,
                [0x11; 32],
                None,
            );
            saves
        }

        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        let tdo_key = top_runtime::content_key::tdo_disc([0x1a; 32]);
        let tdo_job = Job {
            id: GameId(1),
            source: Source::file(dir.path().join("disc.chd")),
            family: None,
            neogeo_key: None,
            disc: Some(DiscKind::Tdo),
            media: Media::Read,
        };
        let md_key = "b".repeat(64);
        let md_job = Job {
            id: GameId(2),
            source: Source::file(dir.path().join("cart.md")),
            family: Some(Family::MegaDrive),
            neogeo_key: None,
            disc: None,
            media: Media::Read,
        };
        let md_files = folders.game(&config, &md_key, Some("Fixture")).unwrap();
        fs::create_dir_all(md_files.save.parent().unwrap()).unwrap();
        fs::write(&md_files.save, b"battery").unwrap();

        let write_slot = |path: &Path, bytes: &[u8]| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        };

        // Console NVRAM alone never marks a 3DO disc as having its own save.
        let fresh = crate::launch::tdo::library_save_files_for_tests(
            &folders, &config, &tdo_key, [0x11; 32], None,
        )
        .unwrap();
        write_slot(&fresh.save, b"nvram");
        assert!(!make_saves(&folders, &config).has(&tdo_job, &tdo_key));
        assert!(make_saves(&folders, &config).has(&md_job, &md_key));

        // An Exact slot counts only when Exact is selected.
        config
            .options
            .insert(top_session::TDO_EXECUTION_KEY.into(), "exact".into());
        let exact_files = crate::launch::tdo::library_save_files_for_tests(
            &folders, &config, &tdo_key, [0x11; 32], None,
        )
        .unwrap();
        write_slot(&exact_files.slots[0], b"exact state");
        assert!(make_saves(&folders, &config).has(&tdo_job, &tdo_key));
        config
            .options
            .insert(top_session::TDO_EXECUTION_KEY.into(), "play".into());
        assert!(make_saves(&folders, &config).has(&tdo_job, &tdo_key));

        // Legacy Play slots cannot populate Continue under Exact.
        let path = &fresh.slots[0];
        let legacy = path
            .parent()
            .unwrap()
            .join("tdo-play")
            .join(path.file_name().unwrap());
        write_slot(&legacy, b"play state");
        assert!(make_saves(&folders, &config).has(&tdo_job, &tdo_key));
        config
            .options
            .insert(top_session::TDO_EXECUTION_KEY.into(), "exact".into());
        fs::remove_file(&exact_files.slots[0]).unwrap();
        assert!(!make_saves(&folders, &config).has(&tdo_job, &tdo_key));
        assert!(make_saves(&folders, &config).has(&md_job, &md_key));
    }

    #[test]
    fn jaguar_payload_does_not_inherit_a_hash_from_another_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Fixture.j64");
        let mut bytes = vec![0; 512 + 1024 * 1024];
        bytes[0x600..0x604].fill(4);
        fs::write(&path, &bytes).unwrap();
        let mut job = Job {
            id: GameId(1),
            source: Source::file(path),
            family: None,
            neogeo_key: None,
            disc: None,
            media: Media::Read,
        };
        let mut cached = lookup(&job, None).unwrap();
        cached.normalize_md = true;
        cached.cartridge_layout = Some(CartridgeLayout::Sega);
        job.family = Some(Family::Jaguar);
        let identified = lookup(&job, Some(&cached)).unwrap();
        assert_ne!(identified.sha1, cached.sha1);
        assert_eq!(identified.sha1, digests(&bytes[512..]).sha1);
    }

    #[test]
    fn cached_library_rows_use_the_saved_hash_without_opening_media() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Fixture.md");
        fs::write(&path, crate::load_error::tests::synthetic_cartridge()).unwrap();
        let mut job = Job {
            id: GameId(1),
            source: Source::file(&path),
            family: Some(Family::MegaDrive),
            neogeo_key: None,
            disc: None,
            media: Media::Read,
        };
        let seeded = lookup(&job, None).unwrap();
        job.media = Media::Saved(Some(seeded.stamp));
        PAYLOAD_READS.set(0);
        assert!(lookup(&job, None).is_err());
        assert_eq!(PAYLOAD_READS.get(), 0);
        fs::remove_file(path).unwrap();
        assert_eq!(
            lookup(&job, Some(&seeded)).unwrap().save_key,
            seeded.save_key
        );
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn library_cancelled_hashes_merge_and_the_restart_hits_the_cache() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("Cache");
        let jobs = || {
            (0..4)
                .map(|id| Job {
                    id: GameId(id),
                    family: None,
                    neogeo_key: None,
                    disc: None,
                    media: Media::Read,
                    source: Source::file(temp.path().join(format!("{id}.bin"))),
                })
                .collect::<Vec<_>>()
        };
        for job in jobs() {
            fs::write(job.source.path, job.id.0.to_le_bytes()).unwrap();
        }
        let folders = Folders::legacy(temp.path().into());
        let config = Config::default();
        let stop = AtomicBool::new(false);
        let priority = Mutex::new(Vec::new());
        let mut seed = jobs();
        seed.drain(..3);
        run(seed, &priority, &stop, &cache, &folders, &config, |_, _| {
            true
        });

        let mut published = Vec::new();
        run(
            jobs(),
            &priority,
            &stop,
            &cache,
            &folders,
            &config,
            |id, _| {
                published.push(id);
                if published.len() == 2 {
                    stop.store(true, Ordering::Release);
                }
                true
            },
        );
        assert_eq!(published, [GameId(0), GameId(1)]);
        PAYLOAD_READS.set(0);
        stop.store(false, Ordering::Release);
        run(
            jobs(),
            &priority,
            &stop,
            &cache,
            &folders,
            &config,
            |_, _| true,
        );
        assert_eq!(
            PAYLOAD_READS.get(),
            1,
            "completed work and the old stamp are hits"
        );
    }

    #[test]
    fn library_hashes_that_could_not_be_moved_are_read_from_the_old_place() {
        let temp = tempfile::tempdir().unwrap();
        let machine = temp.path().join("machine");
        let game = temp.path().join("game.bin");
        fs::write(&game, "a game").unwrap();
        let before = Folders::legacy(temp.path().into());
        let now = before.clone().with_cache(Some(machine.clone()));
        for (folders, reads) in [(before, 1), (now, 0)] {
            PAYLOAD_READS.set(0);
            let job = Job {
                id: GameId(1),
                family: None,
                neogeo_key: None,
                disc: None,
                media: Media::Read,
                source: Source::file(&game),
            };
            run(
                vec![job],
                &Mutex::new(Vec::new()),
                &AtomicBool::new(false),
                &folders.cache(crate::folders::cache::HASHES),
                &folders,
                &Config::default(),
                |_, _| true,
            );
            assert_eq!(PAYLOAD_READS.get(), reads);
        }
        assert!(!machine.exists());
    }

    #[test]
    fn library_hashing_refuses_an_oversized_loose_file() {
        let temp = tempfile::tempdir().unwrap();
        let source = Source::file(temp.path().join("oversized.bin"));
        fs::File::create(&source.path)
            .unwrap()
            .set_len(64 << 20)
            .unwrap();
        let job = Job {
            id: GameId(1),
            source,
            family: None,
            neogeo_key: None,
            disc: None,
            media: Media::Read,
        };
        assert!(lookup(&job, None).is_err());
    }
}
