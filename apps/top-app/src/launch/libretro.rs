// SPDX-License-Identifier: MPL-2.0
//! Staging and core resolution for hosted libretro cores (Tier H1, ADR-0006).

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{Family, Source};
use top_libretro_host::{CoreCatalog, CoreDescriptor};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::{AUTO_HDR, Config, HDR_PAPER_WHITE, HDR_PEAK},
    content_key,
    libretro::{HostedContent, HostedLaunch},
};
use top_ui::{settings::DataFolder, shell::BoardSource};

use crate::{
    GameRuntime,
    folders::{Folders, GameFiles, safe_stem},
    game_key, load_error,
};

use super::{BoardStatus, Launch, Refusal, Staged};

/// Multi-core disambiguation payload attached to a [`Refusal`] when more than
/// one discovered libretro core claims a file's extension.
#[derive(Clone, Debug)]
pub(crate) struct LibretroChoice {
    pub extension: String,
    pub candidates: Vec<CoreDescriptor>,
    /// Unpacked `(game_key, bytes)` preserved from staging so picking or
    /// browsing a core does not re-read an outer archive path as ROM data.
    pub preloaded: Option<(String, Vec<u8>)>,
}

/// Resolution result for matching a file extension against configured and
/// discovered libretro cores.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CoreResolution {
    Selected(PathBuf),
    Ambiguous(Vec<CoreDescriptor>),
    NoMatch,
}

/// Staged hosted libretro launch ready to spawn via [`Runtime::spawn_libretro`].
pub(crate) struct LibretroLaunch {
    pub core_id: String,
    pub core_name: String,
    pub core_version: String,
    pub system_name: String,
    pub core_path: PathBuf,
    pub rom_path: Option<PathBuf>,
    pub extension: String,
    pub hosted: HostedLaunch,
    pub core_options: Vec<(String, String)>,
    pub rom_bytes: Option<Vec<u8>>,
    pub is_disc: bool,
}

impl LibretroLaunch {
    #[cfg(any(unix, windows))]
    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
    ) -> io::Result<GameRuntime> {
        let started = Runtime::spawn_libretro(clock, save_path, options, self.hosted.clone())?;
        Ok(GameRuntime::new_libretro(started))
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn spawn(
        &self,
        _clock: impl Clock + Send + 'static,
        _options: RuntimeOptions,
        _save_path: Option<PathBuf>,
    ) -> io::Result<GameRuntime> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Hosted libretro cores are only supported on Unix and Windows targets.",
        ))
    }

    pub(crate) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        crate::diagnostic_log::Media {
            system: "Hosted libretro",
            region: (!self.system_name.is_empty()).then(|| self.system_name.clone()),
            is_disc_boot: self.is_disc,
            ..crate::diagnostic_log::Media::default()
        }
    }
}

/// Search the active root first. Existing installations can keep using
/// `Cores` without creating that folder on a fresh install.
#[must_use]
pub(crate) fn catalog_dirs(folders: &Folders, config: &Config) -> Vec<PathBuf> {
    let legacy = folders.legacy_cores();
    let mut seen = HashSet::new();
    std::iter::once(folders.default_cores())
        .chain(legacy.is_dir().then_some(legacy))
        .chain(config.libretro.cores_dirs.iter().cloned())
        .filter(|dir| seen.insert(fs::canonicalize(dir).unwrap_or_else(|_| dir.clone())))
        .collect()
}

#[must_use]
pub(crate) fn has_existing_catalog_dir(folders: &Folders, config: &Config) -> bool {
    folders.default_cores().is_dir()
        || folders.legacy_cores().is_dir()
        || config.libretro.cores_dirs.iter().any(|dir| dir.is_dir())
}

#[must_use]
pub(crate) fn scan_catalog(folders: &Folders, config: &Config) -> CoreCatalog {
    CoreCatalog::scan(&catalog_dirs(folders, config))
}

/// Read just the desktop's hosted settings. An unattended run must not
/// migrate preferences or change native launch defaults.
pub(crate) fn desktop_config(folders: &Folders) -> io::Result<Config> {
    #[derive(Default, serde::Deserialize)]
    struct Settings {
        #[serde(default)]
        libretro: top_runtime::config::LibretroConfig,
    }
    let path = folders
        .path(DataFolder::Config, &Config::default())
        .join("config.toml");
    let settings: Settings = crate::folders::read_toml(&path)?;
    Ok(Config {
        libretro: settings.libretro,
        ..Config::default()
    })
}

/// A direct file can still run on a machine without a desktop installation.
pub(crate) fn headless_core(requested: &Path) -> io::Result<(PathBuf, BTreeMap<String, String>)> {
    let settings = crate::folders::headless_folders().and_then(|folders| {
        let config = desktop_config(&folders)?;
        Ok((folders, config))
    });
    let (folders, config) = match settings {
        Ok(settings) => settings,
        Err(_) if requested.is_file() => {
            return Ok((std::path::absolute(requested)?, BTreeMap::new()));
        }
        Err(error) => return Err(error),
    };
    let path = if requested.is_file() {
        std::path::absolute(requested)?
    } else {
        CoreLookup::scan(&folders, &config).resolve(requested)?
    };
    let options = path
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(|id| config.libretro.core_options.get(id))
        .cloned()
        .unwrap_or_default();
    Ok((path, options))
}

/// Keep the search order alongside the display-sorted catalog.
pub(crate) struct CoreLookup {
    dirs: Vec<PathBuf>,
    pub catalog: CoreCatalog,
}

impl CoreLookup {
    pub fn scan(folders: &Folders, config: &Config) -> Self {
        let dirs = catalog_dirs(folders, config);
        let catalog = CoreCatalog::scan(&dirs);
        Self { dirs, catalog }
    }

    /// Use an absolute path even for a bare filename so the dynamic loader
    /// cannot substitute a library on its search path.
    pub fn resolve(&self, requested: &Path) -> io::Result<PathBuf> {
        if requested.is_file() {
            return std::path::absolute(requested);
        }
        let id = requested.to_string_lossy();
        // The catalog is sorted for display. Resolve collisions in search order.
        let short = format!("{id}_libretro");
        if let Some(core) = self
            .catalog
            .cores()
            .iter()
            .filter(|core| core.id == id || core.id == short)
            .min_by_key(|core| {
                let rank = self
                    .dirs
                    .iter()
                    .position(|dir| core.path.parent() == Some(dir.as_path()))
                    .unwrap_or(usize::MAX);
                (rank, core.id != id)
            })
        {
            return std::path::absolute(&core.path);
        }
        let mut ids: Vec<_> = self
            .catalog
            .cores()
            .iter()
            .map(|core| core.id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let available = if ids.is_empty() {
            format!("none. Place a trusted core in {}", self.dirs[0].display())
        } else {
            ids.join(", ")
        };
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Libretro core `{id}` not found. Available cores: {available}."),
        ))
    }
}

/// Normalized lowercase extension without a leading dot, or empty when absent.
#[must_use]
pub(crate) fn normalized_extension(path: &Path) -> String {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(|ext| ext.trim().trim_start_matches('.').to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether `ext` (lowercase, no leading dot) is a disc container that must be
/// loaded by path rather than slurped into RAM.
#[must_use]
pub(crate) fn is_disc_extension(ext: &str) -> bool {
    matches!(ext, "cue" | "chd" | "iso" | "m3u" | "ccd" | "toc")
}

/// Resolve a pinned per-game libretro core from `config.libretro.game_cores`.
#[must_use]
pub(crate) fn pinned_game_core(config: &Config, key: &str, source: &Source) -> Option<PathBuf> {
    if let Some(path) = config.libretro.game_cores.get(key) {
        return Some(path.clone());
    }
    source
        .path
        .to_str()
        .and_then(|path| config.libretro.game_cores.get(path))
        .cloned()
}

/// Resolve a configured per-extension libretro core from
/// `config.libretro.extension_cores`.
#[must_use]
pub(crate) fn configured_extension_core(config: &Config, extension: &str) -> Option<PathBuf> {
    let ext = extension.trim().trim_start_matches('.').trim();
    if ext.is_empty() {
        return None;
    }
    config
        .libretro
        .extension_cores
        .iter()
        .find(|(candidate, _)| {
            candidate
                .trim()
                .trim_start_matches('.')
                .eq_ignore_ascii_case(ext)
        })
        .map(|(_, path)| path.clone())
}

/// Resolve which libretro core should handle `extension` given the catalog and
/// persisted `extension_cores` associations.
#[must_use]
pub(crate) fn resolve_core_for_extension(
    catalog: &CoreCatalog,
    config: &Config,
    extension: &str,
) -> CoreResolution {
    if let Some(configured) = configured_extension_core(config, extension) {
        return CoreResolution::Selected(configured);
    }
    let matches = catalog.cores_for_extension(extension);
    if matches.is_empty() {
        CoreResolution::NoMatch
    } else if matches.len() == 1 {
        CoreResolution::Selected(matches[0].path.clone())
    } else {
        CoreResolution::Ambiguous(matches.into_iter().cloned().collect())
    }
}

/// Merge global `[libretro.core_options.<core_id>]` defaults with per-game
/// overrides from `config.game_options[game_key]`.
#[must_use]
pub(crate) fn merged_variables(
    config: &Config,
    core_id: &str,
    game_key: &str,
) -> BTreeMap<String, String> {
    let mut vars = config
        .libretro
        .core_options
        .get(core_id)
        .cloned()
        .unwrap_or_default();
    if let Some(overrides) = config.game_options.get(game_key) {
        for (k, v) in overrides {
            // Window preferences never become variables of the hosted core.
            if matches!(k.as_str(), AUTO_HDR | HDR_PAPER_WHITE | HDR_PEAK) {
                continue;
            }
            vars.insert(k.clone(), v.clone());
        }
    }
    vars
}

/// Build the `.srm` save path and savestate slot paths matching `TopEmu`'s save
/// folder conventions.
#[must_use]
pub(crate) fn hosted_files(
    folders: &Folders,
    config: &Config,
    core_id: &str,
    game_key: &str,
    has_rom: bool,
) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let stem = if has_rom {
        content_key::libretro_title(&safe_stem(core_id), game_key)
    } else {
        game_key.to_owned()
    };
    GameFiles {
        save: saves.join(format!("{stem}.srm")),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// Stage an explicit hosted libretro core launch, with or without content.
pub(crate) fn stage_explicit(
    config: &Config,
    folders: &Folders,
    core_path: &Path,
    rom: Option<&Source>,
    preloaded: Option<(String, Vec<u8>)>,
) -> Result<Staged, Refusal> {
    let catalog = scan_catalog(folders, config);
    stage_with_catalog(
        config,
        folders,
        core_path,
        rom,
        preloaded,
        &catalog,
        &BTreeMap::new(),
    )
}

/// MCP discovers libraries in the desktop catalog but keeps session files
/// under its own root. Explicit call options take precedence over settings.
#[allow(clippy::too_many_lines)] // Resolves catalog metadata, content contract and save paths in one pass.
pub(crate) fn stage_with_catalog(
    config: &Config,
    folders: &Folders,
    core_path: &Path,
    rom: Option<&Source>,
    preloaded: Option<(String, Vec<u8>)>,
    catalog: &CoreCatalog,
    overrides: &BTreeMap<String, String>,
) -> Result<Staged, Refusal> {
    let descriptor = catalog.core_by_path(core_path);
    let core_id = descriptor.map_or_else(
        || {
            core_path.file_stem().map_or_else(
                || "libretro".to_owned(),
                |s| s.to_string_lossy().into_owned(),
            )
        },
        |desc| desc.id.clone(),
    );
    let core_name = descriptor.map_or_else(|| core_id.clone(), |desc| desc.display_name.clone());
    let core_version = descriptor.map_or_else(String::new, |desc| desc.version.clone());
    let system_name = descriptor.map_or_else(String::new, |desc| desc.system_name.clone());
    let needs_fullpath = descriptor.is_some_and(|desc| desc.needs_fullpath);

    let (source, extension, is_disc, key, content, rom_bytes, rom_path) = if let Some(rom_source) =
        rom
    {
        let ext = normalized_extension(rom_source.game_path());
        let is_disc = is_disc_extension(&ext);
        if rom_source.member.is_some() && (needs_fullpath || is_disc) {
            return Err(Refusal::new(
                rom_source,
                preloaded.map(|(key, _)| key),
                load_error::libretro_load_game(
                    "This libretro core requires a direct file path and cannot load a member inside an archive. Extract the file first.",
                ),
            ));
        }
        if let Some((key, bytes)) = preloaded {
            let game_path = rom_source.game_path().to_path_buf();
            let content = if needs_fullpath || is_disc {
                HostedContent::Path(rom_source.path.clone())
            } else {
                HostedContent::Data {
                    path: Some(game_path.clone()),
                    bytes: bytes.clone(),
                }
            };
            (
                rom_source.clone(),
                ext,
                is_disc,
                key,
                content,
                Some(bytes),
                Some(game_path),
            )
        } else if needs_fullpath || is_disc {
            if let Err(error) = fs::metadata(&rom_source.path) {
                return Err(Refusal::new(
                    rom_source,
                    None,
                    load_error::unreadable(&error),
                ));
            }
            let canonical =
                fs::canonicalize(&rom_source.path).unwrap_or_else(|_| rom_source.path.clone());
            let mut hasher = Sha256::new();
            hasher.update(b"libretro-path\0");
            hasher.update(canonical.as_os_str().as_encoded_bytes());
            let key = content_key::libretro_path(hasher.finalize().into());
            (
                rom_source.clone(),
                ext,
                is_disc,
                key,
                HostedContent::Path(rom_source.path.clone()),
                None,
                Some(rom_source.path.clone()),
            )
        } else if rom_source.member.is_some() {
            let (bytes, resolved_source) = super::read(rom_source)
                .map_err(|error| Refusal::new(rom_source, None, load_error::unreadable(&error)))?;
            let key = game_key(&bytes);
            let game_path = resolved_source.game_path().to_path_buf();
            let content = HostedContent::Data {
                path: Some(game_path.clone()),
                bytes: bytes.clone(),
            };
            (
                resolved_source,
                ext,
                is_disc,
                key,
                content,
                Some(bytes),
                Some(game_path),
            )
        } else {
            let bytes = fs::read(&rom_source.path)
                .map_err(|error| Refusal::new(rom_source, None, load_error::unreadable(&error)))?;
            let key = game_key(&bytes);
            let content = HostedContent::Data {
                path: Some(rom_source.path.clone()),
                bytes: bytes.clone(),
            };
            (
                rom_source.clone(),
                ext,
                is_disc,
                key,
                content,
                Some(bytes),
                Some(rom_source.path.clone()),
            )
        }
    } else {
        let source = Source::file(core_path);
        let key = content_key::libretro_empty(&safe_stem(&core_id));
        (
            source,
            String::new(),
            false,
            key,
            HostedContent::NoGame,
            None,
            None,
        )
    };

    let files = hosted_files(folders, config, &core_id, &key, rom_path.is_some());
    let mut variables = merged_variables(config, &core_id, &key);
    variables.extend(overrides.clone());
    let core_options: Vec<(String, String)> = variables
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let hosted = HostedLaunch {
        core_path: core_path.to_path_buf(),
        content,
        system_dir: Some(folders.path(DataFolder::Bios, config)),
        save_dir: Some(folders.path(DataFolder::Saves, config)),
        assets_dir: Some(folders.path(DataFolder::Root, config)),
        variables,
        username: (!config.retroachievements.username.is_empty())
            .then(|| config.retroachievements.username.clone()),
    };

    let board = BoardStatus {
        short: core_name.clone(),
        full: if system_name.is_empty() {
            format!("{core_name} (hosted libretro core)")
        } else {
            format!("{core_name} · {system_name}")
        },
        source: BoardSource::Explicit,
        sms_profile: None,
    };

    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: Family::MegaDrive,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Libretro(Box::new(LibretroLaunch {
            core_id,
            core_name,
            core_version,
            system_name,
            core_path: core_path.to_path_buf(),
            rom_path,
            extension,
            hosted,
            core_options,
            rom_bytes,
            is_disc,
        })),
        save_enabled: true,
        bytes: Vec::new(),
    })
}

/// Build a multi-core picker refusal so the desktop shell opens
/// `LibretroPickerWindow`.
pub(crate) fn picker_refusal(
    source: &Source,
    extension: String,
    candidates: Vec<CoreDescriptor>,
    preloaded: Option<(String, Vec<u8>)>,
) -> Refusal {
    let key = preloaded.as_ref().map(|(key, _)| key.clone());
    let mut refusal = Refusal::new(
        source,
        key,
        load_error::Problem::new(
            format!("Multiple libretro cores support .{extension} files."),
            format!("{} candidate cores matched .{extension}", candidates.len()),
        ),
    );
    refusal.libretro_choice = Some(Box::new(LibretroChoice {
        extension,
        candidates,
        preloaded,
    }));
    refusal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_hdr_preferences_stay_out_of_hosted_core_variables() {
        let mut config = Config::default();
        let options = config.game_options.entry("game".into()).or_default();
        options.insert(AUTO_HDR.into(), "vivid".into());
        options.insert(HDR_PAPER_WHITE.into(), "auto".into());
        options.insert(HDR_PEAK.into(), "900".into());
        options.insert("core_video".into(), "pal".into());
        let expected = BTreeMap::from([("core_video".to_owned(), "pal".to_owned())]);
        assert_eq!(merged_variables(&config, "core", "game"), expected);
    }

    #[test]
    fn archive_member_picker_refusal_preserves_preloaded_bytes_through_stage_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let config = Config::default();

        let cores_dir = folders.default_cores();
        fs::create_dir_all(&cores_dir).unwrap();
        let ext = CoreCatalog::platform_core_extension();
        let core_a = cores_dir.join(format!("alpha_libretro{ext}"));
        let core_b = cores_dir.join(format!("beta_libretro{ext}"));
        fs::write(&core_a, b"").unwrap();
        fs::write(&core_b, b"").unwrap();
        fs::write(
            cores_dir.join("alpha_libretro.info"),
            "display_name = \"Alpha GBA\"\n\
             corename = \"Alpha\"\n\
             supported_extensions = \"gba\"\n\
             needs_fullpath = \"false\"\n",
        )
        .unwrap();
        fs::write(
            cores_dir.join("beta_libretro.info"),
            "display_name = \"Beta GBA\"\n\
             corename = \"Beta\"\n\
             supported_extensions = \"gba\"\n\
             needs_fullpath = \"false\"\n",
        )
        .unwrap();

        let archive_path = dir.path().join("bundle.zip");
        fs::write(&archive_path, b"PK\x03\x04outer-archive-sentinel").unwrap();
        let source = Source::archive_member(archive_path, 0, "inner_game.gba".into());
        let member_bytes = b"UNPACKED-MEMBER-ROM-PAYLOAD".to_vec();
        let key = game_key(&member_bytes);

        let catalog = scan_catalog(&folders, &config);
        let candidates: Vec<CoreDescriptor> = catalog
            .cores_for_extension("gba")
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(candidates.len(), 2);

        let refusal = picker_refusal(
            &source,
            "gba".into(),
            candidates,
            Some((key.clone(), member_bytes.clone())),
        );
        assert_eq!(refusal.key.as_deref(), Some(key.as_str()));
        let choice = refusal
            .libretro_choice
            .expect("picker refusal must carry LibretroChoice");
        assert_eq!(choice.preloaded, Some((key.clone(), member_bytes.clone())));

        let staged = stage_explicit(&config, &folders, &core_a, Some(&source), choice.preloaded)
            .expect("staging archive member with preloaded bytes must succeed");
        assert_eq!(staged.key, key);
        assert_eq!(staged.locator.file(), Some(&source));
        let Launch::Libretro(hosted) = staged.launch else {
            panic!("expected Launch::Libretro");
        };
        assert_eq!(hosted.rom_bytes.as_deref(), Some(member_bytes.as_slice()));
        assert_eq!(
            hosted.rom_path.as_deref(),
            Some(Path::new("inner_game.gba"))
        );
        assert_eq!(
            hosted.hosted.content,
            HostedContent::Data {
                path: Some(PathBuf::from("inner_game.gba")),
                bytes: member_bytes,
            }
        );
    }

    #[test]
    fn stage_explicit_guards_archive_members_without_reading_outer_archive() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let config = Config::default();

        let cores_dir = folders.default_cores();
        fs::create_dir_all(&cores_dir).unwrap();
        let ext = CoreCatalog::platform_core_extension();
        let fullpath_core = cores_dir.join(format!("fullpath_libretro{ext}"));
        let data_core = cores_dir.join(format!("data_libretro{ext}"));
        fs::write(&fullpath_core, b"").unwrap();
        fs::write(&data_core, b"").unwrap();
        fs::write(
            cores_dir.join("fullpath_libretro.info"),
            "display_name = \"Fullpath Core\"\n\
             corename = \"Fullpath\"\n\
             supported_extensions = \"gba\"\n\
             needs_fullpath = \"true\"\n",
        )
        .unwrap();
        fs::write(
            cores_dir.join("data_libretro.info"),
            "display_name = \"Data Core\"\n\
             corename = \"Data\"\n\
             supported_extensions = \"gba\"\n\
             needs_fullpath = \"false\"\n",
        )
        .unwrap();

        let archive_path = dir.path().join("outer.zip");
        fs::write(&archive_path, b"not-a-valid-zip-sentinel").unwrap();
        let source = Source::archive_member(archive_path, 0, "inner_game.gba".into());
        let member_bytes = b"UNPACKED-MEMBER-ROM".to_vec();
        let key = game_key(&member_bytes);

        let fullpath_preloaded = stage_explicit(
            &config,
            &folders,
            &fullpath_core,
            Some(&source),
            Some((key.clone(), member_bytes)),
        )
        .err()
        .expect("needs_fullpath core must refuse archive members even with preloaded bytes");
        assert_eq!(fullpath_preloaded.problem.log_kind(), "libretro_load_game");
        assert_eq!(fullpath_preloaded.key.as_deref(), Some(key.as_str()));

        let fullpath_none = stage_explicit(&config, &folders, &fullpath_core, Some(&source), None)
            .err()
            .expect("needs_fullpath core must refuse archive members without preloaded bytes");
        assert_eq!(fullpath_none.problem.log_kind(), "libretro_load_game");

        let unextractable = stage_explicit(&config, &folders, &data_core, Some(&source), None)
            .err()
            .expect("non-preloaded archive member must not fall back to raw outer archive bytes");
        assert_eq!(unextractable.locator.file(), Some(&source));
    }

    #[test]
    fn catalog_scans_libretro_then_existing_legacy_and_extra_folders_once() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        let default = folders.default_cores();
        let legacy = dir.path().join("Cores");
        let extra = dir.path().join("extra");
        assert_eq!(
            catalog_dirs(&folders, &config),
            std::slice::from_ref(&default)
        );

        fs::create_dir(&legacy).unwrap();
        assert!(has_existing_catalog_dir(&folders, &config));
        fs::create_dir(&default).unwrap();
        fs::create_dir(&extra).unwrap();
        config.libretro.cores_dirs = vec![extra.clone(), extra.join("../Cores"), default.clone()];
        let ext = CoreCatalog::platform_core_extension();
        for (folder, id) in [(&default, "new"), (&legacy, "old"), (&extra, "custom")] {
            fs::write(folder.join(format!("{id}_libretro{ext}")), []).unwrap();
        }
        let lookup = CoreLookup::scan(&folders, &config);
        assert_eq!(lookup.dirs, [default, legacy, extra]);
        assert_eq!(lookup.catalog.cores().len(), 3);
        for id in ["new", "old", "custom"] {
            assert!(lookup.resolve(Path::new(id)).unwrap().is_file());
        }
    }

    #[test]
    fn cli_core_lookup_accepts_path_stem_and_short_id_in_search_order() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let config = Config::default();
        let name = format!("demo_libretro{}", CoreCatalog::platform_core_extension());
        let preferred = folders.default_cores().join(&name);
        let old = folders.legacy_cores().join(&name);
        for folder in [folders.default_cores(), folders.legacy_cores()] {
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(&name), []).unwrap();
        }
        // Display sorting puts the legacy entry first.
        fs::write(old.with_extension("info"), r#"display_name = "AAA""#).unwrap();
        let lookup = CoreLookup::scan(&folders, &config);
        let desktop = crate::parse_desktop_args(&["--core=demo".into()]).unwrap();
        let (headless, _, _) =
            crate::parse_headless_libretro_args(&["demo_libretro".into()]).unwrap();
        assert_eq!(
            lookup.resolve(desktop.core.as_deref().unwrap()).unwrap(),
            preferred
        );
        assert_eq!(lookup.resolve(&headless).unwrap(), preferred);
        assert_eq!(lookup.resolve(&old).unwrap(), old);
        let error = lookup
            .resolve(Path::new("missing"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("missing") && error.contains("demo_libretro"));
    }

    #[test]
    fn has_existing_catalog_dir_checks_default_and_configured_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();

        assert!(!has_existing_catalog_dir(&folders, &config));

        let extra = dir.path().join("extra-cores");
        config.libretro.cores_dirs.push(extra.clone());
        assert!(!has_existing_catalog_dir(&folders, &config));

        fs::create_dir_all(&extra).unwrap();
        assert!(has_existing_catalog_dir(&folders, &config));

        config.libretro.cores_dirs.clear();
        assert!(!has_existing_catalog_dir(&folders, &config));

        fs::create_dir_all(folders.default_cores()).unwrap();
        assert!(has_existing_catalog_dir(&folders, &config));
    }
}
