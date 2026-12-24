// SPDX-License-Identifier: MPL-2.0
//! Starting a Game Boy Advance cartridge (ADR-0034).
//!
//! The desktop and the headless runner build their launch from [`params`],
//! `top_runtime::launch::gba` and the same files, so one configuration boots
//! one machine in both.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{Source, firmware::Slot, gba::ImageKind};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    gba_sensors::{GbaSensorHost, GbaSensors},
    launch::gba::{
        self as rt, GBA_BIOS_KEY, GBA_BLEND_KEY, GBA_BOOT_KEY, GBA_CLOCK_KEY, GBA_LOG_PORTS_KEY,
        GBA_RTC_KEY, GBA_SAVE_TYPE_KEY, GBA_SCREEN_KEY, GbaCartridge, GbaClockStart, GbaDesktop,
        GbaLaunchParams,
    },
};
use top_session::gba_symbols::GbaSymbols;
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged, system_status};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Resolved GBA launch bundle ready to spawn on the runtime thread.
#[derive(Clone)]
pub(crate) struct GbaStart {
    params: GbaLaunchParams,
    save_path: Option<PathBuf>,
    rtc_path: Option<PathBuf>,
    ereader: bool,
    game_id: Option<u32>,
    /// Why this machine can never hold an integrity claim.
    claim_refusal: Option<&'static str>,
    sensors: GbaSensors,
    pub(super) symbols: Arc<GbaSymbols>,
    pub(super) symbol_diagnostics: Vec<String>,
}

impl GbaStart {
    pub(super) const fn claim_refusal(&self) -> Option<&'static str> {
        self.claim_refusal
    }

    pub(super) const fn has_ereader(&self) -> bool {
        self.ereader
    }

    pub(super) const fn game_id(&self) -> Option<u32> {
        self.game_id
    }

    /// The host side of the board's sensors, on a board that has any.
    pub(super) fn sensor_host(&self) -> Option<GbaSensorHost> {
        (self.sensors != GbaSensors::default()).then(|| GbaSensorHost::new(self.sensors))
    }

    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        match &self.params.bios.path {
            Some(path) => {
                crate::diagnostic_log::Firmware::File("Game Boy Advance BIOS", path.clone())
            }
            None => crate::diagnostic_log::Firmware::Known(
                "Game Boy Advance BIOS".into(),
                "Built-in open BIOS".into(),
            ),
        }
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        for path in [&self.save_path, &self.rtc_path].into_iter().flatten() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
        }
        let params = self.params.clone();
        let symbols = self.symbols.clone();
        Runtime::spawn_gba(
            clock,
            self.save_path.clone(),
            self.rtc_path.clone(),
            options,
            move |save, rtc| {
                let mut desktop = GbaDesktop::open(params, bytes, save, rtc)?;
                desktop
                    .session_mut()
                    .set_symbols(Arc::unwrap_or_clone(symbols));
                Ok(desktop)
            },
        )
    }
}

/// Read an effective GBA setting (per-game override before global setting).
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn board_overrides(config: &Config, key: &str) -> top_content::gba::Overrides {
    rt::overrides(
        option(config, key, GBA_SAVE_TYPE_KEY),
        option(config, key, GBA_CLOCK_KEY),
    )
}

/// Seconds from 1970-01-01 to a calendar date and time, by the civil-calendar
/// day count.
fn epoch_seconds(clock: &top_platform_sdl::LocalClock) -> i64 {
    let month = i64::from(clock.month);
    let year = i64::from(clock.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(clock.day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * 86_400
        + i64::from(clock.hour) * 3600
        + i64::from(clock.minute) * 60
        + i64::from(clock.second)
}

fn clock_start(config: &Config, key: &str) -> io::Result<GbaClockStart> {
    if option(config, key, GBA_RTC_KEY) == Some("fixed") {
        return Ok(GbaClockStart::Fixed);
    }
    let local = top_platform_sdl::local_clock()?;
    let unix = i64::try_from(local.unix_seconds).map_err(io::Error::other)?;
    Ok(GbaClockStart::Host {
        utc_offset_seconds: epoch_seconds(&local) - unix,
    })
}

/// The launch parameters one configuration selects for `key`. A multiboot
/// image always starts through the direct preset.
///
/// # Errors
/// Returns the BIOS refusal for the chosen source.
pub(crate) fn params(
    config: &Config,
    key: &str,
    bios_dir: &Path,
    clock: GbaClockStart,
    kind: ImageKind,
) -> Result<GbaLaunchParams, rt::GbaBiosError> {
    let entry = match kind {
        ImageKind::Multiboot => rt::GbaEntry::DirectMultiboot,
        ImageKind::Cartridge => rt::boot_entry(option(config, key, GBA_BOOT_KEY)),
    };
    params_from(config, key, bios_dir, clock, entry)
}

fn params_from(
    config: &Config,
    key: &str,
    bios_dir: &Path,
    clock: GbaClockStart,
    entry: rt::GbaEntry,
) -> Result<GbaLaunchParams, rt::GbaBiosError> {
    let bios = rt::resolve_firmware(
        rt::firmware_source(option(config, key, GBA_BIOS_KEY)),
        entry,
        crate::bios::path(config, Slot::GbaBios.key()),
        bios_dir,
    )?;
    Ok(GbaLaunchParams {
        bios,
        overrides: board_overrides(config, key),
        clock,
        presentation: rt::resolve_presentation(
            option(config, key, GBA_SCREEN_KEY),
            option(config, key, GBA_BLEND_KEY),
        ),
        log_ports: option(config, key, GBA_LOG_PORTS_KEY) == Some("on"),
    })
}

/// What a linked console boots with: the settings of the cartridge `key`
/// names, or for an empty slot the global ones and the BIOS intro, which is
/// what waits on the cable.
///
/// # Errors
/// Returns the host clock or BIOS refusal.
pub(crate) fn link_params(
    config: &Config,
    key: Option<&str>,
    bios_dir: &Path,
) -> io::Result<GbaLaunchParams> {
    let empty = key.is_none();
    let key = key.unwrap_or_default();
    let entry = if empty {
        rt::GbaEntry::Intro
    } else {
        rt::boot_entry(option(config, key, GBA_BOOT_KEY))
    };
    params_from(config, key, bios_dir, clock_start(config, key)?, entry).map_err(io::Error::other)
}

fn read_optional(path: Option<&Path>) -> io::Result<Option<Vec<u8>>> {
    let Some(path) = path else { return Ok(None) };
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The battery and clock files of one board under the saves folder.
fn board_paths(
    saves_dir: &Path,
    cartridge: &GbaCartridge,
    clock: GbaClockStart,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let save = cartridge
        .save_filename
        .as_ref()
        .map(|name| saves_dir.join(name));
    // A fixed clock never reads or replaces the stored record.
    let rtc = (clock != GbaClockStart::Fixed)
        .then_some(cartridge.rtc_filename.as_ref())
        .flatten()
        .map(|name| saves_dir.join(name));
    (save, rtc)
}

fn slot_paths(states_dir: &Path, key: &str) -> [PathBuf; 10] {
    std::array::from_fn(|i| states_dir.join(format!("gba-{key}.slot{}.state", i + 1)))
}

fn symbol_sidecars(image: &Path) -> (GbaSymbols, Vec<String>) {
    let Some(name) = image.file_name().and_then(std::ffi::OsStr::to_str) else {
        return (GbaSymbols::default(), Vec::new());
    };
    GbaSymbols::load(
        name,
        |name, limit| {
            let path = image.with_file_name(name);
            match super::read_sidecar(&path, limit) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        },
        super::source::reader(image),
    )
}

/// Stage a GBA cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let file_error = |error: &io::Error, path: &Path| refuse(load_error::from_start(error, path));

    let clock = clock_start(config, &key).map_err(|error| {
        let message = format!("Could not read the host clock. {error}");
        refuse(Problem::new(message, "Game Boy Advance clock"))
    })?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let kind = ImageKind::of(source.game_path());
    let params = params(config, &key, &bios_dir, clock, kind)
        .map_err(|error| refuse(Problem::gba_firmware(error)))?;
    if kind == ImageKind::Multiboot {
        return stage_multiboot(config, folders, source, key, bytes, resolution, params);
    }
    let cartridge = rt::inspect_cartridge(&bytes, params.overrides)
        .map_err(|error| refuse(Problem::new(error.to_string(), "Game Boy Advance board")))?;

    let saves_dir = folders.path(DataFolder::Saves, config);
    let (save_path, rtc_path) = board_paths(&saves_dir, &cartridge, clock);
    let save = read_optional(save_path.as_deref())
        .map_err(|error| file_error(&error, save_path.as_deref().unwrap_or(&source.path)))?;
    let rtc = read_optional(rtc_path.as_deref())
        .map_err(|error| file_error(&error, rtc_path.as_deref().unwrap_or(&source.path)))?;

    // Preflight power-on and the stored files before touching a running session.
    let preflight = GbaDesktop::open(
        params.clone(),
        bytes.clone(),
        save.as_deref(),
        rtc.as_deref(),
    )
    .map_err(|error| {
        refuse(Problem::new(
            error.to_string(),
            "Game Boy Advance preflight",
        ))
    })?;
    let claim_refusal = preflight.session().claim_refusal();

    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| file_error(&error, &source.path))?;

    let files = GameFiles {
        save: save_path
            .clone()
            .unwrap_or_else(|| saves_dir.join(format!("gba-{key}.sav"))),
        slots: slot_paths(&folders.path(DataFolder::States, config), &key),
        notice: None,
    };
    let board = build_board_status(resolution, &cartridge, params.bios.is_open());
    let save_enabled = save_path.is_some();
    let (symbols, symbol_diagnostics) = if source.member.is_none() {
        symbol_sidecars(&source.path)
    } else {
        (GbaSymbols::default(), Vec::new())
    };
    let start = GbaStart {
        params,
        save_path,
        rtc_path,
        ereader: cartridge.profile.ereader.is_some(),
        game_id: top_content::gba::header(&bytes)
            .map(|header| u32::from_le_bytes(header.game_code)),
        claim_refusal,
        sensors: cartridge.profile.sensors,
        symbols: Arc::new(symbols),
        symbol_diagnostics,
    };

    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Gba(Box::new(start)),
        save_enabled,
        bytes,
    })
}

/// Stage a `.mb` image: no cartridge board, battery or clock.
fn stage_multiboot(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
    params: GbaLaunchParams,
) -> Result<Staged, Refusal> {
    let preflight =
        GbaDesktop::open(params.clone(), bytes.clone(), None, None).map_err(|error| {
            Refusal::new(
                &source,
                Some(key.clone()),
                Problem::new(error.to_string(), "Game Boy Advance preflight"),
            )
        })?;
    let claim_refusal = preflight.session().claim_refusal();
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| {
            Refusal::new(
                &source,
                Some(key.clone()),
                load_error::from_start(&error, &source.path),
            )
        })?;
    let files = GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(format!("gba-{key}.sav")),
        slots: slot_paths(&folders.path(DataFolder::States, config), &key),
        notice: None,
    };
    let mut board = system_status(resolution);
    board.short = "GBA · Multiboot".into();
    board.full = format!(
        "Multiboot image loaded directly, without a cable. {} BIOS.",
        if params.bios.is_open() {
            "Open"
        } else {
            "Stock"
        }
    );
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Gba(Box::new(GbaStart {
            params,
            save_path: None,
            rtc_path: None,
            ereader: false,
            game_id: None,
            claim_refusal,
            sensors: GbaSensors::default(),
            symbols: Arc::new(GbaSymbols::default()),
            symbol_diagnostics: Vec::new(),
        })),
        save_enabled: false,
        bytes,
    })
}

fn build_board_status(
    resolution: top_content::FamilyResolution,
    cartridge: &GbaCartridge,
    open_bios: bool,
) -> BoardStatus {
    let mut status = system_status(resolution);
    status.short = format!("GBA · {}", rt::save_label(cartridge.profile.save.hardware));
    status.full = format!(
        "{}. {} BIOS.",
        rt::board_label(&cartridge.profile),
        if open_bios { "Open" } else { "Stock" }
    );
    status
}

/// Cartridge summary for the Game settings → Cartridge page and library sidebar.
pub(crate) fn cartridge_status(config: &Config, key: &str, bytes: &[u8]) -> (String, bool) {
    match rt::inspect_cartridge(bytes, board_overrides(config, key)) {
        Ok(cartridge) => (rt::board_label(&cartridge.profile), false),
        Err(error) => (error.to_string(), true),
    }
}

/// Save and savestate paths for a GBA library entry (sidebar Saves tab).
/// The battery name carries the chip, so the newest file for `key` is used.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let prefix = format!("gba-{key}-s0-");
    let battery = fs::read_dir(&saves)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_str().is_some_and(|name| {
                name.starts_with(&prefix)
                    && Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("sav"))
            })
        })
        .max_by_key(|entry| {
            entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
        })
        .map(|entry| entry.path());
    GameFiles {
        save: battery.unwrap_or_else(|| saves.join(format!("gba-{key}.sav"))),
        slots: slot_paths(&folders.path(DataFolder::States, config), key),
        notice: None,
    }
}

/// Start a headless GBA session from the same settings and board rules as the
/// desktop. The battery is read and written only under an explicit saves
/// folder. The cartridge clock is always the fixed one, so a script repeats.
///
/// # Errors
/// Returns BIOS, board, save-file or power-on refusals.
pub(crate) fn headless(
    config: &Config,
    key: &str,
    rom: Vec<u8>,
    saves_dir: Option<&Path>,
    kind: ImageKind,
) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let params = params(config, key, bios_dir, GbaClockStart::Fixed, kind)
        .map_err(|error| io::Error::other(Problem::gba_firmware(error).summary))?;
    let cartridge = match kind {
        ImageKind::Cartridge => Some(rt::inspect_cartridge(&rom, params.overrides)?),
        ImageKind::Multiboot => None,
    };
    let (save_path, rtc_path) = match (saves_dir, &cartridge) {
        (Some(dir), Some(cartridge)) => board_paths(dir, cartridge, GbaClockStart::Fixed),
        _ => (None, None),
    };
    GbaStart {
        params,
        save_path,
        rtc_path,
        // The runner has no card dialog, cheats or achievements.
        ereader: false,
        game_id: None,
        claim_refusal: None,
        sensors: cartridge.map_or_else(GbaSensors::default, |cartridge| cartridge.profile.sensors),
        symbols: Arc::default(),
        symbol_diagnostics: Vec::new(),
    }
    .spawn(
        top_runtime::MonotonicClock::default(),
        RuntimeOptions::default(),
        rom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::{Family, FamilyProvenance, FamilyResolution};
    use top_ui::game_list::System;

    /// The shape of a game key: a SHA-256 in hexadecimal.
    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A cartridge image with an SRAM marker and no real code.
    fn image() -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x200..0x209].copy_from_slice(b"SRAM_V113");
        rom
    }

    fn resolution() -> FamilyResolution {
        FamilyResolution {
            family: Family::GameBoyAdvance,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        }
    }

    fn staged(config: &Config, dir: &Path) -> Result<Staged, Refusal> {
        let path = dir.join("cart.gba");
        fs::write(&path, image()).unwrap();
        stage(
            config,
            &Folders::legacy(dir.to_path_buf()),
            Source::file(path),
            KEY.into(),
            image(),
            resolution(),
        )
    }

    #[test]
    fn a_missing_bios_stages_on_the_open_bios() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.options.insert(GBA_RTC_KEY.into(), "fixed".into());
        let Ok(staged) = staged(&config, dir.path()) else {
            panic!("the open BIOS is the default");
        };
        assert_eq!(staged.board.short, "GBA · SRAM 32 KiB");
        assert!(staged.board.full.ends_with("Open BIOS."));
        assert!(staged.save_enabled);
        assert!(
            staged
                .files
                .save
                .to_string_lossy()
                .ends_with("-s0-sram32k.sav")
        );
        assert!(staged.files.slots[0].ends_with(format!("gba-{KEY}.slot1.state")));
    }

    #[test]
    fn a_multiboot_image_stages_on_the_direct_preset_without_a_battery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.mb");
        fs::write(&path, image()).unwrap();
        let mut config = Config::default();
        config.options.insert(GBA_RTC_KEY.into(), "fixed".into());
        let Ok(staged) = stage(
            &config,
            &Folders::legacy(dir.path().to_path_buf()),
            Source::file(path),
            KEY.into(),
            image(),
            resolution(),
        ) else {
            panic!("a multiboot image runs on the open BIOS");
        };
        assert_eq!(staged.board.short, "GBA · Multiboot");
        assert!(!staged.save_enabled);
    }

    #[test]
    fn loose_cartridge_stages_sidecar_names_and_import_diagnostics() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("cart.elf"), b"broken file").unwrap();
        fs::write(
            dir.path().join("cart.gba.sym"),
            b"08000100 g 00000008 synthetic_label\n",
        )
        .unwrap();
        let mut config = Config::default();
        config.options.insert(GBA_RTC_KEY.into(), "fixed".into());
        let Ok(staged) = staged(&config, dir.path()) else {
            panic!("symbol diagnostics must not refuse launch");
        };
        let (symbols, diagnostics) = staged.gba_symbols().unwrap();
        assert_eq!(symbols.lookup("synthetic_label"), Some(0x0800_0100));
        assert_eq!(
            symbols.entries().next(),
            Some(("synthetic_label", 0x0800_0100, "cart.gba.sym")),
        );
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].starts_with("cart.elf:"));
    }

    #[test]
    fn requiring_the_stock_bios_refuses_and_points_to_the_bios_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.options.insert(GBA_BIOS_KEY.into(), "stock".into());
        let Err(refusal) = staged(&config, dir.path()) else {
            panic!("stock must refuse without a dump");
        };
        assert!(refusal.problem.firmware);
        assert_eq!(refusal.problem.firmware_system, Some(System::Gba));
    }

    #[test]
    fn the_local_calendar_converts_to_epoch_seconds() {
        let clock = top_platform_sdl::LocalClock {
            unix_seconds: 0,
            year: 2024,
            month: 3,
            day: 1,
            hour: 12,
            minute: 34,
            second: 56,
            weekday: 5,
        };
        // 2024-03-01T12:34:56Z, after a leap day.
        assert_eq!(epoch_seconds(&clock), 1_709_296_496);
    }
}
