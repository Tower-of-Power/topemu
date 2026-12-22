// SPDX-License-Identifier: MPL-2.0
//! Published game database. All filesystem and HTTPS operations run on a desktop worker.
mod compat;
mod library;
pub(crate) use library::{cached_music_tracks, library_records};

use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Read},
    num::NonZeroU64,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use top_content::patch::{self, PatchError, PatchFormat};

const ROOT: &str = "https://tower-of-power.github.io/games/";
const TTL: Duration = Duration::from_secs(3600);
const INDEX_LIMIT: u64 = 32 << 20;
pub(crate) const IMAGE_LIMIT: u64 = 8 << 20;
pub(crate) const TDO: &str = "tdo";
pub(crate) const JAGUAR: &str = "jag";
pub(crate) const JAGUAR_CD: &str = "jagcd";
pub(crate) const PCE_CD: &str = "pcecd";

pub(crate) fn supports_rom_hacks(system: &str) -> bool {
    // The games schema only defines IPS, BPS and UPS for single ROM files.
    // Disc-image patching requires a disc patch format in that schema.
    !matches!(system, TDO | PCE_CD | JAGUAR_CD)
}

pub(crate) fn rom_sha1(bytes: &[u8]) -> String {
    format!("{:x}", sha1::Sha1::digest(bytes))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "The game database contains an invalid entry.",
    )
}

fn asset_url(url: &str) -> bool {
    url.strip_prefix(ROOT).is_some_and(|path| {
        !path.is_empty()
            && !path.contains('\\')
            && !path.split('/').any(|segment| matches!(segment, "." | ".."))
    }) && url.parse::<ureq::http::Uri>().is_ok()
}

pub(crate) fn cover_url(url: &str) -> bool {
    const THUMBNAILS: &str =
        "https://raw.githubusercontent.com/libretro-thumbnails/Atari_-_Jaguar/";
    const MUSEUM: &str = "https://atari-computermuseum.de/games/jagboxart/j";
    let name = url.strip_suffix(".png");
    if let Some(serial) = name.and_then(|name| name.strip_prefix(MUSEUM)) {
        return !serial.is_empty() && serial.bytes().all(|byte| byte.is_ascii_digit());
    }
    name.and_then(|name| name.strip_prefix(THUMBNAILS))
        .and_then(|path| path.split_once("/Named_Boxarts/"))
        .is_some_and(|(revision, title)| {
            hex(revision, 40)
                && !title.is_empty()
                && title
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"%_.-".contains(&byte))
                && url.parse::<ureq::http::Uri>().is_ok()
        })
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone)]
pub(crate) struct Transport {
    client: ureq::Agent,
    #[cfg(test)]
    origin: Option<String>,
}

impl Default for Transport {
    fn default() -> Self {
        Self::new(true, None)
    }
}

impl Transport {
    fn new(https_only: bool, timeout: Option<Duration>) -> Self {
        let config = ureq::Agent::config_builder()
            .https_only(https_only)
            .max_redirects(0)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(timeout)
            .timeout_per_read(Some(Duration::from_secs(15)))
            .build();
        Self {
            client: config.into(),
            #[cfg(test)]
            origin: None,
        }
    }

    pub(crate) fn pictures() -> Self {
        Self::new(true, Some(Duration::from_secs(30)))
    }

    #[cfg(test)]
    pub(crate) fn loopback(origin: String) -> Self {
        let mut transport = Self::new(false, Some(Duration::from_secs(5)));
        transport.origin = Some(origin);
        transport
    }

    pub(crate) fn download(&self, url: &str, limit: u64) -> io::Result<Vec<u8>> {
        if !asset_url(url) && !cover_url(url) {
            return Err(invalid());
        }
        #[cfg(test)]
        let address = self
            .origin
            .as_ref()
            .zip(url.strip_prefix(ROOT))
            .map(|(origin, path)| format!("{origin}/{path}"));
        #[cfg(test)]
        let url = address.as_deref().unwrap_or(url);
        let mut response = self.client.get(url).call().map_err(io::Error::other)?;
        if response.status() != 200 {
            return Err(io::Error::other("The game database request failed."));
        }
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(io::Error::other)
    }
}

#[derive(Clone)]
pub(crate) struct Cache {
    pub dir: PathBuf,
    pub online: Arc<AtomicBool>,
    transport: Transport,
    failures: Option<Arc<Mutex<HashMap<String, Instant>>>>,
    cancelled: Option<Arc<AtomicBool>>,
}

impl Cache {
    pub fn new(dir: PathBuf, online: Arc<AtomicBool>) -> Self {
        Self {
            dir,
            online,
            transport: Transport::default(),
            failures: None,
            cancelled: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_transport(mut self, transport: Transport) -> Self {
        self.transport = transport;
        self
    }

    pub fn for_library(mut self) -> Self {
        self.failures = Some(Arc::new(Mutex::new(HashMap::new())));
        self
    }

    pub fn cancellable(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancelled = Some(flag);
        self
    }

    pub fn offline(mut self) -> Self {
        self.online = Arc::new(AtomicBool::new(false));
        self
    }

    fn cancelled(&self) -> bool {
        self.cancelled
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    /// Validate before replacing a good cache entry. Stale data remains usable offline.
    pub fn get<T>(
        &self,
        url: &str,
        limit: u64,
        validate: impl Fn(&[u8]) -> io::Result<T>,
    ) -> io::Result<T> {
        self.get_with(url, limit, validate, || self.transport.download(url, limit))
    }

    fn get_with<T>(
        &self,
        url: &str,
        limit: u64,
        validate: impl Fn(&[u8]) -> io::Result<T>,
        fetch: impl FnOnce() -> io::Result<Vec<u8>>,
    ) -> io::Result<T> {
        if !asset_url(url) {
            return Err(invalid());
        }
        if self.cancelled() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let path = self.dir.join(format!("{:x}", Sha256::digest(url)));
        let metadata = fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() <= limit);
        let fresh = metadata
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < TTL);
        let online = self.online.load(Ordering::Acquire);
        let cached = || {
            if metadata.is_none() {
                return Err(io::Error::other(
                    "The online game database is off. Turn it on in Settings › Library to look for ROM hacks.",
                ));
            }
            let mut bytes = Vec::new();
            fs::File::open(&path)?
                .take(limit.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Err(invalid());
            }
            validate(&bytes)
        };
        if !online {
            return cached();
        }
        if fresh && let Ok(data) = cached() {
            return Ok(data);
        }
        if self
            .failures
            .as_ref()
            .and_then(|failed| failed.lock().ok()?.get(url).copied())
            .is_some_and(|last| last.elapsed() < TTL)
        {
            return cached();
        }
        match fetch().and_then(|bytes| Ok((validate(&bytes)?, bytes))) {
            Ok((data, bytes)) if !self.cancelled() => {
                if fs::create_dir_all(&self.dir).is_ok() {
                    let _ = top_runtime::atomic_replace(&path, &bytes);
                }
                Ok(data)
            }
            Ok(_) => Err(io::Error::from(io::ErrorKind::Interrupted)),
            Err(error) => {
                if let Some(failed) = &self.failures
                    && let Ok(mut failed) = failed.lock()
                {
                    failed.insert(url.to_owned(), Instant::now());
                }
                cached().or(Err(error))
            }
        }
    }
}

#[derive(Deserialize)]
struct Index<T> {
    schema_version: u32,
    system: String,
    games: BTreeMap<String, T>,
}

fn index<T: DeserializeOwned>(bytes: &[u8], system: &str) -> io::Result<BTreeMap<String, T>> {
    let index: Index<T> = serde_json::from_slice(bytes)?;
    if index.schema_version != 1 || index.system != system {
        return Err(invalid());
    }
    Ok(index.games)
}

#[derive(Deserialize)]
struct Entry {
    data: Hack,
    #[serde(rename = "url")]
    _url: String,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Hack {
    #[serde(skip)]
    pub base_title: Option<String>,
    schema_version: u32,
    pub(crate) id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    permission: String,
    game_issue: NonZeroU64,
    issue_number: NonZeroU64,
    issue_url: String,
    pub screenshots: Vec<String>,
    pub patch: Patch,
    pub base: Dump,
    pub result: Dump,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Dump {
    pub sha1: String,
    pub crc32: String,
    md5: String,
    pub size_bytes: NonZeroU64,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Patch {
    pub file: String,
    format: Format,
    sha1: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    Ips,
    Bps,
    Ups,
}

impl Dump {
    fn valid(&self) -> bool {
        hex(&self.sha1, 40) && hex(&self.crc32, 8) && hex(&self.md5, 32)
    }
}

impl Hack {
    fn valid(&self, key: &str) -> bool {
        self.schema_version == 1
            && self.base.sha1 == key
            && self.base.valid()
            && self.result.valid()
            && self
                .id
                .starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && [
                &self.name,
                &self.author,
                &self.version,
                &self.description,
                &self.permission,
            ]
            .into_iter()
            .all(|s| (1..=4096).contains(&s.chars().count()))
            && self.issue_url
                == format!(
                    "https://github.com/Tower-of-Power/games/issues/{}",
                    self.issue_number
                )
            && hex(&self.patch.sha1, 40)
            && asset_url(&self.patch.file)
            && self.screenshots.len() <= 5
            && self.screenshots.iter().all(|s| asset_url(s))
            && self.screenshots.iter().collect::<HashSet<_>>().len() == self.screenshots.len()
    }

    pub fn apply(&self, base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
        let digest = |s: &str| {
            let mut bytes = [0; 20];
            for (i, b) in bytes.iter_mut().enumerate() {
                *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).expect("validated SHA-1");
            }
            bytes
        };
        let format = match self.patch.format {
            Format::Ips => PatchFormat::Ips,
            Format::Bps => PatchFormat::Bps,
            Format::Ups => PatchFormat::Ups,
        };
        let result = patch::apply_verified(
            base,
            patch,
            digest(&self.patch.sha1),
            digest(&self.base.sha1),
            digest(&self.result.sha1),
        )?;
        if patch::detect(patch) != Some(format) {
            return Err(PatchError::WrongMagic);
        }
        Ok(result)
    }
}

fn hacks(bytes: &[u8], system: &str) -> io::Result<Vec<Hack>> {
    let mut hacks = Vec::new();
    for (key, entries) in index::<Vec<Entry>>(bytes, system)? {
        if !hex(&key, 40) {
            return Err(invalid());
        }
        for entry in entries {
            if !entry.data.valid(&key) {
                return Err(invalid());
            }
            hacks.push(entry.data);
        }
    }
    Ok(hacks)
}

pub(crate) fn lookup(cache: &Cache, system: &str, sha1: &str) -> io::Result<Vec<Hack>> {
    if !supports_rom_hacks(system) {
        return Ok(Vec::new());
    }
    let compat = cache.get(&format!("{ROOT}compat/{system}.json"), INDEX_LIMIT, |b| {
        compat::parse(b, system)
    })?;
    let mut entries = cache.get(
        &format!("{ROOT}index/hacks/{system}.json"),
        INDEX_LIMIT,
        |b| hacks(b, system),
    )?;
    if let Some(game) = compat.get(sha1) {
        entries.retain(|h| h.game_issue == game.issue_number);
    } else {
        let families: HashSet<_> = entries
            .iter()
            .filter(|h| h.base.sha1 == sha1)
            .map(|h| h.game_issue)
            .collect();
        entries.retain(|h| families.contains(&h.game_issue));
    }
    for hack in &mut entries {
        hack.base_title = compat.get(&hack.base.sha1).map(|g| g.title.clone());
    }
    entries.sort_by(|a, b| {
        (a.base.sha1 != sha1, &a.name, &a.id).cmp(&(b.base.sha1 != sha1, &b.name, &b.id))
    });
    Ok(entries)
}

#[cfg(test)]
pub(crate) mod tests;
