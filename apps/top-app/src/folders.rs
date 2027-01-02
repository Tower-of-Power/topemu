// SPDX-License-Identifier: MPL-2.0
//! User-selected desktop paths. The locator always lives under Documents,
//! so moving the configuration directory cannot strand its own setting.
pub(crate) mod cache;
mod migration;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use top_runtime::{
    atomic_replace,
    config::{Config, ConfigFile},
};
use top_ui::settings::DataFolder;

pub(crate) use migration::safe_stem;
pub(crate) use migration::{GameFiles, hash_source};
const LEGACY_DOCUMENTS_NAME: &str = "Tower of Power";

// The root key is part of the existing folders.toml format.
fn folder_key(folder: DataFolder) -> &'static str {
    match folder {
        DataFolder::Root => LEGACY_DOCUMENTS_NAME,
        _ => folder.name(),
    }
}

const README: &str = "Place your own firmware images here. Files are identified by content.\n\nOptional Mega Drive TMSS boot ROM (a built-in open ROM is available)\n32X 68000, Master SH-2 and Slave SH-2 BIOS\nMega CD / Sega CD BIOS for Japan, USA and Europe\nSega PAC BIOS for Mega LD (USA and Japan)\nNeo Geo CD system BIOS and 000-lo.lo zoom ROM\nOptional SVP internal ROM for Virtua Racing\n\nOpen Settings → BIOS to inspect matches and select overrides.\n";

#[derive(Clone, Debug)]
pub(crate) struct Folders {
    base: PathBuf,
    legacy: PathBuf,
    overrides: BTreeMap<String, PathBuf>,
    legacy_only: bool,
    /// Where this machine keeps what the app can make again.
    cache: Option<PathBuf>,
}

impl Folders {
    pub fn load(base: PathBuf, legacy: PathBuf) -> io::Result<Self> {
        let overrides = read_toml(&base.join("folders.toml"))?;
        Ok(Self {
            base,
            legacy,
            overrides,
            legacy_only: false,
            cache: None,
        })
    }

    pub fn legacy(root: PathBuf) -> Self {
        Self {
            base: root.clone(),
            legacy: root,
            overrides: BTreeMap::new(),
            legacy_only: true,
            cache: None,
        }
    }

    fn root(&self) -> &Path {
        self.overrides
            .get(folder_key(DataFolder::Root))
            .unwrap_or(&self.base)
    }

    pub fn default_bios(&self) -> PathBuf {
        self.root().join(DataFolder::Bios.name())
    }

    pub fn default_cores(&self) -> PathBuf {
        self.root().join("Libretro")
    }

    pub fn legacy_cores(&self) -> PathBuf {
        self.root().join("Cores")
    }

    pub fn path(&self, which: DataFolder, config: &Config) -> PathBuf {
        if which == DataFolder::Root {
            return self.root().to_owned();
        }
        if which == DataFolder::Bios {
            return crate::bios::path(config, crate::bios::FOLDER)
                .map_or_else(|| self.default_bios(), Path::to_owned);
        }
        self.overrides
            .get(folder_key(which))
            .cloned()
            .unwrap_or_else(|| self.root().join(which.name()))
    }

    pub fn diagnostic_log_salt(&self) -> io::Result<[u8; 32]> {
        // Keep the salt with the installation locator so remapping Config or
        // Logs does not change the keys used by existing diagnostic logs.
        let path = self.base.join(".diagnostic-log-key");
        if !regular_file_exists(&path)? {
            fs::create_dir_all(&self.base)?;
            let mut salt = [0; 32];
            getrandom::fill(&mut salt).map_err(|error| io::Error::other(error.to_string()))?;
            create_once(&path, &salt)?;
        }
        fs::read(path)?
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid diagnostic log key"))
    }

    pub fn performance_path(&self, config: &Config, title: &str, stamp: u128) -> PathBuf {
        self.path(DataFolder::Performance, config).join(format!(
            "{}-{stamp}.topperf.jsonl",
            migration::safe_stem(title)
        ))
    }

    fn startup_dirs<'a>(&'a self, config: &'a Config) -> impl Iterator<Item = PathBuf> + 'a {
        DataFolder::ALL
            .into_iter()
            .filter(|which| *which != DataFolder::Logs)
            .map(|which| self.path(which, config))
            .chain([self.default_cores()])
    }

    fn create(&self, config: &Config, notes: &mut Vec<String>) {
        for path in self.startup_dirs(config) {
            if let Err(error) = fs::create_dir_all(&path) {
                notes.push(format!("Could not prepare {}. {error}", path.display()));
            }
        }
    }

    fn install_bios_readme(&self) -> io::Result<()> {
        let directory = self.default_bios();
        fs::create_dir_all(&directory)?;
        create_once(&directory.join("README.txt"), README.as_bytes())
    }

    pub fn start(&self) -> io::Result<(ConfigFile, Vec<String>)> {
        self.start_with_receipt(|path| atomic_replace(path, b"1\n"))
    }

    fn start_with_receipt(
        &self,
        commit_receipt: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<(ConfigFile, Vec<String>)> {
        let config_dir = self.path(DataFolder::Config, &Config::default());
        fs::create_dir_all(config_dir.join("Games"))?;
        let path = config_dir.join("config.toml");
        let receipt = config_dir.join("layout-v1");
        let first = !regular_file_exists(&receipt)?;
        let legacy_config = self.legacy.join("config.toml");
        if first && legacy_config.try_exists()? {
            migration::copy_file(&legacy_config, &path)?;
        }
        let mut config = ConfigFile::open_desktop(path)?;
        let mut notes = Vec::new();
        self.create(&config.settings, &mut notes);
        if let Err(error) = self.install_bios_readme() {
            notes.push(format!(
                "Could not prepare {}. {error}",
                self.default_bios().display()
            ));
        }
        if first {
            let roms = self.path(DataFolder::Roms, &config.settings);
            config.settings.add_content_path(roms);
            // Commit preferences before letting a game switch its save writer.
            // A full disk here can still fall back to the original installation.
            config.save_preserving_defaults()?;
            let complete = if self.legacy.try_exists()? {
                // Commit the switch away from the legacy writer before any
                // per-game receipt can say its old files are superseded.
                create_once(
                    &self.legacy.join("MIGRATED-TO.txt"),
                    format!("Desktop data now lives in {}\n", self.root().display()).as_bytes(),
                )?;
                #[cfg(unix)]
                File::open(&self.legacy)?.sync_all()?;
                self.import_library(&config.settings, &mut notes).unwrap_or_else(|error| {
                    notes.push(format!("Could not finish scanning the original games. Opening a game retries its import. {error}"));
                    false
                })
            } else {
                true
            };
            let named = self.name_preferences(&mut config);
            let complete = complete && named.is_ok();
            if let Err(error) = named {
                notes.push(format!("Could not rename a game preferences file. {error}"));
            }
            if complete && let Err(error) = commit_receipt(&receipt) {
                notes.push(format!(
                    "Could not record the migration. The next start will retry. {error}"
                ));
            }
        }
        if self.legacy.is_dir()
            && let Err(error) = create_once(
                &self.legacy.join("MIGRATED-TO.txt"),
                format!("Desktop data now lives in {}\n", self.root().display()).as_bytes(),
            )
        {
            notes.push(format!("Could not leave a migration note. {error}"));
        }
        Ok((config, notes))
    }

    pub fn remap(
        &mut self,
        which: DataFolder,
        path: Option<PathBuf>,
        config: &mut ConfigFile,
    ) -> io::Result<()> {
        if self.legacy_only {
            return Err(io::Error::other(
                "Restart after restoring access to your Documents folder to change locations.",
            ));
        }
        let mut next = self.clone();
        let mut settings = config.settings.clone();
        if which == DataFolder::Bios {
            set_bios(&mut settings, path.as_deref())?;
        } else if let Some(path) = path {
            next.overrides.insert(folder_key(which).into(), path);
        } else {
            next.overrides.remove(folder_key(which));
        }
        let dest = next.path(which, &settings);
        fs::create_dir_all(&dest)?;
        if which == DataFolder::Root {
            next.install_bios_readme()?;
            for path in next.startup_dirs(&settings) {
                fs::create_dir_all(path)?;
            }
        }
        let old_config = self.path(DataFolder::Config, &config.settings);
        let new_config = next.path(DataFolder::Config, &settings);
        let mut replacement = if old_config == new_config {
            None
        } else {
            config.save_preserving_defaults()?;
            let shared_data = [DataFolder::Saves, DataFolder::States]
                .into_iter()
                .any(|kind| self.path(kind, &settings) == next.path(kind, &settings));
            copy_config(&old_config, &new_config, shared_data)?;
            let mut file = ConfigFile::open_desktop(new_config.join("config.toml"))?;
            next.name_preferences(&mut file)?;
            settings = file.settings.clone();
            Some(file)
        };
        let old_roms = self.path(DataFolder::Roms, &config.settings);
        let new_roms = next.path(DataFolder::Roms, &settings);
        let replaced = old_roms != new_roms && settings.remove_content_path(&old_roms);
        if replaced || which == DataFolder::Roms {
            settings.add_content_path(new_roms);
        }
        let target = replacement.as_mut().unwrap_or(config);
        let previous = std::mem::replace(&mut target.settings, settings);
        if let Err(error) = target.save_preserving_defaults().and_then(|()| {
            if self.overrides == next.overrides {
                return Ok(());
            }
            write_toml(&self.base.join("folders.toml"), &next.overrides)
        }) {
            target.settings = previous;
            target.save_preserving_defaults()?;
            return Err(error);
        }
        if let Some(replacement) = replacement {
            *config = replacement;
        }
        *self = next;
        Ok(())
    }
}

fn copy_config(from: &Path, to: &Path, shared_data: bool) -> io::Result<()> {
    fs::create_dir_all(to.join("Games"))?;
    migration::merge_names(from, to, shared_data)?;
    if to.join("config.toml").try_exists()? {
        return Ok(());
    }
    // Publish the global config last. An interrupted copy into an empty
    // folder remains recognizable and can resume before the locator changes.
    let mut existing_keys = BTreeSet::new();
    for entry in fs::read_dir(to.join("Games"))? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.path().extension().is_some_and(|ext| ext == "toml")
            && let Some(key) = shard_key(&entry.path())?
        {
            existing_keys.insert(key);
        }
    }
    for entry in fs::read_dir(from.join("Games"))? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|ext| ext == "toml")
        {
            let target = to.join("Games").join(entry.file_name());
            let key = shard_key(&entry.path())?;
            if key.as_ref().is_some_and(|k| existing_keys.contains(k)) {
                continue;
            }
            if regular_file_exists(&target)? {
                if key.is_some() {
                    return Err(io::Error::other(format!(
                        "{} already contains different game preferences",
                        target.display()
                    )));
                }
            } else {
                migration::copy_file(&entry.path(), &target)?;
            }
        }
    }
    if regular_file_exists(&from.join("layout-v1"))? {
        create_once(&to.join("layout-v1"), b"1\n")?;
    }
    migration::copy_file(&from.join("config.toml"), &to.join("config.toml"))?;
    Ok(())
}

fn shard_key(path: &Path) -> io::Result<Option<String>> {
    let table = read_toml::<toml::Table>(path)?;
    Ok(table
        .get("sha256")
        .and_then(toml::Value::as_str)
        .map(str::to_owned))
}

fn regular_file_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a regular file",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn read_toml<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

fn write_toml(path: &Path, value: &impl Serialize) -> io::Result<()> {
    atomic_replace(
        path,
        toml::to_string(value).map_err(io::Error::other)?.as_bytes(),
    )
}

fn create_once(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if regular_file_exists(path)? {
        return Ok(());
    }
    let mut temp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error)
            if error.error.kind() == io::ErrorKind::AlreadyExists && regular_file_exists(path)? =>
        {
            Ok(())
        }
        Err(error) => Err(error.error),
    }
}

fn set_bios(config: &mut Config, path: Option<&Path>) -> io::Result<()> {
    let value = path
        .map(|path| path.to_str().ok_or(io::ErrorKind::InvalidInput))
        .transpose()?;
    crate::bios::set_path(config, crate::bios::FOLDER, value);
    Ok(())
}

pub(crate) fn product_directory(parent: &Path, legacy_name: &str) -> io::Result<PathBuf> {
    let current = parent.join(DataFolder::Root.name());
    let legacy = parent.join(legacy_name);
    if !legacy.is_dir() {
        return Ok(current);
    }
    // The new folder can appear while the legacy one is still in use, for
    // example when a folder override points into it. Keep the legacy folder
    // until the new one holds settings of its own.
    if !current.try_exists()? || (holds_settings(&legacy) && !holds_settings(&current)) {
        return Ok(legacy);
    }
    Ok(current)
}

fn holds_settings(root: &Path) -> bool {
    root.join("folders.toml").is_file() || root.join("Config").join("layout-v1").is_file()
}

fn documents_root(
    os: &str,
    home: Option<PathBuf>,
    documents: Option<PathBuf>,
) -> io::Result<PathBuf> {
    let home_documents = || home.map(|path| path.join("Documents"));
    let documents = match os {
        "macos" => home_documents(),
        "windows" => documents,
        _ => documents.or_else(home_documents),
    };
    let documents =
        documents.ok_or_else(|| io::Error::other("Could not locate your Documents folder."))?;
    product_directory(&documents, LEGACY_DOCUMENTS_NAME)
}

/// Resolve headless paths through the same folder locator as desktop.
/// `TOP_DATA_DIR` supplies an isolated locator root for unattended runs.
pub(crate) fn headless_folders() -> io::Result<Folders> {
    if let Some(base) = std::env::var_os("TOP_DATA_DIR").map(PathBuf::from) {
        return Folders::load(base.clone(), base);
    }
    let base = documents_root(
        std::env::consts::OS,
        std::env::var_os("HOME").map(PathBuf::from),
        top_platform_sdl::documents_folder(),
    )?;
    let cache = crate::desktop::cache_directory().ok();
    Ok(Folders::load(base.clone(), base)?.with_cache(cache))
}

pub(crate) fn headless_saves(config: Option<&Config>) -> io::Result<PathBuf> {
    Ok(headless_folders()?.path(DataFolder::Saves, config.unwrap_or(&Config::default())))
}

pub(crate) fn startup(legacy: PathBuf) -> io::Result<(Folders, ConfigFile, Vec<String>)> {
    let base = documents_root(
        std::env::consts::OS,
        std::env::var_os("HOME").map(PathBuf::from),
        top_platform_sdl::documents_folder(),
    );
    startup_at(base, legacy)
}

fn startup_at(
    base: io::Result<PathBuf>,
    legacy: PathBuf,
) -> io::Result<(Folders, ConfigFile, Vec<String>)> {
    let modern = base
        .and_then(|base| Folders::load(base, legacy.clone()))
        .and_then(|folders| {
            let (config, notes) = folders.start()?;
            Ok((folders, config, notes))
        });
    match modern {
        Ok(started) => Ok(started),
        Err(error) if legacy.is_dir() && !legacy.join("MIGRATED-TO.txt").try_exists()? => {
            let notes = vec![format!(
                "Could not finish setting up the Documents folder. Using the original desktop data in {}. {error}",
                legacy.display()
            )];
            let config = ConfigFile::open(legacy.join("config.toml"))?;
            Ok((Folders::legacy(legacy), config, notes))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn save_screenshot(
    dir: &Path,
    title: &str,
    stamp: &str,
    png: &[u8],
) -> io::Result<PathBuf> {
    save_stamped(dir, title, stamp, "png", png)
}

/// Write a file of a game that never replaces an earlier one.
pub(crate) fn save_stamped(
    dir: &Path,
    title: &str,
    stamp: &str,
    extension: &str,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let prefix = format!("{} {stamp}", migration::safe_stem(title));
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    for n in 1u32.. {
        let name = if n == 1 {
            format!("{prefix}.{extension}")
        } else {
            format!("{prefix} ({n}).{extension}")
        };
        let path = dir.join(name);
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => temp = error.file,
            Err(error) => return Err(error.error),
        }
    }
    Err(io::Error::other("No available file name"))
}

/// Run the native file manager away from the render thread.
pub(crate) fn reveal_screenshot(path: &Path) -> io::Result<()> {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg("-R").arg(path).status()?;
    #[cfg(target_os = "windows")]
    {
        let mut selected = std::ffi::OsString::from("/select,");
        selected.push(path);
        Command::new("explorer.exe").arg(selected).status()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open")
        .arg(path.parent().ok_or(io::ErrorKind::InvalidInput)?)
        .status()?;
    #[cfg(not(target_os = "windows"))]
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Could not show {} ({status})",
            path.display()
        )))
    }
}

#[cfg(test)]
mod tests;
