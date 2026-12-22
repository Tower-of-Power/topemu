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
use top_runtime::{config::Config, content::family_key};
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
    pub tdo: bool,
    /// A PC Engine CD row, identified by its program data.
    pub pce_cd: bool,
    pub jaguar_cd: bool,
    pub media: Media,
}

pub(super) enum Media {
    Read,
    // A row restored at startup can reuse its saved hash without opening media.
    Saved(Option<Stamp>),
}

/// A versioned on-disk index. Keys include the full source path and archive
/// member identity but store neither, so undecodable paths round-trip too.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
struct CachedHash {
    stamp: Stamp,
    normalize_md: bool,
    #[serde(default)]
    tdo: bool,
    #[serde(default)]
    pce_cd: bool,
    #[serde(default)]
    jaguar_cd: bool,
    crc32: u32,
    md5: [u8; 16],
    sha1: [u8; 20],
    save_key: String,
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
    let normalize_md = matches!(
        job.family,
        Some(
            Family::MegaDrive
                | Family::S32x
                | Family::Snes
                | Family::Nes
                | Family::PcEngine
                | Family::SuperGrafx
        )
    );
    let normalize_md = normalize_md || job.family == Some(Family::Jaguar);
    if let Some(prev) = prev.filter(|entry| {
        entry.stamp == stamp
            && entry.normalize_md == normalize_md
            && entry.tdo == job.tdo
            && entry.pce_cd == job.pce_cd
            && entry.jaguar_cd == job.jaguar_cd
            // CUE/ISO file stamps only cover the sheet file, not sibling binary tracks,
            // so `Media::Read` re-probes discs instead of reusing a single-file stamp.
            && (!(job.tdo || job.pce_cd || job.jaguar_cd) || matches!(job.media, Media::Saved(_)))
    }) {
        return Ok(prev.clone());
    }
    if matches!(job.media, Media::Saved(_)) {
        return Err(io::ErrorKind::NotFound.into());
    }
    if job.tdo {
        let (stream, stop) = disc.ok_or(io::ErrorKind::InvalidInput)?;
        let cancelled = || stop.load(Ordering::Acquire);
        let options = top_content::ImportOptions::cancelling(&cancelled);
        let probe = crate::launch::ngcd::probe(&job.source.path, &options, stream)
            .map_err(io::Error::other)?;
        if probe.evidence.identification
            != top_content::DiscIdentification::Identified(top_content::DiscFamily::Tdo)
            || Stamp::read(&job.source.path) != Some(stamp)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let sha1 = probe
            .disc
            .data_track_raw_sha1()
            .ok_or(io::ErrorKind::NotFound)?;
        return Ok(CachedHash {
            stamp,
            normalize_md: false,
            tdo: true,
            pce_cd: false,
            jaguar_cd: false,
            crc32: 0,
            md5: [0; 16],
            sha1,
            save_key: crate::launch::tdo::disc_key(&probe.disc),
        });
    }
    if job.pce_cd {
        let (stream, stop) = disc.ok_or(io::ErrorKind::InvalidInput)?;
        let cancelled = || stop.load(Ordering::Acquire);
        let options = top_content::ImportOptions::cancelling(&cancelled);
        let probe = crate::launch::ngcd::probe(&job.source.path, &options, stream)
            .map_err(io::Error::other)?;
        if probe.evidence.identification
            != top_content::DiscIdentification::Identified(top_content::DiscFamily::PceCd)
            || Stamp::read(&job.source.path) != Some(stamp)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let sha1 = probe.disc.pce_cd_sha1().map_err(io::Error::other)?;
        return Ok(CachedHash {
            stamp,
            normalize_md: false,
            tdo: false,
            pce_cd: true,
            jaguar_cd: false,
            crc32: 0,
            md5: [0; 16],
            sha1,
            save_key: crate::launch::pcecd::key_of(sha1),
        });
    }
    if job.jaguar_cd {
        let (stream, stop) = disc.ok_or(io::ErrorKind::InvalidInput)?;
        let cancelled = || stop.load(Ordering::Acquire);
        let options = top_content::ImportOptions::cancelling(&cancelled);
        let disc = top_content::stream_disc(&job.source.path, &options, stream)
            .map_err(io::Error::other)?;
        if Stamp::read(&job.source.path) != Some(stamp) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let sha1 = disc
            .manifest()
            .jaguar_cd_sha1
            .ok_or(io::ErrorKind::NotFound)?;
        return Ok(CachedHash {
            stamp,
            normalize_md: false,
            tdo: false,
            pce_cd: false,
            jaguar_cd: true,
            crc32: 0,
            md5: [0; 16],
            sha1,
            save_key: crate::launch::jag::disc_key(&disc),
        });
    }
    #[cfg(test)]
    PAYLOAD_READS.set(PAYLOAD_READS.get() + 1);
    let (bytes, _) = job.source.read_library_payload_bounded()?;
    let payload: Cow<'_, [u8]> = if matches!(job.family, Some(Family::MegaDrive | Family::S32x)) {
        Cow::Owned(
            top_session::Image::load(&bytes, top_session::Format::Auto)
                .map_err(|error| io::Error::other(format!("Invalid cartridge image: {error:?}")))?
                .into_bytes(),
        )
    } else if job.family == Some(Family::Jaguar) {
        Cow::Borrowed(top_runtime::launch::jag::Cartridge::normalized_bytes(
            &bytes,
        ))
    } else if job.family == Some(Family::Snes) {
        let opts = top_content::snes::SnesLoadOptions {
            file_name: job
                .source
                .game_path()
                .file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned),
            ..top_content::snes::SnesLoadOptions::default()
        };
        match top_content::snes::resolve_snes_desktop(&bytes, &opts) {
            Ok(resolved) => Cow::Owned(resolved.rom.into_vec()),
            Err(_) => Cow::Borrowed(&bytes),
        }
    } else if job.family.is_some_and(Family::is_pc_engine) {
        // Headerless CPU-order image; an ambiguous dump is hashed as stored.
        match top_content::pce::prepare_hucard(&bytes, top_content::pce::Options::default(), &[]) {
            Ok(prepared) => Cow::Owned(prepared.rom),
            Err(_) => Cow::Borrowed(&bytes),
        }
    } else if job.family == Some(Family::Nes) {
        match top_content::nes::resolve(
            &bytes,
            &top_content::nes::container::HardwareFields::default(),
        ) {
            Ok(resolved) => match resolved.media {
                top_content::nes::loader::Load::Cartridge(cart) => {
                    let mut raw = Vec::with_capacity(cart.chips.prg_len() + cart.chips.chr_len());
                    for chip in cart.chips.prg.iter().chain(&cart.chips.chr) {
                        raw.extend_from_slice(chip);
                    }
                    Cow::Owned(raw)
                }
                top_content::nes::loader::Load::Other(_) => Cow::Borrowed(&bytes),
            },
            Err(_) => Cow::Borrowed(&bytes),
        }
    } else {
        Cow::Borrowed(&bytes)
    };
    let CartridgeHashes { crc32, md5, sha1 } = digests(&payload);
    let save_key = crate::game_key(&bytes);
    if Some(stamp) != Stamp::read(&job.source.path) {
        return Err(io::Error::other("Cartridge changed while hashing"));
    }
    Ok(CachedHash {
        stamp,
        normalize_md,
        tdo: false,
        pce_cd: false,
        jaguar_cd: false,
        crc32,
        md5,
        sha1,
        save_key,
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
    lynx_saves: HashSet<String>,
    gba_battery: HashSet<String>,
    states: HashSet<(String, String)>,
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
            lynx_saves: lynx_durable_saves(&saves_dir),
            gba_battery: gba_battery_saves(&saves_dir),
            states: hashed_saves(&folders.path(DataFolder::States, config), ".state", '.'),
        }
    }

    fn has(&self, job: &Job, key: &str) -> bool {
        // Backup RAM belongs to the console, so only states are a disc's own.
        if job.pce_cd {
            return self.states.contains(&("pce".to_owned(), key.to_owned()));
        }
        match job.family {
            Some(
                family
                @ (Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000),
            ) => {
                let key = key.to_owned();
                let identity = (family_key(family).to_owned(), key.clone());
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
                self.lynx_saves.contains(key)
                    || self.states.contains(&("lynx".to_owned(), key.to_owned()))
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
            _ => self.folders.library_has_save(
                self.config,
                key,
                self.named.get(key).map(String::as_str),
            ),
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
    let previous: HashMap<String, CachedHash> = fs::read(&index)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut current = HashMap::with_capacity(jobs.len());
    let has_saved = jobs.iter().any(|job| matches!(job.media, Media::Saved(_)));
    let mut order: VecDeque<_> = jobs.iter().map(|job| job.id).collect();
    let mut pending: HashMap<_, _> = jobs.into_iter().map(|job| (job.id, job)).collect();
    let saves = Saves::read(folders, config);
    let disc = crate::launch::ngcd::stream_options(folders, config);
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
        if let Ok(result) = lookup_with(&job, previous.get(&key), Some((&disc, stop))) {
            let hashes = CartridgeHashes {
                crc32: result.crc32,
                md5: result.md5,
                sha1: result.sha1,
            };
            let local = LocalGame {
                hashes,
                has_saves: !job.tdo && saves.has(&job, &result.save_key),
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
            tdo: false,
            pce_cd: false,
            jaguar_cd: false,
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
    fn cached_library_rows_use_the_saved_hash_without_opening_media() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Fixture.md");
        fs::write(&path, crate::load_error::tests::synthetic_cartridge()).unwrap();
        let mut job = Job {
            id: GameId(1),
            source: Source::file(&path),
            family: Some(Family::MegaDrive),
            tdo: false,
            pce_cd: false,
            jaguar_cd: false,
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
                    tdo: false,
                    pce_cd: false,
                    jaguar_cd: false,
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
            tdo: false,
            pce_cd: false,
            jaguar_cd: false,
            media: Media::Read,
        };
        assert!(lookup(&job, None).is_err());
    }
}
