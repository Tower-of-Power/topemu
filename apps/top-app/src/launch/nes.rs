// SPDX-License-Identifier: MPL-2.0
//! Starting a NES / Famicom cartridge through the shared staged loader
//! (`top_content::nes::resolve` / `top_runtime::nes`), with typed board
//! ambiguity resolution, confirmed `.sav` battery persistence, `.pal` import,
//! and live presentation/configuration settings (ADR-0005, ADR-0029 §§1.2–1.3, 6.2, 9).

use std::{
    fmt::Write as _,
    io,
    num::{NonZeroU8, NonZeroU64},
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Family, FamilyResolution, Source,
    firmware::Slot,
    nes::{
        self as content_nes,
        container::{HardwareFields, Header, OtherMedia},
        loader::{Load, LoadError, Provenance, ResolvedCartridge, UnsupportedConsole},
    },
};
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::nes::{NesMedia, from_movie},
    movie::BenchMovie,
    nes::{
        ExpansionAudioRouting, FDS_BIOS_LEN, FdsLoadError, NesBoardAmbiguity, NesBoardChoice,
        NesLaunch, NesLaunchError, NromPrgRamPolicy, build_nes_session_from_bytes,
        collect_non_stock_options, console_badge, detect_ambiguity, explicit_hardware_fields,
        fds_container_label, fds_side_labels, load_pal_file, mapper_label, region_badge,
        resolve_fds_bios, resolve_fds_bios_with_expected,
    },
};
use top_session::{
    NES_3D_KEY, NES_ASPECT_KEY, NES_CONSOLE_KEY, NES_JOYPAD, NES_NTSC_FILTER_KEY,
    NES_OVERSCAN_CROP_KEY, NES_PALETTE_FILE_KEY, NES_PALETTE_KEY, NES_PORT_KEYS,
    NES_POWER_ON_RAM_KEY, NES_REGION_KEY, NES_RUN_AHEAD_KEY, Nes3dView, NesAspectMode,
    NesBootOptions, NesConsoleChoice, NesCropPreset, NesCustomPalette, NesPaletteMode,
    NesPowerOnRamChoice, NesRegionChoice, NesSession, NtscFilter, nes_port_device_from_option,
};
use top_ui::{
    settings::{CartridgePage, DataFolder},
    shell::BoardSource,
};

use super::{
    BoardStatus, Launch, Refusal, Staged, read_save,
    replay::{Replays, refused},
    system_status,
};
use crate::{
    GameRuntime,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Ambiguous legacy iNES 1.0 board candidates waiting for an explicit user pick.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BoardChoicePrompt {
    pub key: String,
    pub ambiguity: NesBoardAmbiguity,
    pub candidates: Vec<NesBoardChoice>,
}

/// Staged NES / Famicom cartridge or FDS disk ready to spawn on the core thread.
pub(crate) struct NesStart {
    family: Family,
    bytes: Vec<u8>,
    canonical_payload: Vec<u8>,
    board_choice: NesBoardChoice,
    region: NesRegionChoice,
    console: NesConsoleChoice,
    power_on_ram: NesPowerOnRamChoice,
    expansion_routing: Option<ExpansionAudioRouting>,
    palette_mode: NesPaletteMode,
    custom_palette: Option<NesCustomPalette>,
    crop: NesCropPreset,
    filter: NtscFilter,
    aspect: NesAspectMode,
    stereo: Nes3dView,
    run_ahead: Option<NonZeroU8>,
    port_devices: [u32; 2],
    machine_altering_options: Vec<String>,
    console_badge: &'static str,
    region_badge: &'static str,
    expected_battery_len: Option<usize>,
    fds_bios: Option<[u8; FDS_BIOS_LEN]>,
    fds_bios_sha256: Option<[u8; 32]>,
    fds_bios_expected: Option<[u8; 32]>,
    fds_sides: Vec<String>,
    fds_write_protected: bool,
}

/// Read an effective NES setting (per-game override before global setting).
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// Saved explicit NES board override for `key`, or `Auto`.
pub(crate) fn saved_board_choice(config: &Config, key: &str) -> NesBoardChoice {
    config
        .game_boards
        .get(key)
        .and_then(|value| NesBoardChoice::parse(value))
        .unwrap_or(NesBoardChoice::Auto)
}

struct ResolvedSettings {
    board_choice: NesBoardChoice,
    region: NesRegionChoice,
    console: NesConsoleChoice,
    power_on_ram: NesPowerOnRamChoice,
    expansion_routing: Option<ExpansionAudioRouting>,
    palette_mode: NesPaletteMode,
    custom_palette: Option<NesCustomPalette>,
    crop: NesCropPreset,
    filter: NtscFilter,
    aspect: NesAspectMode,
    stereo: Nes3dView,
    run_ahead: Option<NonZeroU8>,
    port_devices: [u32; 2],
    machine_altering_options: Vec<String>,
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn resolve_settings(config: &Config, key: &str) -> Result<ResolvedSettings, Problem> {
    let board_choice = saved_board_choice(config, key);
    let region = option(config, key, NES_REGION_KEY)
        .and_then(NesRegionChoice::parse)
        .unwrap_or_default();
    let console = option(config, key, NES_CONSOLE_KEY)
        .and_then(NesConsoleChoice::parse)
        .unwrap_or_default();
    let power_on_ram = option(config, key, NES_POWER_ON_RAM_KEY)
        .and_then(NesPowerOnRamChoice::parse)
        .unwrap_or_default();
    let palette_mode = option(config, key, NES_PALETTE_KEY)
        .and_then(NesPaletteMode::parse)
        .unwrap_or_default();
    let custom_palette =
        match option(config, key, NES_PALETTE_FILE_KEY).filter(|path| !path.is_empty()) {
            Some(path) => match load_pal_file(std::path::Path::new(path)) {
                Ok((_, palette)) => Some(palette),
                Err(error) if palette_mode == NesPaletteMode::Custom => {
                    return Err(Problem::new(
                        format!("Could not load custom NES .pal palette '{path}': {error}"),
                        format!("{error:?}"),
                    ));
                }
                Err(_) => None,
            },
            None => None,
        };
    let crop = option(config, key, NES_OVERSCAN_CROP_KEY)
        .and_then(NesCropPreset::parse)
        .unwrap_or_default();
    let filter = match option(config, key, NES_NTSC_FILTER_KEY) {
        Some("composite") => NtscFilter::Composite,
        _ => NtscFilter::Off,
    };
    let aspect = match option(config, key, NES_ASPECT_KEY) {
        Some("pal-11-8") => NesAspectMode::Pal11By8,
        Some("square") => NesAspectMode::Square,
        _ => NesAspectMode::NativePar,
    };
    let run_ahead = match option(config, key, NES_RUN_AHEAD_KEY) {
        Some("1") => NonZeroU8::new(1),
        Some("2") => NonZeroU8::new(2),
        _ => None,
    };
    let port_devices = std::array::from_fn(|port| {
        option(config, key, NES_PORT_KEYS[port])
            .and_then(nes_port_device_from_option)
            .unwrap_or(NES_JOYPAD)
    });
    let (expansion_routing, machine_altering_options) =
        collect_non_stock_options(|name| option(config, key, name));
    Ok(ResolvedSettings {
        board_choice,
        region,
        console,
        power_on_ram,
        expansion_routing,
        palette_mode,
        custom_palette,
        crop,
        filter,
        aspect,
        stereo: option(config, key, NES_3D_KEY)
            .and_then(Nes3dView::parse)
            .unwrap_or_default(),
        run_ahead,
        port_devices,
        machine_altering_options,
    })
}

fn build_launch<'a>(
    settings: &'a ResolvedSettings,
    initial_battery: Option<&'a [u8]>,
    require_ambiguity_resolution: bool,
) -> NesLaunch<'a> {
    NesLaunch {
        board_choice: settings.board_choice,
        region: settings.region,
        console: settings.console,
        power_on_ram: settings.power_on_ram,
        expansion_routing: settings.expansion_routing,
        nrom_prg_ram: NromPrgRamPolicy::HeaderOnly,
        palette_mode: settings.palette_mode,
        custom_palette: settings.custom_palette.clone(),
        crop: settings.crop,
        filter: settings.filter,
        aspect: settings.aspect,
        stereo: settings.stereo,
        run_ahead: settings.run_ahead,
        port_devices: settings.port_devices,
        initial_battery,
        patch_digests: &[],
        machine_altering_options: settings.machine_altering_options.clone(),
        claim: None,
        instance: NonZeroU64::MIN,
        require_ambiguity_resolution,
        ..NesLaunch::default()
    }
}

fn load_problem(error: &LoadError) -> Problem {
    match error {
        LoadError::UnsupportedConsole(UnsupportedConsole::VsSystem { .. }) => Problem::new(
            "Nintendo Vs. System arcade ROMs are not supported in this build (#315).",
            format!("{error:?}"),
        ),
        LoadError::UnsupportedConsole(UnsupportedConsole::PlayChoice10) => Problem::new(
            "Nintendo PlayChoice-10 arcade ROMs are not supported in this build (#316).",
            format!("{error:?}"),
        ),
        LoadError::UnsupportedBoard { mapper, submapper } => Problem::new(
            format!(
                "NES mapper {mapper} (submapper {submapper}) is not yet implemented in this build."
            ),
            format!("{error:?}"),
        ),
        LoadError::UnsupportedSubmapper { mapper, submapper } => Problem::new(
            format!("NES mapper {mapper} submapper {submapper} is not supported in this build."),
            format!("{error:?}"),
        ),
        LoadError::UnsupportedUnifBoard(board) => Problem::new(
            format!("UNIF board '{board}' is not supported in this build."),
            format!("{error:?}"),
        ),
        LoadError::ForeignUnidentified => {
            Problem::new(t!("error-nes-headerless"), format!("{error:?}"))
        }
        other => Problem::new(other.to_string(), format!("{other:?}")),
    }
}

const fn board_source_from_provenance(provenance: Provenance) -> BoardSource {
    match provenance {
        Provenance::Explicit => BoardSource::Explicit,
        Provenance::HashVerified { .. } => BoardSource::Catalogue,
        Provenance::CompatibilityException { .. } => BoardSource::Exception,
        Provenance::Nes2Header | Provenance::UnifBoard | Provenance::Ines1Header => {
            BoardSource::Header
        }
        Provenance::Inferred(_) | Provenance::Default => BoardSource::Unverified,
    }
}

fn board_status(cart: &ResolvedCartridge<'_>, resolution: FamilyResolution) -> BoardStatus {
    let mapper = cart.board.mapper.value;
    let submapper = cart.board.submapper.value;
    let name = mapper_label(mapper, submapper);
    let console = console_badge(cart);
    let region = region_badge(cart);
    let short = format!("{name} · {console} ({region})");
    let mut full = format!(
        "{name} (Mapper {mapper}.{submapper}, {}) · {console} ({region}).",
        cart.board.mapper.provenance.label(),
    );
    if let Some(battery) = cart.battery_ram() {
        let _ = write!(full, " {} KiB battery RAM.", battery.key().bytes / 1024);
    }
    if resolution.provenance == top_content::FamilyProvenance::Explicit {
        let system = system_status(resolution);
        full.push(' ');
        full.push_str(&system.full);
    }
    BoardStatus {
        short,
        full,
        source: board_source_from_provenance(cart.board.mapper.provenance),
        sms_profile: None,
    }
}

fn side_summary(sides: usize) -> String {
    if sides == 1 {
        "1 side".into()
    } else {
        format!("{sides} sides")
    }
}

/// Stage a NES / Famicom cartridge or Famicom Disk System image for desktop
/// launch through the shared D6 pipeline.
#[allow(clippy::too_many_lines)] // Keep staged resolution, ambiguity prompt, and save preflight transactional.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    if resolution.family == Family::Fds {
        return stage_fds_with_expected(config, folders, source, key, bytes, resolution, None);
    }
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let settings = resolve_settings(config, &key).map_err(&refuse)?;
    let launch_params = build_launch(&settings, None, true);
    let explicit = explicit_hardware_fields(&launch_params);
    let resolved =
        content_nes::resolve(&bytes, &explicit).map_err(|error| refuse(load_problem(&error)))?;
    let cart = match resolved.media {
        Load::Cartridge(cart) => cart,
        Load::Other(OtherMedia::Disk { .. }) => {
            return Err(refuse(Problem::new(
                "This file is a Famicom Disk System disk image. Open it as Famicom Disk System.",
                "Load::Other(OtherMedia::Disk)",
            )));
        }
        Load::Other(other) => {
            return Err(refuse(Problem::new(
                "This file is not an executable NES / Famicom cartridge.",
                format!("Load::Other({other:?})"),
            )));
        }
    };

    if let Some(ambiguity) = detect_ambiguity(&cart, settings.board_choice) {
        return Err(Refusal {
            locator: Box::new(source.into()),
            key: Some(key.clone()),
            choose_system: false,
            disc_choice: None,
            lynx_geometry: None,
            libretro_choice: None,
            a5200_scheme: None,
            a8_type: None,
            nes_board: Some(Box::new(BoardChoicePrompt {
                key,
                ambiguity,
                candidates: ambiguity.candidates().to_vec(),
            })),
            pce_order: None,
            a7800_board: None,
            problem: Box::new(Problem::new(
                "This legacy iNES 1.0 cartridge matches more than one board wiring. Choose its board to start it.",
                ambiguity.reason(),
            )),
        });
    }

    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let battery_region = cart.battery_ram();
    let save = battery_region.map_or_else(
        || saves.join(format!("nes-{key}.sav")),
        |region| content_nes::battery_path(&saves, region),
    );
    let slots = std::array::from_fn(|i| states.join(format!("nes-{key}.slot{}.state", i + 1)));
    let files = GameFiles {
        save,
        slots,
        notice: None,
    };
    let save_enabled = battery_region.is_some();
    let expected_battery_len = battery_region.map(|region| region.key().bytes);
    let on_disk = save_enabled
        .then(|| read_save(&files.save))
        .transpose()
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?
        .flatten();
    if let (Some(save), Some(expected)) = (&on_disk, expected_battery_len)
        && save.len() != expected
    {
        return Err(refuse(load_error::battery_size(
            &files.save,
            save.len(),
            expected,
        )));
    }

    // Preflight full session construction before touching any running session.
    let preflight = build_launch(&settings, on_disk.as_deref(), true);
    build_nes_session_from_bytes(&bytes, &preflight).map_err(|error| match error {
        NesLaunchError::Load(err) => refuse(load_problem(&err)),
        other => refuse(Problem::new(other.to_string(), format!("{other:?}"))),
    })?;

    let board = board_status(&cart, resolution);
    let console_badge = console_badge(&cart);
    let region_badge = region_badge(&cart);
    let mut canonical_payload = Vec::with_capacity(cart.chips.prg_len() + cart.chips.chr_len());
    for chip in cart.chips.prg.iter().chain(&cart.chips.chr) {
        canonical_payload.extend_from_slice(chip);
    }

    let start = NesStart {
        family: Family::Nes,
        bytes: bytes.clone(),
        canonical_payload,
        board_choice: settings.board_choice,
        region: settings.region,
        console: settings.console,
        power_on_ram: settings.power_on_ram,
        expansion_routing: settings.expansion_routing,
        palette_mode: settings.palette_mode,
        custom_palette: settings.custom_palette,
        crop: settings.crop,
        filter: settings.filter,
        aspect: settings.aspect,
        stereo: settings.stereo,
        run_ahead: settings.run_ahead,
        port_devices: settings.port_devices,
        machine_altering_options: settings.machine_altering_options,
        console_badge,
        region_badge,
        expected_battery_len,
        fds_bios: None,
        fds_bios_sha256: None,
        fds_bios_expected: None,
        fds_sides: Vec::new(),
        fds_write_protected: false,
    };

    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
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
        family: Family::Nes,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Nes(Box::new(start)),
        save_enabled,
        bytes,
    })
}

#[cfg(test)]
pub(crate) fn stage_fds_for_test(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    expected_bios_sha256: [u8; 32],
) -> Result<Staged, Refusal> {
    stage_fds_with_expected(
        config,
        folders,
        source,
        key,
        bytes,
        FamilyResolution {
            family: Family::Fds,
            provenance: top_content::FamilyProvenance::Header,
            conflicting_hints: false,
        },
        Some(expected_bios_sha256),
    )
}

#[allow(clippy::too_many_lines)] // Keep FDS container, BIOS, delta sidecar, and preflight transactional.
fn stage_fds_with_expected(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    expected_bios_sha256: Option<[u8; 32]>,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let settings = resolve_settings(config, &key).map_err(&refuse)?;
    let resolved = content_nes::resolve(&bytes, &HardwareFields::default())
        .map_err(|error| refuse(load_problem(&error)))?;
    let (kind, sides) = match resolved.media {
        Load::Other(OtherMedia::Disk { kind, sides }) => (kind, sides),
        Load::Cartridge(_) => {
            return Err(refuse(Problem::new(
                "This file is a NES / Famicom cartridge, not a Famicom Disk System disk image.",
                "Load::Cartridge",
            )));
        }
        Load::Other(other) => {
            return Err(refuse(Problem::new(
                "This file is not a valid Famicom Disk System disk image.",
                format!("Load::Other({other:?})"),
            )));
        }
    };

    let bios_dir = folders.path(DataFolder::Bios, config);
    let explicit_bios = crate::bios::path(config, Slot::FdsBios.key());
    let bios = match expected_bios_sha256 {
        Some(expected) => resolve_fds_bios_with_expected(explicit_bios, &bios_dir, expected),
        None => resolve_fds_bios(explicit_bios, &bios_dir),
    }
    .map_err(|error| refuse(Problem::fds_firmware(error)))?;

    let files = fds_save_files(folders, config, &key);
    let on_disk = read_save(&files.save)
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;

    let mut preflight = build_launch(&settings, None, false);
    preflight.fds_bios = Some(&bios.bytes);
    preflight.fds_bios_sha256 = expected_bios_sha256;
    preflight.fds_delta = on_disk.as_deref();
    preflight.fds_write_protected = false;
    build_nes_session_from_bytes(&bytes, &preflight).map_err(|error| match error {
        NesLaunchError::Load(err) => refuse(load_problem(&err)),
        NesLaunchError::Fds(FdsLoadError::InvalidDelta) => refuse(Problem::new(
            format!(
                "The FDS save delta at '{}' does not match this disk image.",
                files.save.display()
            ),
            format!("{error:?}"),
        )),
        NesLaunchError::Fds(FdsLoadError::InvalidDisk) => refuse(Problem::new(
            "This file is not a valid Famicom Disk System disk image.",
            format!("{error:?}"),
        )),
        other => refuse(Problem::new(other.to_string(), format!("{other:?}"))),
    })?;

    let side_text = side_summary(sides);
    let mut full = format!(
        "Famicom Disk System ({}, {side_text}) · Famicom (NTSC).",
        fds_container_label(kind),
    );
    if resolution.provenance == top_content::FamilyProvenance::Explicit {
        let system = system_status(resolution);
        full.push(' ');
        full.push_str(&system.full);
    }
    let board = BoardStatus {
        short: format!("FDS · {side_text}"),
        full,
        source: if resolution.provenance == top_content::FamilyProvenance::Explicit {
            BoardSource::Explicit
        } else {
            BoardSource::Header
        },
        sms_profile: None,
    };

    let start = NesStart {
        family: Family::Fds,
        bytes: bytes.clone(),
        canonical_payload: bytes.clone(),
        board_choice: settings.board_choice,
        region: settings.region,
        console: settings.console,
        power_on_ram: settings.power_on_ram,
        expansion_routing: settings.expansion_routing,
        palette_mode: settings.palette_mode,
        custom_palette: settings.custom_palette,
        crop: settings.crop,
        filter: settings.filter,
        aspect: settings.aspect,
        stereo: settings.stereo,
        run_ahead: settings.run_ahead,
        port_devices: settings.port_devices,
        machine_altering_options: settings.machine_altering_options,
        console_badge: "Famicom",
        region_badge: "NTSC",
        expected_battery_len: None,
        fds_bios: Some(bios.bytes),
        fds_bios_sha256: Some(bios.sha256),
        fds_bios_expected: expected_bios_sha256,
        fds_sides: fds_side_labels(sides),
        fds_write_protected: false,
    };

    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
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
        family: Family::Fds,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Nes(Box::new(start)),
        save_enabled: true,
        bytes,
    })
}

impl NesStart {
    pub(crate) fn canonical_payload(&self) -> &[u8] {
        &self.canonical_payload
    }

    pub(crate) fn fds_titles(&self) -> Option<&[String]> {
        (self.family == Family::Fds).then_some(self.fds_sides.as_slice())
    }

    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
    ) -> io::Result<GameRuntime> {
        let bytes = self.bytes.clone();
        let board_choice = self.board_choice;
        let region = self.region;
        let console = self.console;
        let power_on_ram = self.power_on_ram;
        let expansion_routing = self.expansion_routing;
        let palette_mode = self.palette_mode;
        let custom_palette = self.custom_palette.clone();
        let crop = self.crop;
        let filter = self.filter;
        let aspect = self.aspect;
        let stereo = self.stereo;
        let run_ahead = self.run_ahead;
        let port_devices = self.port_devices;
        let machine_altering_options = self.machine_altering_options.clone();
        let expected_battery_len = self.expected_battery_len;
        let fds_bios = self.fds_bios;
        let fds_bios_expected = self.fds_bios_expected;
        let fds_write_protected = self.fds_write_protected;
        Runtime::spawn_with(clock, save_path, options, move |save| {
            let (initial_battery, fds_delta) = if fds_bios.is_some() {
                (None, save)
            } else {
                if let (Some(save), Some(expected)) = (save, expected_battery_len)
                    && save.len() != expected
                {
                    return Err(io::Error::other(
                        "The battery save does not fit this NES cartridge.",
                    ));
                }
                (save, None)
            };
            let launch = NesLaunch {
                board_choice,
                region,
                console,
                power_on_ram,
                expansion_routing,
                nrom_prg_ram: NromPrgRamPolicy::HeaderOnly,
                palette_mode,
                custom_palette,
                crop,
                filter,
                aspect,
                stereo,
                run_ahead,
                port_devices,
                initial_battery,
                fds_bios: fds_bios.as_ref().map(<[u8; FDS_BIOS_LEN]>::as_slice),
                fds_bios_sha256: fds_bios_expected,
                fds_delta,
                fds_write_protected,
                patch_digests: &[],
                machine_altering_options,
                claim: None,
                instance: NonZeroU64::MIN,
                require_ambiguity_resolution: true,
                ..NesLaunch::default()
            };
            build_nes_session_from_bytes(&bytes, &launch)
                .map_err(|err| io::Error::other(err.to_string()))
        })
        .map(GameRuntime::new)
    }

    pub(crate) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        let mut info = crate::diagnostic_log::Media {
            system: self.family.label(),
            region: Some(format!("{} ({})", self.console_badge, self.region_badge)),
            ..crate::diagnostic_log::Media::default()
        };
        if let Some(sha256) = self.fds_bios_sha256 {
            info.firmware.push(crate::diagnostic_log::Firmware::sha256(
                "Famicom Disk System BIOS",
                &sha256,
            ));
        }
        info
    }
}

impl<C: Clock + Send + 'static> Replays<C> for NesStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        image: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let bios = self.fds_bios;
        let run_ahead = self.run_ahead.map_or(0, NonZeroU8::get);
        let picture = NesBootOptions {
            palette_mode: self.palette_mode,
            custom_palette: self.custom_palette.clone(),
            filter: self.filter,
            aspect: self.aspect,
            stereo: self.stereo,
            ..NesBootOptions::default()
        };
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = NesMedia {
                image: &image,
                bios: bios.as_ref().map_or(&[][..], |bios| &bios[..]),
            };
            let mut session = from_movie(&movie, media).map_err(refused)?;
            session.set_picture(&picture);
            session
                .set_run_ahead(run_ahead)
                .map_err(|error| io::Error::other(format!("{error:?}")))?;
            Ok(session)
        })
    }
}

/// Build a headless NES or FDS session through the exact same staged loader and
/// settings pipeline as desktop launches.
pub(crate) fn headless_session(config: &Config, key: &str, bytes: &[u8]) -> io::Result<NesSession> {
    let settings =
        resolve_settings(config, key).map_err(|problem| io::Error::other(problem.summary))?;
    let mut launch = build_launch(&settings, None, false);
    if let Ok(resolved) = content_nes::resolve(bytes, &HardwareFields::default())
        && matches!(resolved.media, Load::Other(OtherMedia::Disk { .. }))
    {
        let explicit_bios = crate::bios::path(config, Slot::FdsBios.key());
        let bios_dir =
            crate::bios::path(config, crate::bios::FOLDER).unwrap_or_else(|| Path::new(""));
        let bios = resolve_fds_bios(explicit_bios, bios_dir)
            .map_err(|err| io::Error::other(err.to_string()))?;
        launch.fds_bios = Some(&bios.bytes);
        return build_nes_session_from_bytes(bytes, &launch)
            .map_err(|err| io::Error::other(err.to_string()));
    }
    build_nes_session_from_bytes(bytes, &launch).map_err(|err| io::Error::other(err.to_string()))
}

/// Populate the Cartridge settings page for a NES / Famicom or FDS image.
pub(crate) fn cartridge_page(page: &mut CartridgePage, config: &Config, key: &str, bytes: &[u8]) {
    let chosen = saved_board_choice(config, key);
    let mut explicit = HardwareFields::default();
    chosen.apply(&mut explicit);
    match content_nes::resolve(bytes, &explicit) {
        Ok(res) => match res.media {
            Load::Cartridge(cart) => {
                page.choices = NesBoardChoice::ALL
                    .into_iter()
                    .map(|choice| (choice.key().to_owned(), choice.label().to_owned()))
                    .collect();
                chosen.key().clone_into(&mut page.selected);
                let mapper = cart.board.mapper.value;
                let submapper = cart.board.submapper.value;
                let name = mapper_label(mapper, submapper);
                let mut text = format!(
                    "{name} (Mapper {mapper}.{submapper}, {}) · {} ({}).",
                    cart.board.mapper.provenance.label(),
                    console_badge(&cart),
                    region_badge(&cart),
                );
                if let Some(ambiguity) = detect_ambiguity(&cart, chosen) {
                    text.push(' ');
                    text.push_str(ambiguity.reason());
                    text.push('.');
                }
                page.in_use = text;
                page.problem = false;
            }
            Load::Other(OtherMedia::Disk { kind, sides }) => {
                page.choices.clear();
                page.selected.clear();
                page.in_use = format!(
                    "Famicom Disk System ({}, {}) · Famicom (NTSC).",
                    fds_container_label(kind),
                    side_summary(sides),
                );
                page.problem = false;
            }
            Load::Other(_) => {
                page.choices.clear();
                page.selected.clear();
                page.in_use = "Not an executable NES cartridge or FDS disk image.".into();
                page.problem = true;
            }
        },
        Err(error) => {
            page.choices = NesBoardChoice::ALL
                .into_iter()
                .map(|choice| (choice.key().to_owned(), choice.label().to_owned()))
                .collect();
            chosen.key().clone_into(&mut page.selected);
            page.in_use = load_problem(&error).summary;
            page.problem = true;
        }
    }
}

/// Short board summary shown in the library details Technical section.
pub(crate) fn describe_board_short(config: &Config, key: &str, bytes: &[u8]) -> Option<String> {
    let chosen = saved_board_choice(config, key);
    let mut explicit = HardwareFields::default();
    chosen.apply(&mut explicit);
    let Load::Cartridge(cart) = content_nes::resolve(bytes, &explicit).ok()?.media else {
        return None;
    };
    let mapper = cart.board.mapper.value;
    let submapper = cart.board.submapper.value;
    Some(format!(
        "{} (Mapper {mapper}.{submapper}) · {} ({})",
        mapper_label(mapper, submapper),
        console_badge(&cart),
        region_badge(&cart),
    ))
}

/// Short disk summary shown in the library details Technical section for FDS images.
pub(crate) fn describe_fds_board_short(bytes: &[u8]) -> Option<String> {
    let Load::Other(OtherMedia::Disk { kind, sides }) =
        content_nes::resolve(bytes, &HardwareFields::default())
            .ok()?
            .media
    else {
        return None;
    };
    Some(format!(
        "Famicom Disk System ({}, {}) · Famicom (NTSC)",
        fds_container_label(kind),
        side_summary(sides),
    ))
}

/// Extract library console/region badges and optional UNIF title using the shared loader.
#[expect(
    clippy::type_complexity,
    reason = "Two optional badges and an optional title, read once."
)]
pub(crate) fn inspect_library_entry(
    bytes: &[u8],
) -> Result<(Option<&'static str>, Option<&'static str>, Option<String>), LoadError> {
    let resolved = content_nes::resolve(bytes, &HardwareFields::default())?;
    let Load::Cartridge(cart) = resolved.media else {
        return Err(LoadError::ForeignUnidentified);
    };
    let title = match &cart.header {
        Some(Header::Unif(unif)) => unif.title.map(ToOwned::to_owned),
        _ => None,
    };
    Ok((Some(console_badge(&cart)), Some(region_badge(&cart)), title))
}

/// Validate an FDS library entry (`.fds` / `.qd`) through the shared container
/// resolver and supply Famicom/NTSC metadata badges.
pub(crate) fn inspect_fds_library_entry(
    bytes: &[u8],
) -> Result<(Option<&'static str>, Option<&'static str>), LoadError> {
    let resolved = content_nes::resolve(bytes, &HardwareFields::default())?;
    let Load::Other(OtherMedia::Disk { .. }) = resolved.media else {
        return Err(LoadError::ForeignUnidentified);
    };
    Ok((Some("Famicom"), Some("NTSC")))
}

/// Save/state paths for NES library details Saves tab.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("nes-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("nes-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// Delta sidecar and state paths for FDS library details Saves tab.
pub(crate) fn fds_save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("fds-{key}.fdsd")),
        slots: std::array::from_fn(|i| states.join(format!("fds-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}
