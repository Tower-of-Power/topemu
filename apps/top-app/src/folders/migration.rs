// SPDX-License-Identifier: MPL-2.0
use super::{
    Config, DataFolder, Deserialize, File, Folders, NamedTempFile, Path, PathBuf, Serialize, fs,
    io, read_toml, write_toml,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::AtomicBool;
use top_content::Source;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug)]
pub(crate) struct GameFiles {
    pub save: PathBuf,
    pub slots: [PathBuf; 10],
    pub notice: Option<GameNotice>,
}

#[derive(Clone, Debug)]
pub(crate) struct GameNotice {
    retained: Option<String>,
    preload: Option<String>,
}

impl From<String> for GameNotice {
    fn from(message: String) -> Self {
        Self {
            retained: Some(message),
            preload: None,
        }
    }
}

impl GameFiles {
    /// A fallback can reuse migration paths across launches. A preload warning
    /// belongs only to the current launch, even when those paths are reused.
    pub(crate) fn set_preload_notice(&mut self, preload: Option<String>) {
        let retained = self.notice.take().and_then(|notice| notice.retained);
        self.notice =
            (retained.is_some() || preload.is_some()).then_some(GameNotice { retained, preload });
    }

    pub(crate) fn take_launch_notices(&mut self) -> Vec<String> {
        let Some(notice) = self.notice.take() else {
            return Vec::new();
        };
        self.notice = notice.retained.clone().map(Into::into);
        notice.retained.into_iter().chain(notice.preload).collect()
    }

    fn old(dir: &Path) -> Self {
        Self {
            save: dir.join("save.ram"),
            slots: std::array::from_fn(|i| dir.join(format!("slot-{}.topstate", i + 1))),
            notice: None,
        }
    }

    fn named(folders: &Folders, config: &Config, name: &str) -> Self {
        let saves = folders.path(DataFolder::Saves, config);
        let states = folders.path(DataFolder::States, config);
        Self {
            save: saves.join(format!("{name}.sav")),
            slots: Self::numbered_slots(&states, name),
            notice: None,
        }
    }

    pub(crate) fn numbered_slots(states: &Path, name: &str) -> [PathBuf; 10] {
        std::array::from_fn(|i| states.join(format!("{name}.slot{}.state", i + 1)))
    }

    /// A family can supply a stable profile tag to place its checkpoints
    /// under a distinct directory. The content key survives title changes.
    pub(crate) fn profile_slots(
        states: &Path,
        key: &str,
        tag: &'static str,
    ) -> io::Result<[PathBuf; 10]> {
        if Path::new(key).file_name() != Some(std::ffi::OsStr::new(key)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid game identity",
            ));
        }
        Ok(Self::numbered_slots(&states.join(tag), key))
    }

    pub(crate) fn with_slot_profile(
        mut self,
        states: &Path,
        key: &str,
        tag: Option<&'static str>,
    ) -> io::Result<Self> {
        if let Some(tag) = tag {
            self.slots = Self::profile_slots(states, key, tag)?;
        }
        Ok(self)
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.save).chain(&self.slots)
    }

    fn prefer_newer(mut self, dest: &Self) -> io::Result<Self> {
        // A pre-existing newer destination may already hold real progress.
        // Leave that file authoritative even when another slot failed.
        for (source, target) in std::iter::once(&mut self.save)
            .chain(&mut self.slots)
            .zip(dest.paths())
        {
            let modified = |path: &Path| match fs::metadata(path) {
                Ok(meta) if meta.is_file() => meta.modified().map(Some),
                Ok(_) => Ok(None),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            };
            let target_time = modified(target)?;
            if target_time.is_some() && target_time >= modified(source)? {
                source.clone_from(target);
            }
        }
        Ok(self)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    name: String,
    #[serde(default)]
    unidentified: bool,
    #[serde(default)]
    ready: bool,
    /// When a previously unidentified game becomes known, copy from its
    /// hash-named backup. A crash can resume that copy.
    #[serde(default)]
    previous_name: Option<String>,
}

impl Record {
    fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.name.as_str()).chain(self.previous_name.as_deref())
    }

    fn active(&self, retry: bool, title: Option<&str>) -> bool {
        self.ready && !retry && (!self.unidentified || title.is_none())
    }
}

type Index = BTreeMap<String, Record>;

/// Configuration directories can be revisited after either copy acquired
/// more games. Keep both sets of identities or reject an ambiguous merge.
pub(super) fn merge_names(from: &Path, to: &Path, shared_data: bool) -> io::Result<()> {
    let source: Index = read_toml(&from.join("game-names.toml"))?;
    if source.is_empty() {
        return Ok(());
    }
    let lock = index_lock(to)?;
    let path = to.join("game-names.toml");
    let mut target: Index = read_toml(&path)?;
    for (key, record) in source {
        // A destination installation owns its journal, including unfinished
        // renames and hash-named saves. Never replace an existing record.
        if let Some(existing) = target.get(&key) {
            if shared_data
                && (existing.name != record.name || existing.previous_name != record.previous_name)
            {
                return Err(io::Error::other(
                    "The selected configuration assigns different names to the same save folder.",
                ));
            }
            continue;
        }
        let incoming: Vec<_> = record.names().map(name_key).collect();
        if target
            .values()
            .any(|entry| entry.names().any(|name| incoming.contains(&name_key(name))))
        {
            return Err(io::Error::other(format!(
                "Game names in {} conflict with this configuration.",
                to.display()
            )));
        }
        target.insert(key, record);
    }
    write_toml(&path, &target)?;
    drop(lock);
    Ok(())
}

fn index_lock(directory: &Path) -> io::Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("game-names.lock"))?;
    file.lock()?;
    Ok(file)
}

pub(crate) fn safe_stem(title: &str) -> String {
    let mut name = String::new();
    for c in title.chars() {
        if name.len() + c.len_utf8() > 150 {
            break;
        }
        name.push(if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
            '_'
        } else {
            c
        });
    }
    let mut name = name.trim().trim_end_matches(['.', ' ']).to_owned();
    if name.is_empty() {
        name.push_str("Game");
    }
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(device.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        || ["COM", "LPT"].iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|s| {
                matches!(
                    s,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    {
        name.insert(0, '_');
    }
    name
}

fn name_key(name: &str) -> String {
    name.nfkc().flat_map(char::to_uppercase).collect()
}

pub(crate) fn hash_source(source: &Source) -> io::Result<String> {
    if source.member.is_some() {
        let (bytes, _) = crate::launch::read(source)?;
        return Ok(crate::game_key(&bytes));
    }
    let mut file = File::open(&source.path)?;
    let mut sha = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(format!("{:x}", sha.finalize()));
        }
        sha.update(&buffer[..n]);
    }
}

fn valid_key(key: &str) -> bool {
    let key = top_runtime::content_key::jag_disc_digits(key).unwrap_or(key);
    key.len() == 64
        && key
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Folders {
    /// Read the save-name journal without allocating names or migrating files.
    pub(crate) fn library_save_names(
        &self,
        config: &Config,
    ) -> std::collections::HashMap<String, String> {
        if self.legacy_only {
            return std::collections::HashMap::new();
        }
        let index: Index = read_toml(
            &self
                .path(DataFolder::Config, config)
                .join("game-names.toml"),
        )
        .unwrap_or_default();
        index
            .into_iter()
            .filter_map(|(key, entry)| valid_name(&entry.name).then_some((key, entry.name)))
            .collect()
    }

    pub(crate) fn library_has_save(&self, config: &Config, key: &str, name: Option<&str>) -> bool {
        if !valid_key(key) {
            return false;
        }
        if name.is_some_and(|name| {
            GameFiles::named(self, config, name)
                .paths()
                .any(|path| path.is_file())
        }) {
            return true;
        }
        GameFiles::old(&self.legacy.join("games").join(key))
            .paths()
            .any(|path| path.is_file())
    }

    /// Alternate schedules share durable media but must never discover
    /// checkpoints in the legacy or named Exact slot directories.
    pub(crate) fn library_has_battery(
        &self,
        config: &Config,
        key: &str,
        name: Option<&str>,
    ) -> bool {
        valid_key(key)
            && (name.is_some_and(|name| GameFiles::named(self, config, name).save.is_file())
                || GameFiles::old(&self.legacy.join("games").join(key))
                    .save
                    .is_file())
    }

    pub(crate) fn library_save_files(&self, config: &Config, key: &str) -> Option<GameFiles> {
        if !valid_key(key) {
            return None;
        }
        let legacy = GameFiles::old(&self.legacy.join("games").join(key));
        if let Some(name) = self.library_save_names(config).get(key) {
            let named = GameFiles::named(self, config, name);
            return Some(legacy.clone().prefer_newer(&named).unwrap_or(named));
        }
        Some(legacy)
    }

    pub fn name_preferences(&self, config: &mut top_runtime::config::ConfigFile) -> io::Result<()> {
        if self.legacy_only {
            return Ok(());
        }
        let directory = self.path(DataFolder::Config, &config.settings);
        let index: Index = read_toml(&directory.join("game-names.toml"))?;
        for (key, entry) in index {
            config.name_game(&key, &entry.name)?;
        }
        Ok(())
    }

    pub fn game(&self, config: &Config, key: &str, title: Option<&str>) -> io::Result<GameFiles> {
        self.game_with_retry(config, key, title, false)
    }

    fn game_with_retry(
        &self,
        config: &Config,
        key: &str,
        title: Option<&str>,
        retry: bool,
    ) -> io::Result<GameFiles> {
        if !valid_key(key) {
            return Err(io::Error::other("Invalid game identity"));
        }
        let old_dir = self.legacy.join("games").join(key);
        let old = GameFiles::old(&old_dir);
        if self.legacy_only {
            return Ok(old);
        }
        let dir = self.path(DataFolder::Config, config);
        // A completed migration needs only read access to Config. Do not
        // fall back to a stale legacy save if the index lock is unwritable.
        let retry = retry || !super::regular_file_exists(&dir.join("layout-v1"))?;
        let index: Index = read_toml(&dir.join("game-names.toml"))?;
        if let Some(record) = index.get(key)
            && record.active(retry, title)
        {
            if !valid_name(&record.name) {
                return Err(io::Error::other("Invalid game filename"));
            }
            return Ok(GameFiles::named(self, config, &record.name));
        }
        match self.resolve(config, key, title, &old, &dir, retry) {
            Ok(files) => Ok(files),
            Err(error) => {
                // Publication may have reached disk even when directory sync
                // failed. Recover from the journal actually visible now.
                let current: Index = read_toml(&dir.join("game-names.toml"))?;
                let mut files = if let Some(record) = current.get(key) {
                    let (source, dest) = self.candidates(config, record, &old)?;
                    if record.active(retry, title) {
                        // The final index rename succeeded. New slots must
                        // use its writer even if the directory sync failed.
                        dest
                    } else {
                        source.prefer_newer(&dest)?
                    }
                } else if old_dir.is_dir() {
                    old
                } else {
                    return Err(error);
                };
                files.notice = Some(format!(
                    "Could not finish importing game data. Using the newest available files. {error}"
                ).into());
                Ok(files)
            }
        }
    }

    fn candidates(
        &self,
        config: &Config,
        record: &Record,
        old: &GameFiles,
    ) -> io::Result<(GameFiles, GameFiles)> {
        if record.names().any(|name| !valid_name(name)) {
            return Err(io::Error::other("Invalid game filename"));
        }
        let dest = GameFiles::named(self, config, &record.name);
        let source = if let Some(name) = &record.previous_name {
            old.clone()
                .prefer_newer(&GameFiles::named(self, config, name))?
        } else {
            old.clone()
        };
        Ok((source, dest))
    }

    fn resolve(
        &self,
        config: &Config,
        key: &str,
        title: Option<&str>,
        old: &GameFiles,
        dir: &Path,
        retry: bool,
    ) -> io::Result<GameFiles> {
        let _lock = index_lock(dir)?;
        let path = dir.join("game-names.toml");
        let mut index: Index = read_toml(&path)?;
        if index
            .values()
            .flat_map(Record::names)
            .any(|n| !valid_name(n))
        {
            return Err(io::Error::other("Invalid game name index."));
        }
        let existing = index.get(key);
        let identify = existing.is_some_and(|r| r.unidentified && title.is_some());
        if existing.is_none() || identify {
            let name = self.allocate(config, &index, title.unwrap_or(key), key)?;
            let previous_name = identify.then(|| index[key].name.clone());
            index.insert(
                key.into(),
                Record {
                    name,
                    ready: false,
                    unidentified: title.is_none(),
                    previous_name,
                },
            );
            write_toml(&path, &index)?;
        }
        let record = &index[key];
        let (source, dest) = self.candidates(config, record, old)?;
        if !record.ready || retry {
            for (from, to) in source.paths().zip(dest.paths()) {
                if from != to && from.try_exists()? {
                    copy_file(from, to)?;
                }
            }
            // A retry can find a complete file whose rename preceded a
            // failed directory sync. Commit those names before readiness.
            #[cfg(unix)]
            for kind in [DataFolder::Saves, DataFolder::States] {
                let folder = self.path(kind, config);
                if folder.try_exists()? {
                    File::open(folder)?.sync_all()?;
                }
            }
            let record = index.get_mut(key).expect("reserved name");
            record.ready = true;
            record.previous_name = None;
            write_toml(&path, &index)?;
        }
        Ok(dest)
    }

    fn allocate(
        &self,
        config: &Config,
        index: &Index,
        title: &str,
        key: &str,
    ) -> io::Result<String> {
        let stem = safe_stem(title);
        for sequence in 0u32.. {
            let name = match sequence {
                0 => stem.clone(),
                1 => format!("{stem} [{}]", &key[..8]),
                n => format!("{stem} [{}] ({n})", &key[..8]),
            };
            let normalized = name_key(&name);
            if index
                .values()
                .flat_map(Record::names)
                .any(|n| name_key(n) == normalized)
            {
                continue;
            }
            let paths = GameFiles::named(self, config, &name);
            let prefs = self
                .path(DataFolder::Config, config)
                .join("Games")
                .join(format!("{name}.toml"));
            let mut occupied = entry_exists(&prefs)?
                && read_toml::<toml::Table>(&prefs)
                    .ok()
                    .and_then(|table| table.get("sha256")?.as_str().map(str::to_owned))
                    .as_deref()
                    != Some(key);
            for path in paths.paths() {
                occupied |= entry_exists(path)?;
            }
            if !occupied {
                return Ok(name);
            }
        }
        Err(io::Error::other("No available game filename"))
    }

    pub(super) fn import_library(
        &self,
        config: &Config,
        notes: &mut Vec<String>,
    ) -> io::Result<bool> {
        let games = self.legacy.join("games");
        let mut keys = BTreeMap::new();
        if games.try_exists()? {
            for entry in fs::read_dir(games)? {
                let entry = entry?;
                let key = entry.file_name().to_string_lossy().into_owned();
                if valid_key(&key) && entry.file_type()?.is_dir() {
                    keys.insert(key, None);
                }
            }
        }
        for key in config
            .game_options
            .keys()
            .chain(config.game_boards.keys())
            .chain(config.game_bindings.keys())
            .filter(|key| valid_key(key))
        {
            keys.entry(key.clone()).or_insert(None);
        }
        if !keys.is_empty()
            && let Some(scan) =
                crate::library::scan_cartridges(&config.content_paths, &AtomicBool::new(false))
        {
            let mut remaining = keys.len();
            for game in scan.games {
                if let Ok(key) = hash_source(&game.source)
                    && let Some(title @ None) = keys.get_mut(&key)
                {
                    *title = Some(game.source.title());
                    remaining -= 1;
                    if remaining == 0 {
                        break;
                    }
                }
            }
        }
        let mut imported = 0;
        let mut unknown = 0;
        let mut saves = 0;
        let mut slots = 0;
        for (key, title) in &keys {
            let files = match self.game_with_retry(config, key, title.as_deref(), true) {
                Ok(files) => files,
                Err(error) => {
                    notes.push(format!(
                        "Could not import {key}. Its files remain in {}. {error}",
                        self.legacy.display()
                    ));
                    continue;
                }
            };
            if let Some(message) = files.notice.and_then(|notice| notice.retained) {
                notes.push(format!("{key}: {message}"));
            } else {
                saves += usize::from(files.save.is_file());
                slots += files.slots.iter().filter(|path| path.is_file()).count();
                imported += 1;
                unknown += usize::from(title.is_none());
            }
        }
        notes.push(format!("Desktop data for {imported} games is now in {} ({saves} cartridge saves and {slots} state slots). The originals are in {}.", self.root().display(), self.legacy.display()));
        if unknown > 0 {
            notes.push(format!("{unknown} games used hash filenames. Opening each ROM will give its files readable names."));
        }
        Ok(imported == keys.len())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

/// Keep the source modification time so a retry after a partial import
/// can distinguish newer progress in either location.
pub(super) fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let source_meta = fs::metadata(from)?;
    if !source_meta.is_file() {
        return Err(io::Error::other(format!(
            "{} is not a regular file",
            from.display()
        )));
    }
    let mut source = File::open(from)?;
    let metadata = source.metadata()?;
    let modified = metadata.modified()?;
    if destination_time(to)?.is_some_and(|time| time >= modified) {
        return Ok(());
    }
    let parent = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    let copied = io::copy(&mut source, &mut temp)?;
    if copied != metadata.len() || fs::metadata(from)?.modified()? != modified {
        return Err(io::Error::other(format!(
            "{} changed during the import",
            from.display()
        )));
    }
    temp.as_file().set_modified(modified)?;
    temp.as_file().sync_all()?;
    // The source may have been large. Recheck after the copy and publish
    // without replacing anything if the destination was still missing.
    match destination_time(to)? {
        Some(time) if time >= modified => return Ok(()),
        Some(_) => {
            temp.persist(to).map_err(|error| error.error)?;
        }
        None => {
            temp.persist_noclobber(to).map_err(|error| error.error)?;
        }
    }
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

// A dangling link also reserves its name.
fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn destination_time(path: &Path) -> io::Result<Option<std::time::SystemTime>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta.modified().map(Some),
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a regular file",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
