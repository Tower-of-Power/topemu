// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use top_ui::game_list::{MediaGame, MediaKey};

use super::PICTURE_LIMIT;

// Version 3: title screens and screenshots shrink nearest-neighbour (UX-C0).
const THUMBNAIL_VERSION: u8 = 3;
const INDEX_INTERVAL: Duration = Duration::from_secs(60);

type Manifest = BTreeMap<String, File>;

#[derive(Clone, Deserialize, Serialize)]
struct File {
    length: u64,
    sha256: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    derived: Option<Derived>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Derived {
    original: String,
    version: u8,
}

impl File {
    fn name(&self, slot: &str) -> String {
        format!("{slot}.{}.png", self.sha256)
    }

    fn from_bytes(bytes: &[u8], key: &MediaKey, original: Option<&str>) -> Self {
        Self {
            length: bytes.len() as u64,
            sha256: digest(bytes),
            url: key.source.url.clone(),
            derived: original.map(|original| Derived {
                original: original.to_owned(),
                version: THUMBNAIL_VERSION,
            }),
        }
    }

    fn matches(&self, original: &Self) -> bool {
        self.derived.as_ref().is_some_and(|derived| {
            derived.version == THUMBNAIL_VERSION && derived.original == original.sha256
        })
    }
}

/// Exactly one worker owns the manifests and their immutable payload files.
pub(super) struct Disk {
    pub root: PathBuf,
    manifests: HashMap<String, Manifest>,
    shown: BTreeMap<String, u64>,
    pinned: HashSet<String>,
    total: u64,
    budget: u64,
    trim: bool,
    full: bool,
    last_index: Instant,
    index_dirty: bool,
}

impl Disk {
    pub fn open(root: PathBuf, budget: u64) -> Self {
        let _ = fs::remove_dir_all(root.join(".tmp"));
        let mut disk = Self {
            shown: read_json(&root.join("index.json")).unwrap_or_default(),
            root,
            manifests: HashMap::new(),
            pinned: HashSet::new(),
            total: 0,
            budget,
            trim: false,
            full: false,
            last_index: Instant::now(),
            index_dirty: false,
        };
        for system in dirs(&disk.root).filter(|system| valid_system(system)) {
            for sha1 in dirs(&disk.root.join(&system)).filter(|name| hex(name, 40)) {
                let key = format!("{system}/{sha1}");
                if let Some(manifest) = reconcile(&disk.root.join(&key)) {
                    disk.total += bytes(&manifest);
                    disk.manifests.insert(key, manifest);
                }
            }
        }
        let count = disk.shown.len();
        disk.shown.retain(|key, _| disk.manifests.contains_key(key));
        disk.index_dirty = disk.shown.len() != count;
        disk.trim = disk.total > target(budget);
        disk
    }

    pub fn clear(&mut self) {
        if removed(fs::remove_dir_all(&self.root)) {
            self.manifests.clear();
            self.shown.clear();
            self.total = 0;
            self.full = false;
            self.trim = false;
            self.index_dirty = false;
        }
    }

    pub fn status(&self) -> (u64, bool) {
        (
            self.total,
            self.full || (self.total > 0 && self.total >= target(self.budget)),
        )
    }

    pub fn update(&mut self, games: &[MediaGame], budget: u64) {
        let pinned = games.iter().map(|game| game_dir(*game)).collect();
        if self.pinned != pinned {
            self.pinned = pinned;
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            let stamp = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
            for game in &self.pinned {
                if self.manifests.contains_key(game) {
                    self.shown.insert(game.clone(), stamp);
                    self.index_dirty = true;
                }
            }
            self.full = false;
        }
        if budget < self.budget {
            self.trim = self.total > target(budget);
            self.full = false;
        } else if budget > self.budget {
            self.trim = false;
            self.full = false;
        }
        self.budget = budget;
        if self.trim {
            self.evict(self.total.saturating_sub(target(budget)), None);
            self.trim = self.total > target(budget);
        }
        self.flush_index(false);
    }

    pub fn flush_index(&mut self, closing: bool) {
        if !self.index_dirty || (!closing && self.last_index.elapsed() < INDEX_INTERVAL) {
            return;
        }
        self.last_index = Instant::now();
        if write_json(&self.root.join("index.json"), &self.shown).is_ok() {
            self.index_dirty = false;
        }
    }

    pub fn original(&mut self, key: &MediaKey) -> io::Result<Option<Vec<u8>>> {
        let game = game_dir(key.game);
        let slot = key.slot.file_stem();
        let Some(file) = self.current(&game, &slot, key).cloned() else {
            return Ok(None);
        };
        self.read(&game, &slot, &file).map(Some)
    }

    pub fn thumbnail(&mut self, key: &MediaKey) -> io::Result<Option<Vec<u8>>> {
        let game = game_dir(key.game);
        let slot = key.slot.file_stem();
        let thumbnail = variant(key);
        let Some(original) = self.current(&game, &slot, key) else {
            return Ok(None);
        };
        let Some(file) = self.manifests[&game]
            .get(&thumbnail)
            .filter(|file| file.matches(original))
            .cloned()
        else {
            return Ok(None);
        };
        self.read(&game, &thumbnail, &file).map(Some)
    }

    fn current(&self, game: &str, slot: &str, key: &MediaKey) -> Option<&File> {
        self.manifests.get(game)?.get(slot).filter(|file| {
            key.source.sha256.as_ref().map_or_else(
                || file.url == key.source.url,
                |sha256| file.sha256 == *sha256,
            )
        })
    }

    fn read(&mut self, game: &str, slot: &str, file: &File) -> io::Result<Vec<u8>> {
        let read = || {
            let path = self.root.join(game).join(file.name(slot));
            let mut data = Vec::new();
            fs::File::open(path)?
                .take(PICTURE_LIMIT + 1)
                .read_to_end(&mut data)?;
            if data.len() as u64 != file.length || digest(&data) != file.sha256 {
                return Err(io::Error::other("Cached picture changed."));
            }
            Ok(data)
        };
        read().inspect_err(|_| self.remove(game, slot))
    }

    pub fn bad_decode(&mut self, key: &MediaKey, is_thumbnail: bool) {
        let slot = if is_thumbnail {
            variant(key)
        } else {
            key.slot.file_stem()
        };
        self.remove(&game_dir(key.game), &slot);
    }

    fn remove(&mut self, game: &str, slot: &str) {
        let Some(mut manifest) = self.manifests.get(game).cloned() else {
            return;
        };
        manifest.remove(slot);
        retain_current_thumbnails(&mut manifest);
        if self.commit_manifest(game, manifest).is_err() {
            // The bad file will be rejected again on the next read.
            self.full = true;
        }
    }

    pub fn store_original(&mut self, key: &MediaKey, data: &[u8]) -> bool {
        self.store(key, &key.slot.file_stem(), data, None)
    }

    pub fn store_thumbnail(&mut self, key: &MediaKey, data: &[u8], sha256: &str) {
        let game = game_dir(key.game);
        if self
            .current(&game, &key.slot.file_stem(), key)
            .is_some_and(|file| file.sha256 == sha256)
        {
            self.store(key, &variant(key), data, Some(sha256));
        }
    }

    fn store(&mut self, key: &MediaKey, slot: &str, data: &[u8], original: Option<&str>) -> bool {
        let game = game_dir(key.game);
        let file = File::from_bytes(data, key, original);
        let mut manifest = self.manifests.get(&game).cloned().unwrap_or_default();
        manifest.insert(slot.to_owned(), file.clone());
        retain_current_thumbnails(&mut manifest);
        let old_bytes = self.manifests.get(&game).map_or(0, bytes);
        let replacement_bytes = bytes(&manifest);
        let limit = target(self.budget);
        if replacement_bytes > limit {
            self.full = true;
            return false;
        }
        let projected = self.total - old_bytes + replacement_bytes;
        if projected > limit {
            self.evict(projected - limit, Some(&game));
        }
        if self.total - old_bytes + replacement_bytes > limit {
            self.full = true;
            return false;
        }
        let directory = self.root.join(&game);
        let staging = self.root.join(".tmp");
        let staged = staging.join("picture");
        let result = (|| {
            fs::create_dir_all(&staging)?;
            fs::create_dir_all(&directory)?;
            top_runtime::atomic_replace(&staged, data)?;
            let dest = directory.join(file.name(slot));
            if dest.exists() {
                fs::remove_file(&staged)?;
            } else {
                fs::rename(&staged, dest)?;
            }
            self.commit_manifest(&game, manifest)
        })();
        if result.is_err() {
            self.full = true;
        } else if self.pinned.contains(&game) {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            self.shown
                .insert(game, u64::try_from(stamp).unwrap_or(u64::MAX));
            self.index_dirty = true;
        }
        result.is_ok()
    }

    fn commit_manifest(&mut self, game: &str, manifest: Manifest) -> io::Result<()> {
        let directory = self.root.join(game);
        write_json(&directory.join("manifest.json"), &manifest)?;
        self.total += bytes(&manifest);
        if let Some(old) = self.manifests.insert(game.to_owned(), manifest) {
            self.total -= bytes(&old);
            for (slot, file) in &old {
                if self.manifests[game]
                    .get(slot)
                    .is_none_or(|current| current.sha256 != file.sha256)
                {
                    let _ = fs::remove_file(directory.join(file.name(slot)));
                }
            }
        }
        Ok(())
    }

    fn evict(&mut self, mut need: u64, writing: Option<&str>) {
        let mut candidates: Vec<_> = self
            .manifests
            .keys()
            .filter(|key| !self.pinned.contains(*key) && writing != Some(key.as_str()))
            .cloned()
            .collect();
        candidates.sort_unstable_by(|a, b| {
            (self.shown.get(a).copied().unwrap_or(0), a)
                .cmp(&(self.shown.get(b).copied().unwrap_or(0), b))
        });
        for game in candidates {
            if need == 0 {
                break;
            }
            if removed(fs::remove_dir_all(self.root.join(&game))) {
                let freed = self
                    .manifests
                    .remove(&game)
                    .map_or(0, |manifest| bytes(&manifest));
                self.total -= freed;
                need = need.saturating_sub(freed);
                self.shown.remove(&game);
                self.index_dirty = true;
            }
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.flush_index(true);
    }
}

fn target(budget: u64) -> u64 {
    budget * 9 / 10
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn game_dir(game: MediaGame) -> String {
    use std::fmt::Write as _;
    let mut name = format!("{}/", game.system);
    for byte in game.sha1 {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

fn variant(key: &MediaKey) -> String {
    format!("{}.{}", key.slot.file_stem(), key.height)
}

fn bytes(manifest: &Manifest) -> u64 {
    manifest.values().map(|file| file.length).sum()
}

fn retain_current_thumbnails(manifest: &mut Manifest) {
    let stale: Vec<_> = manifest
        .iter()
        .filter_map(|(slot, file)| {
            let (original, _) = slot.split_once('.')?;
            manifest
                .get(original)
                .is_none_or(|original| !file.matches(original))
                .then(|| slot.clone())
        })
        .collect();
    for slot in stale {
        manifest.remove(&slot);
    }
}

fn reconcile(directory: &Path) -> Option<Manifest> {
    let path = directory.join("manifest.json");
    let Some(mut manifest) = read_json::<Manifest>(&path) else {
        let _ = fs::remove_dir_all(directory);
        return None;
    };
    let before = manifest.len();
    manifest.retain(|slot, file| {
        valid_slot(slot)
            && hex(&file.sha256, 64)
            && file.length <= PICTURE_LIMIT
            && fs::symlink_metadata(directory.join(file.name(slot)))
                .is_ok_and(|meta| meta.is_file() && meta.len() == file.length)
    });
    retain_current_thumbnails(&mut manifest);
    if before != manifest.len() {
        let _ = write_json(&path, &manifest);
    }
    let keep: HashSet<_> = manifest
        .iter()
        .map(|(slot, file)| file.name(slot))
        .collect();
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name != "manifest.json" && name.to_str().is_none_or(|name| !keep.contains(name)) {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let _ = fs::remove_dir_all(entry.path());
            } else {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Some(manifest)
}

fn valid_slot(slot: &str) -> bool {
    let (original, height) = slot
        .split_once('.')
        .map_or((slot, None), |(original, height)| (original, Some(height)));
    matches!(
        original,
        "front" | "back" | "title" | "shot-1" | "shot-2" | "shot-3" | "shot-4" | "shot-5"
    ) && height.is_none_or(|height| {
        height
            .parse::<u16>()
            .is_ok_and(|height| (1..=1800).contains(&height))
    })
}

fn valid_system(system: &str) -> bool {
    matches!(system, "md" | "32x" | "sms" | "gg" | "sg1000")
}

fn hex(name: &str, length: usize) -> bool {
    name.len() == length && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn dirs(path: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry
                .file_type()
                .ok()?
                .is_dir()
                .then(|| entry.file_name().into_string().ok())
                .flatten()
        })
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(16 << 20)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    top_runtime::atomic_replace(path, &serde_json::to_vec(data)?)
}

fn removed(result: io::Result<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_ui::game_list::{MediaEffect, MediaFile, MediaSlot};

    fn key(id: u8, height: u16) -> MediaKey {
        MediaKey {
            game: MediaGame {
                system: "md",
                sha1: [id; 20],
            },
            slot: MediaSlot::Front,
            source: MediaFile {
                url: format!("https://tower-of-power.github.io/games/{id}.png"),
                sha256: None,
            },
            height,
            effect: MediaEffect::Plain,
        }
    }

    #[test]
    fn library_media_cache_evicts_oldest_unpinned_to_the_low_water_mark() {
        let temp = tempfile::tempdir().unwrap();
        let mut disk = Disk::open(temp.path().join("media"), 100);
        for id in 1..=4 {
            let key = key(id, 0);
            assert!(disk.store_original(&key, &[id; 20]));
            disk.shown.insert(game_dir(key.game), u64::from(id));
        }
        let pinned = [key(1, 0).game, key(4, 0).game];
        disk.update(&pinned, 100);
        assert!(disk.store_original(&key(5, 0), &[5; 25]));
        assert!(disk.original(&key(2, 0)).unwrap().is_none());
        assert_eq!(disk.status(), (85, false));
        // With only pinned games left, a picture can still be displayed by
        // the worker even when there is no way to admit it to the disk.
        disk.update(&pinned, 70);
        assert_eq!(disk.status().0, 60);
        assert!(disk.original(&key(5, 0)).unwrap().is_none());
        assert!(disk.original(&key(3, 0)).unwrap().is_some());
        let all: Vec<_> = (1..=5).map(|id| key(id, 0).game).collect();
        disk.update(&all, 44);
        assert!(!disk.store_original(&key(6, 0), &[6; 25]));
        assert!(disk.status().1);
        assert!(disk.original(&key(6, 0)).unwrap().is_none());
        disk.update(&[], 44);
        assert!(disk.status().0 <= target(44));
    }

    #[test]
    fn library_media_admission_preserves_the_ten_percent_headroom() {
        let temp = tempfile::tempdir().unwrap();
        let mut disk = Disk::open(temp.path().join("media"), 100);
        assert!(!disk.store_original(&key(1, 0), &[1; 91]));
        assert_eq!(disk.status(), (0, true));
        assert!(disk.store_original(&key(1, 0), &[1; 90]));
        assert_eq!(disk.status().0, 90);
    }

    #[test]
    fn library_media_recovers_orphans_stale_thumbnails_and_lost_index() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("media");
        let game = key(1, 0);
        let thumb = key(1, 64);
        let game_dir = root.join(game_dir(game.game));
        let manifest = game_dir.join("manifest.json");
        let mut disk = Disk::open(root.clone(), 1000);
        disk.update(&[game.game], 1000);
        assert!(disk.store_original(&game, b"committed old"));
        disk.store_thumbnail(&thumb, b"thumb", &digest(b"committed old"));
        disk.flush_index(true);
        assert!(root.join("index.json").exists());
        drop(disk);

        let mut contents: Manifest = read_json(&manifest).unwrap();
        contents
            .get_mut("front.64")
            .unwrap()
            .derived
            .as_mut()
            .unwrap()
            .version = 0;
        write_json(&manifest, &contents).unwrap();
        // An interrupted replacement is in place but is absent from the manifest.
        let replacement = game_dir.join(format!("front.{}.png", digest(b"new")));
        fs::write(&replacement, b"new").unwrap();
        fs::write(root.join(".tmp/partial"), b"partial").unwrap();
        fs::remove_file(root.join("index.json")).unwrap();

        let mut disk = Disk::open(root.clone(), 1000);
        assert!(!replacement.exists() && !root.join(".tmp").exists());
        assert_eq!(disk.status(), (13, false));
        assert_eq!(
            disk.original(&game).unwrap().as_deref(),
            Some(&b"committed old"[..])
        );
        assert!(disk.thumbnail(&thumb).unwrap().is_none());
        let file = game_dir.join(contents["front"].name("front"));
        fs::write(&file, b"bad same size").unwrap();
        assert!(disk.original(&game).is_err());
        assert_eq!(disk.status(), (0, false));
        assert!(!file.exists());
    }

    #[test]
    fn library_media_keeps_box_back_pictures_and_their_thumbnails() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("media");
        let back = MediaKey {
            slot: MediaSlot::BoxBack,
            ..key(7, 0)
        };
        let thumb = MediaKey {
            height: 64,
            ..back.clone()
        };
        let mut disk = Disk::open(root.clone(), 1000);
        assert!(disk.store_original(&back, b"box back"));
        disk.store_thumbnail(&thumb, b"thumb", &digest(b"box back"));
        drop(disk);
        assert!(valid_slot("back") && valid_slot("back.64"));
        let mut disk = Disk::open(root, 1000);
        assert_eq!(
            disk.original(&back).unwrap().as_deref(),
            Some(&b"box back"[..])
        );
        assert_eq!(
            disk.thumbnail(&thumb).unwrap().as_deref(),
            Some(&b"thumb"[..])
        );
    }
}
