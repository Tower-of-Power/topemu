// SPDX-License-Identifier: MPL-2.0
//! Starting a Super Nintendo / Super Famicom cartridge (ADR-0028 §§7–8).
//!
//! Both desktop and headless loaders resolve SNES images through the shared D8
//! pipeline in [`top_runtime::snes`]. Machine-defining settings (`snes.region`,
//! `snes.board`, `snes.ipl`) are read at boot and take effect on the next
//! launch; `snes.port2` and `snes.run_ahead` apply live without restarting.
use std::{
    fs, io,
    num::{NonZeroU8, NonZeroU64},
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Family, FamilyResolution, Source,
    firmware::{
        images,
        snes::chips::{
            ChipFirmware, ChipFirmwareError, ChipFolder, ChipRom, read_chip, resolve_chip,
        },
    },
    snes::{
        BoardProfile, CopierHeaderKind, HeaderLocation, Mapper, SnesLoadOptions, SnesLoaderKind,
        SnesResolvedContent, SnesXbandFingerprints, SramKind, XBAND_SRAM_BYTES,
        XbandFirmwareProfile, XbandFirmwareSpec, identify_snes_xband, normalize_layout,
        read_snes_xband_game, score_headers,
    },
};
use top_host_api::clock::CivilTime;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::snes::{SnesMedia, from_movie, needs_ipl},
    movie::BenchMovie,
    snes::{
        Board, BootMode, IplRequest, PowerOnPolicy, SNES_RTC_KEY, SnesLaunch, SnesRtcStart,
        SnesXbandLaunch, build_snes_session, build_snes_session_with_rtc, build_snes_xband_session,
        cartridge_rtc, identify_snes_xband_sha256, resolve_snes_for_loader, start_rtc,
    },
};
use top_session::{
    SNES_BOARD_KEY, SNES_IPL_KEY, SNES_PORT_KEYS, SNES_PORT2_KEY, SNES_REGION_KEY,
    SNES_RUN_AHEAD_KEY, SNES_XBAND_OFFLINE_MODEM_KEY, SnesPeripheral, SnesSaveKey, SnesSession,
    snes_peripheral_from_option,
};
use top_ui::{
    game_list::System,
    settings::{BiosRow, CartridgePage, DataFolder},
    shell::BoardSource,
};

use super::{
    BoardStatus, Launch, Refusal, Staged, clock, read_save,
    replay::{Replays, refused},
    system_status,
};
use crate::{
    GameRuntime,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SnesRegion {
    NtscU,
    NtscJ,
    Pal,
}

impl SnesRegion {
    const fn is_pal(self) -> bool {
        matches!(self, Self::Pal)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::NtscU => "NTSC-U",
            Self::NtscJ => "NTSC-J",
            Self::Pal => "PAL",
        }
    }
}

struct ResolvedSettings {
    board: Board,
    region_label: &'static str,
    stock_ipl: Option<[u8; 64]>,
    peripherals: [SnesPeripheral; 2],
    xband_keyboard_port2: bool,
    xband_offline_modem: bool,
    run_ahead: Option<NonZeroU8>,
}

/// Verified stock SNES XBAND modem image staged for game insertion.
pub(crate) struct SnesXbandModem {
    pub(crate) spec: &'static XbandFirmwareSpec,
    pub(crate) rom: Box<[u8]>,
    copier_header: CopierHeaderKind,
}

/// Fitted pass-through SNES game staged beneath an SNES XBAND modem.
pub(crate) struct SnesXbandGame {
    pub(crate) mounted: super::xband::Mounted,
    pub(crate) resolved: SnesResolvedContent,
    pub(crate) save: Option<PathBuf>,
}

/// A staged SNES cartridge ready to spawn on the core thread.
pub(crate) struct SnesStart {
    pub(crate) resolved: Option<SnesResolvedContent>,
    pub(crate) xband_modem: Option<SnesXbandModem>,
    pub(crate) xband: Option<SnesXbandGame>,
    board: Board,
    region_label: &'static str,
    stock_ipl: Option<[u8; 64]>,
    /// The images of the chip on the cartridge.
    chip: Option<ChipFirmware>,
    peripherals: [SnesPeripheral; 2],
    xband_keyboard_port2: bool,
    xband_offline_modem: bool,
    rtc_path: Option<PathBuf>,
    fixed_clock: Option<CivilTime>,
    run_ahead: Option<NonZeroU8>,
}

/// Read a game-specific SNES setting, falling back to the global setting.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn infer_region(resolved: &SnesResolvedContent) -> SnesRegion {
    let target = match resolved.board.mapper {
        Mapper::LoRom { .. }
        | Mapper::Sa1 { .. }
        | Mapper::SuperFx { .. }
        | Mapper::Cx4 { .. }
        | Mapper::St018
        | Mapper::Bsx { .. }
        | Mapper::SufamiTurbo { .. }
        | Mapper::Sgb { .. }
        | Mapper::Sdd1
        | Mapper::Obc1 { .. } => HeaderLocation::LoRom,
        Mapper::HiRom | Mapper::Spc7110 { .. } => HeaderLocation::HiRom,
        Mapper::ExHiRom | Mapper::SharpRtc => HeaderLocation::ExHiRom,
    };
    let headers = score_headers(&resolved.rom);
    let best = headers
        .iter()
        .find(|header| header.location == target)
        .or_else(|| headers.iter().max_by_key(|header| header.score));
    match best.map(|header| header.destination) {
        Some(0x00) => SnesRegion::NtscJ,
        Some(0x02..=0x0A | 0x11) => SnesRegion::Pal,
        _ => SnesRegion::NtscU,
    }
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn resolve_settings(
    config: &Config,
    key: &str,
    default_region: SnesRegion,
    default_bios: Option<&Path>,
) -> Result<ResolvedSettings, Problem> {
    let region = match option(config, key, SNES_REGION_KEY) {
        Some("ntsc-j") => SnesRegion::NtscJ,
        Some("pal") => SnesRegion::Pal,
        Some("ntsc-u") => SnesRegion::NtscU,
        _ => default_region,
    };
    let board = option(config, key, SNES_BOARD_KEY)
        .filter(|value| *value != "auto")
        .and_then(Board::parse)
        .unwrap_or(if region.is_pal() {
            Board::Pal3Chip213
        } else {
            Board::Ntsc3Chip213
        });
    let region_label = if board.pal() {
        SnesRegion::Pal.label()
    } else if region == SnesRegion::NtscJ {
        SnesRegion::NtscJ.label()
    } else {
        SnesRegion::NtscU.label()
    };
    let want_stock_ipl = option(config, key, SNES_IPL_KEY) == Some("stock-ipl");
    let stock_ipl = if want_stock_ipl {
        match crate::bios::snes_stock_ipl(config, default_bios) {
            Ok(Some(bytes)) => Some(bytes),
            Ok(None) => {
                let mut problem = Problem::new(
                    "SNES stock S-SMP IPL ROM (snes-smp-ipl) was not found. Install the verified 64-byte dump in Settings → BIOS, or switch S-SMP IPL firmware to Built-in open IPL in this game's settings.",
                    "Missing verified 64-byte snes-smp-ipl (SHA-1 97e352553e94242ae823547cd853eecda55c20f0).",
                );
                problem.firmware = true;
                problem.firmware_system = Some(System::Snes);
                return Err(problem);
            }
            Err(error) => {
                let mut problem = Problem::new(
                    format!(
                        "TopEmu could not use the SNES stock S-SMP IPL ROM. Check the file in Settings → BIOS, or switch to Built-in open IPL. {error}"
                    ),
                    error.to_string(),
                );
                problem.firmware = true;
                problem.firmware_system = Some(System::Snes);
                return Err(problem);
            }
        }
    } else {
        None
    };
    let peripherals = [0, 1].map(|port| {
        option(config, key, SNES_PORT_KEYS[port])
            .and_then(|value| snes_peripheral_from_option(port, value))
            .unwrap_or_default()
    });
    let xband_keyboard_port2 = option(config, key, SNES_PORT2_KEY) == Some("xband-keyboard");
    let xband_offline_modem = option(config, key, SNES_XBAND_OFFLINE_MODEM_KEY) != Some("off");
    let run_ahead = match option(config, key, SNES_RUN_AHEAD_KEY) {
        Some("1") => NonZeroU8::new(1),
        Some("2") => NonZeroU8::new(2),
        _ => None,
    };
    Ok(ResolvedSettings {
        board,
        region_label,
        stock_ipl,
        peripherals,
        xband_keyboard_port2,
        xband_offline_modem,
        run_ahead,
    })
}

/// The images of the chip on the cartridge, from the file chosen in the
/// settings or from the BIOS folder. `None` for a cartridge that needs none.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn chip_firmware(
    config: &Config,
    resolved: &SnesResolvedContent,
    default_bios: Option<&Path>,
) -> Result<Option<ChipFirmware>, Problem> {
    let Some(chip) = ChipRom::of(&resolved.board) else {
        return Ok(None);
    };
    let chosen = crate::bios::path(config, chip.key());
    let folder = crate::bios::path(config, crate::bios::FOLDER).or(default_bios);
    match resolve_chip(chip, chosen, folder) {
        Ok(found) => Ok(Some(found.firmware)),
        Err(error) => {
            let mut problem = Problem::new(
                format!(
                    "This game needs the firmware of the {} chip. {error} See Settings → BIOS.",
                    chip.name()
                ),
                format!("{error:?}"),
            );
            problem.firmware = true;
            problem.firmware_system = Some(System::Snes);
            Err(problem)
        }
    }
}

/// One row for each cartridge chip that needs images.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; ChipRom::ALL.len()] {
    let chips = ChipFolder::scan(folder);
    ChipRom::ALL.map(|chip| {
        let key = chip.key();
        let detail = format!(
            "Needed only by Super Nintendo games with the {} chip: {}.",
            chip.name(),
            chip.files()
        );
        let found = match crate::bios::path(config, key) {
            Some(path) => read_chip(chip, path),
            None => chips.firmware(chip),
        };
        let (status, warning) = match found {
            Ok(found) => {
                let files: Vec<_> = found.files.iter().map(|path| images::label(path)).collect();
                (format!("{} · Verified", files.join(" + ")), false)
            }
            Err(ChipFirmwareError::Missing { .. }) => (format!("Missing · {detail}"), false),
            Err(error) => (error.to_string(), true),
        };
        BiosRow {
            key,
            label: chip.label(),
            status,
            detail,
            overridden: config.bios.contains_key(key),
            warning,
            alternative_boot: None,
            candidates: Vec::new(),
        }
    })
}

/// Check the file the player chose for `chip`.
pub(crate) fn inspect_chip(chip: ChipRom, path: &Path) -> io::Result<()> {
    read_chip(chip, path)
        .map(|_| ())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The wiring of the board, with the NEC DSP on it.
fn board_name(board: &BoardProfile) -> String {
    let mapper = mapper_name(board.mapper);
    match board.nec {
        Some(part) => format!("{mapper} + {}", part.chip.name()),
        None => mapper.into(),
    }
}

const fn mapper_name(mapper: Mapper) -> &'static str {
    match mapper {
        Mapper::LoRom { .. } => "LoROM",
        Mapper::HiRom => "HiROM",
        Mapper::ExHiRom => "ExHiROM",
        Mapper::Sa1 { .. } => "SA-1",
        Mapper::SuperFx { .. } => "Super FX",
        Mapper::Cx4 { .. } => "Cx4",
        Mapper::St018 => "ST018",
        Mapper::Bsx { .. } => "BS-X Satellaview",
        Mapper::SufamiTurbo { .. } => "Sufami Turbo",
        Mapper::Sgb { sgb2: false } => "Super Game Boy",
        Mapper::Sgb { sgb2: true } => "Super Game Boy 2",
        Mapper::Sdd1 => "S-DD1",
        Mapper::Spc7110 { rtc: false } => "SPC7110",
        Mapper::Spc7110 { rtc: true } => "SPC7110 + RTC-4513",
        Mapper::Obc1 { .. } => "OBC1",
        Mapper::SharpRtc => "ExHiROM + S-RTC",
    }
}

fn sram_label(sram: SramKind) -> String {
    match sram {
        SramKind::None => "no SRAM".into(),
        SramKind::Volatile(bytes) => format!("{} KiB volatile RAM", bytes / 1024),
        SramKind::Battery(bytes) => format!("{} KiB battery SRAM", bytes / 1024),
    }
}

const fn copier_note(copier: CopierHeaderKind) -> Option<&'static str> {
    match copier {
        CopierHeaderKind::None => None,
        CopierHeaderKind::Zero512 => Some("512-byte zero copier prefix stripped"),
        CopierHeaderKind::FfeSwc { .. } => Some("512-byte SWC/FFE copier prefix stripped"),
        CopierHeaderKind::Fig { .. } => Some("512-byte FIG copier prefix stripped"),
        CopierHeaderKind::GameDoctorSf3 => Some("512-byte Game Doctor SF 3 prefix stripped"),
        CopierHeaderKind::SuperUfo => Some("512-byte Super UFO prefix stripped"),
        CopierHeaderKind::Explicit512 => Some("512-byte copier prefix stripped"),
    }
}

fn load_options(source: &Source) -> SnesLoadOptions {
    SnesLoadOptions {
        file_name: source
            .game_path()
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    }
}

fn board_status(
    resolved: &SnesResolvedContent,
    settings: &ResolvedSettings,
    resolution: FamilyResolution,
) -> BoardStatus {
    let mapper = board_name(&resolved.board);
    let speed = if resolved.board.fast_rom {
        "FastROM"
    } else {
        "SlowROM"
    };
    let ipl = if settings.stock_ipl.is_some() {
        "Stock IPL"
    } else {
        "Open IPL"
    };
    let short = format!("{mapper} · {}", settings.board.name());
    let mut full = format!(
        "{mapper} ({speed}), {} · {} ({}, {ipl}).",
        sram_label(resolved.board.sram),
        settings.board.name(),
        settings.region_label,
    );
    if let Some(note) = copier_note(resolved.copier_header) {
        full.push(' ');
        full.push_str(note);
        full.push('.');
    }
    if resolution.provenance == top_content::FamilyProvenance::Explicit {
        let system = system_status(resolution);
        full.push(' ');
        full.push_str(&system.full);
    }
    BoardStatus {
        short,
        full,
        source: BoardSource::Header,
        sms_profile: None,
    }
}

const fn xband_profile_label(profile: XbandFirmwareProfile) -> &'static str {
    match profile {
        XbandFirmwareProfile::UsaV101 => "XBAND (USA v1.0.1)",
        XbandFirmwareProfile::Japan => "XBAND (Japan)",
    }
}

fn xband_board_status(
    spec: &XbandFirmwareSpec,
    copier: CopierHeaderKind,
    settings: &ResolvedSettings,
    game: Option<&SnesResolvedContent>,
) -> BoardStatus {
    let label = xband_profile_label(spec.profile);
    let ipl = if settings.stock_ipl.is_some() {
        "Stock IPL"
    } else {
        "Open IPL"
    };
    let short = format!("{label} · {}", settings.board.name());
    let mut full = format!(
        "SNES {label}, {} MiB ROM, 64 KiB battery SRAM · {} ({}, {ipl}).",
        spec.bytes / (1024 * 1024),
        settings.board.name(),
        settings.region_label,
    );
    if let Some(game) = game {
        use std::fmt::Write as _;
        let mapper = board_name(&game.board);
        let _ = write!(
            full,
            " Fitted game: {mapper}, {}.",
            sram_label(game.board.sram)
        );
    }
    if let Some(note) = copier_note(copier) {
        full.push(' ');
        full.push_str(note);
        full.push('.');
    }
    BoardStatus {
        short,
        full,
        source: BoardSource::Header,
        sms_profile: None,
    }
}

/// Stage a SNES cartridge for desktop launch through the shared D8 pipeline.
#[allow(clippy::too_many_lines)] // Handles both standalone SNES cartridges and XBAND modems.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let ext = source.game_path().extension().and_then(|e| e.to_str());
    if let Some((normalized, spec)) = identify_snes_xband(&bytes, ext) {
        let default_region = match spec.profile {
            XbandFirmwareProfile::UsaV101 => SnesRegion::NtscU,
            XbandFirmwareProfile::Japan => SnesRegion::NtscJ,
        };
        let settings =
            resolve_settings(config, &key, default_region, Some(&folders.default_bios()))
                .map_err(&refuse)?;
        let xband_save_key = SnesSaveKey {
            normalized_prg_sha256: spec.sha256,
            sram_bytes: XBAND_SRAM_BYTES,
            mapper_family: 0x7c | spec.profile.identity(),
        };
        let save = saves.join(xband_save_key.filename());
        let slots = std::array::from_fn(|i| states.join(format!("snes-{key}.slot{}.state", i + 1)));
        let files = GameFiles {
            save,
            slots,
            notice: None,
        };
        let on_disk = read_save(&files.save)
            .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;
        if let Some(save) = &on_disk
            && save.len() != XBAND_SRAM_BYTES
        {
            return Err(refuse(load_error::battery_size(
                &files.save,
                save.len(),
                XBAND_SRAM_BYTES,
            )));
        }
        let board = xband_board_status(spec, normalized.copier, &settings, None);
        let start = SnesStart {
            resolved: None,
            xband_modem: Some(SnesXbandModem {
                spec,
                rom: normalized.prg.into_boxed_slice(),
                copier_header: normalized.copier,
            }),
            xband: None,
            rtc_path: None,
            fixed_clock: None,
            board: settings.board,
            region_label: settings.region_label,
            stock_ipl: settings.stock_ipl,
            chip: None,
            peripherals: settings.peripherals,
            xband_keyboard_port2: settings.xband_keyboard_port2,
            xband_offline_modem: settings.xband_offline_modem,
            run_ahead: settings.run_ahead,
        };
        return Ok(Staged {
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
            family: Family::Snes,
            disc_targets: Vec::new(),
            machine_key: None,
            launch: Launch::Snes(Box::new(start)),
            save_enabled: true,
            bytes,
        });
    }
    let opts = load_options(&source);
    let resolved = resolve_snes_for_loader(&bytes, &opts, SnesLoaderKind::Desktop)
        .map_err(|error| refuse(Problem::new(error.to_string(), format!("{error:?}"))))?;
    let settings = resolve_settings(
        config,
        &key,
        infer_region(&resolved),
        Some(&folders.default_bios()),
    )
    .map_err(&refuse)?;
    let chip = chip_firmware(config, &resolved, Some(&folders.default_bios())).map_err(&refuse)?;
    let save = resolved.save_key.map_or_else(
        || saves.join(format!("snes-{key}.srm")),
        |save_key| saves.join(save_key.filename()),
    );
    let slots = std::array::from_fn(|i| states.join(format!("snes-{key}.slot{}.state", i + 1)));
    let files = GameFiles {
        save,
        slots,
        notice: None,
    };
    let save_enabled = resolved.board.sram.is_battery();
    let on_disk = save_enabled
        .then(|| read_save(&files.save))
        .transpose()
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?
        .flatten();
    if let Some(save) = &on_disk
        && save.len() != resolved.board.sram.bytes()
    {
        return Err(refuse(load_error::battery_size(
            &files.save,
            save.len(),
            resolved.board.sram.bytes(),
        )));
    }
    let launch = SnesLaunch {
        board: settings.board,
        power: PowerOnPolicy::Zeroed,
        instance: NonZeroU64::MIN,
        ipl: match settings.stock_ipl.as_ref() {
            Some(rom) => IplRequest::StockIpl(Some(rom)),
            None => IplRequest::OpenIpl,
        },
        mode: BootMode::Play,
        peripherals: settings.peripherals,
        initial_sram: on_disk.as_deref(),
        chip: chip.as_ref(),
        machine_altering_options: Vec::new(),
    };
    build_snes_session(&resolved, &launch).map_err(|error| {
        refuse(Problem::new(
            format!("Could not start this Super Nintendo cartridge: {error:?}"),
            format!("{error:?}"),
        ))
    })?;
    let board = board_status(&resolved, &settings, resolution);
    let rtc_path = cartridge_rtc(resolved.board.mapper).map(|_| files.save.with_extension("rtc"));
    let fixed_clock = clock::fixed(config, &key, SNES_RTC_KEY, Family::Snes);
    let start = SnesStart {
        resolved: Some(resolved),
        xband_modem: None,
        xband: None,
        rtc_path,
        fixed_clock,
        board: settings.board,
        region_label: settings.region_label,
        stock_ipl: settings.stock_ipl,
        chip,
        peripherals: settings.peripherals,
        xband_keyboard_port2: settings.xband_keyboard_port2,
        xband_offline_modem: settings.xband_offline_modem,
        run_ahead: settings.run_ahead,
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
        family: Family::Snes,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Snes(Box::new(start)),
        save_enabled,
        bytes,
    })
}

impl SnesStart {
    pub(crate) const fn is_xband_modem(&self) -> bool {
        self.xband_modem.is_some()
    }

    /// A cartridge alone. No movie holds an XBAND.
    pub(super) const fn replays(&self) -> bool {
        self.resolved.is_some() && self.xband_modem.is_none()
    }

    /// Take the boot ROM of the sound processor that `movie` ran, whatever the
    /// settings say.
    pub(super) fn fit_movie(
        &mut self,
        movie: &BenchMovie,
        config: &Config,
        folders: &Folders,
    ) -> io::Result<()> {
        self.stock_ipl = if needs_ipl(movie) {
            crate::bios::snes_stock_ipl(config, Some(&folders.default_bios()))?
        } else {
            None
        };
        Ok(())
    }

    pub(crate) fn canonical_rom_bytes(&self) -> &[u8] {
        if let Some(resolved) = &self.resolved {
            &resolved.rom
        } else if let Some(modem) = &self.xband_modem {
            &modem.rom
        } else {
            &[]
        }
    }

    #[allow(clippy::too_many_lines)] // Validates both SRAM stores and preflights the XBAND pair.
    pub(crate) fn insert_xband(
        &mut self,
        config: &Config,
        folders: &Folders,
        modem_source: &Source,
        modem_key: &str,
        modem_save_path: &Path,
        game_source: &Source,
    ) -> Result<BoardStatus, Refusal> {
        let refuse = |problem| Refusal::new(modem_source, Some(modem_key.to_owned()), problem);
        let Some(modem) = &self.xband_modem else {
            return Err(refuse(Problem::new(
                "The modem image must be SNES XBAND (USA v1.0.1 or Japan).",
                "Missing SNES XBAND modem firmware.",
            )));
        };
        let (_, game_source, resolved_game) = read_snes_xband_game(game_source)
            .map_err(|error| refuse(Problem::new(error.to_string(), error.to_string())))?;
        if let Some(part) = resolved_game.board.nec {
            let chip = part.chip.name();
            return Err(refuse(Problem::new(
                format!("The XBAND modem does not run games with the {chip} chip yet."),
                format!("No XBAND session with a {chip}."),
            )));
        }
        let default_region = match modem.spec.profile {
            XbandFirmwareProfile::UsaV101 => SnesRegion::NtscU,
            XbandFirmwareProfile::Japan => SnesRegion::NtscJ,
        };
        let settings = resolve_settings(
            config,
            modem_key,
            default_region,
            Some(&folders.default_bios()),
        )
        .map_err(&refuse)?;
        let modem_save = read_save(modem_save_path)
            .map_err(|error| refuse(load_error::from_start(&error, modem_save_path)))?;
        if let Some(save) = &modem_save
            && save.len() != XBAND_SRAM_BYTES
        {
            return Err(refuse(load_error::battery_size(
                modem_save_path,
                save.len(),
                XBAND_SRAM_BYTES,
            )));
        }
        let saves_dir = folders.path(DataFolder::Saves, config);
        let game_save_path = resolved_game
            .save_key
            .map(|save_key| saves_dir.join(save_key.filename()));
        let game_save = game_save_path
            .as_ref()
            .map(|path| read_save(path))
            .transpose()
            .map_err(|error| {
                refuse(load_error::from_start(
                    &error,
                    game_save_path.as_deref().unwrap_or(Path::new("")),
                ))
            })?
            .flatten();
        if let (Some(path), Some(save)) = (&game_save_path, &game_save)
            && save.len() != resolved_game.board.battery_bytes()
        {
            return Err(refuse(load_error::battery_size(
                path,
                save.len(),
                resolved_game.board.battery_bytes(),
            )));
        }
        let launch = SnesXbandLaunch {
            base: SnesLaunch {
                board: settings.board,
                power: PowerOnPolicy::Zeroed,
                instance: NonZeroU64::MIN,
                ipl: match settings.stock_ipl.as_ref() {
                    Some(rom) => IplRequest::StockIpl(Some(rom)),
                    None => IplRequest::OpenIpl,
                },
                mode: BootMode::Play,
                peripherals: settings.peripherals,
                initial_sram: game_save.as_deref(),
                chip: None,
                machine_altering_options: Vec::new(),
            },
            offline_modem: settings.xband_offline_modem,
            initial_xband_sram: modem_save.as_deref(),
            xband_keyboard_port2: settings.xband_keyboard_port2,
        };
        build_snes_xband_session(&modem.rom, &resolved_game, &launch).map_err(|error| {
            refuse(Problem::new(
                format!("Could not start SNES XBAND with this cartridge: {error:?}"),
                format!("{error:?}"),
            ))
        })?;
        let slot_dir = format!("xband-{}", crate::game_key(&resolved_game.rom));
        let snes_fingerprints = Some(Arc::new(SnesXbandFingerprints::from_modem(
            &modem.rom,
            modem_save.as_deref(),
        )));
        let board = xband_board_status(
            modem.spec,
            modem.copier_header,
            &settings,
            Some(&resolved_game),
        );
        self.board = settings.board;
        self.region_label = settings.region_label;
        self.stock_ipl = settings.stock_ipl;
        self.peripherals = settings.peripherals;
        self.xband_keyboard_port2 = settings.xband_keyboard_port2;
        self.xband_offline_modem = settings.xband_offline_modem;
        self.run_ahead = settings.run_ahead;
        self.xband = Some(SnesXbandGame {
            mounted: super::xband::Mounted {
                game: game_source,
                slot_dir,
                snes_fingerprints,
            },
            resolved: resolved_game,
            save: game_save_path,
        });
        Ok(board)
    }

    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
    ) -> io::Result<GameRuntime> {
        if let (Some(modem), Some(game)) = (&self.xband_modem, &self.xband) {
            return self.spawn_xband(clock, options, save_path, modem, game);
        }
        let Some(resolved) = self.resolved.clone() else {
            return Err(io::Error::other(
                "Select a Super Nintendo game to insert into XBAND.",
            ));
        };
        let board = self.board;
        let stock_ipl = self.stock_ipl;
        let chip = self.chip.clone();
        let peripherals = self.peripherals;
        let run_ahead = self.run_ahead;
        let fixed_clock = self.fixed_clock;
        Runtime::spawn_snes(
            clock,
            save_path,
            self.rtc_path.clone(),
            options,
            move |save, rtc| {
                if let Some(save) = save
                    && save.len() != resolved.board.sram.bytes()
                {
                    return Err(io::Error::other(
                        "The battery save does not fit this cartridge.",
                    ));
                }
                let launch = SnesLaunch {
                    board,
                    power: PowerOnPolicy::Zeroed,
                    instance: NonZeroU64::MIN,
                    ipl: match stock_ipl.as_ref() {
                        Some(rom) => IplRequest::StockIpl(Some(rom)),
                        None => IplRequest::OpenIpl,
                    },
                    mode: BootMode::Play,
                    peripherals,
                    initial_sram: save,
                    chip: chip.as_ref(),
                    machine_altering_options: Vec::new(),
                };
                let start = match cartridge_rtc(resolved.board.mapper) {
                    Some(chip) => start_rtc(chip, rtc, clock::start(fixed_clock)?)?,
                    None => SnesRtcStart::SHIPPED,
                };
                let mut session =
                    build_snes_session_with_rtc(&resolved, &launch, start).map_err(|err| {
                        io::Error::other(format!("Could not boot SNES session: {err:?}"))
                    })?;
                session.set_run_ahead(run_ahead);
                Ok(session)
            },
        )
        .map(GameRuntime::new)
    }

    fn spawn_xband(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
        modem: &SnesXbandModem,
        game: &SnesXbandGame,
    ) -> io::Result<GameRuntime> {
        let modem_save_path =
            save_path.ok_or_else(|| io::Error::other("Missing SNES XBAND battery save path."))?;
        if let Some(path) = &game.save
            && let Some(parent) = path.parent()
        {
            fs::create_dir_all(parent)?;
        }
        let modem_rom = modem.rom.clone();
        let resolved_game = game.resolved.clone();
        let board = self.board;
        let stock_ipl = self.stock_ipl;
        let peripherals = self.peripherals;
        let xband_keyboard_port2 = self.xband_keyboard_port2;
        let offline_modem = self.xband_offline_modem;
        let run_ahead = self.run_ahead;
        Runtime::spawn_with_xband(
            clock,
            modem_save_path,
            game.save.clone(),
            options,
            move |modem_save, game_save| {
                if let Some(save) = modem_save
                    && save.len() != XBAND_SRAM_BYTES
                {
                    return Err(io::Error::other(
                        "The XBAND battery save does not fit the 64 KiB modem SRAM.",
                    ));
                }
                if let Some(save) = game_save
                    && save.len() != resolved_game.board.battery_bytes()
                {
                    return Err(io::Error::other(
                        "The game battery save does not fit this cartridge.",
                    ));
                }
                let launch = SnesXbandLaunch {
                    base: SnesLaunch {
                        board,
                        power: PowerOnPolicy::Zeroed,
                        instance: NonZeroU64::MIN,
                        ipl: match stock_ipl.as_ref() {
                            Some(rom) => IplRequest::StockIpl(Some(rom)),
                            None => IplRequest::OpenIpl,
                        },
                        mode: BootMode::Play,
                        peripherals,
                        initial_sram: game_save,
                        chip: None,
                        machine_altering_options: Vec::new(),
                    },
                    offline_modem,
                    initial_xband_sram: modem_save,
                    xband_keyboard_port2,
                };
                let mut session = build_snes_xband_session(&modem_rom, &resolved_game, &launch)
                    .map_err(|err| {
                        io::Error::other(format!("Could not boot SNES XBAND session: {err:?}"))
                    })?;
                session.set_run_ahead(run_ahead);
                Ok(session)
            },
        )
        .map(GameRuntime::new)
    }

    pub(crate) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        use crate::diagnostic_log::{Firmware, Media};
        use sha2::{Digest, Sha256};

        let mut info = Media {
            system: Family::Snes.label(),
            region: Some(format!("{} ({})", self.region_label, self.board.name())),
            ..Media::default()
        };
        if let Some(bytes) = &self.stock_ipl {
            info.firmware.push(Firmware::sha256(
                "SNES stock S-SMP IPL ROM",
                &Sha256::digest(bytes).into(),
            ));
        } else {
            info.firmware.push(Firmware::Known(
                "Built-in open S-SMP IPL".into(),
                "Open IPL default".into(),
            ));
        }
        for (label, digest) in self.chip.iter().flat_map(ChipFirmware::digests) {
            info.firmware.push(Firmware::sha256(label, &digest));
        }
        if let Some(modem) = &self.xband_modem {
            info.firmware.push(Firmware::sha256(
                xband_profile_label(modem.spec.profile),
                &modem.spec.sha256,
            ));
        }
        info
    }
}

impl<C: Clock + Send + 'static> Replays<C> for SnesStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let cartridge: Box<[u8]> = self.canonical_rom_bytes().into();
        let stock_ipl = self.stock_ipl;
        let chip = self.chip.clone();
        let run_ahead = self.run_ahead;
        Runtime::spawn_with(clock, None, options, move |_| {
            let (chip_program, chip_data) = match &chip {
                Some(ChipFirmware::Nec { program, data, .. }) => (&program[..], &data[..]),
                Some(ChipFirmware::Cx4 { data, .. }) => (&[][..], &data[..]),
                None => (&[][..], &[][..]),
            };
            let media = SnesMedia {
                cartridge: &cartridge,
                ipl: stock_ipl.as_ref().map_or(&[][..], |ipl| &ipl[..]),
                chip_program,
                chip_data,
            };
            let mut session = from_movie(&movie, media).map_err(refused)?;
            session.set_run_ahead(run_ahead);
            Ok(session)
        })
    }
}

/// Build a headless SNES session through the exact same D8 content resolver
/// and settings pipeline as desktop launches.
pub(crate) fn headless_session(
    config: &Config,
    path: &Path,
    key: &str,
    bytes: &[u8],
) -> io::Result<SnesSession> {
    let opts = SnesLoadOptions {
        file_name: path
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    };
    let resolved = resolve_snes_for_loader(bytes, &opts, SnesLoaderKind::Headless)
        .map_err(|err| io::Error::other(err.to_string()))?;
    let settings = resolve_settings(config, key, infer_region(&resolved), None)
        .map_err(|problem| io::Error::other(problem.summary))?;
    let chip = chip_firmware(config, &resolved, None)
        .map_err(|problem| io::Error::other(problem.summary))?;
    let launch = SnesLaunch {
        board: settings.board,
        power: PowerOnPolicy::Zeroed,
        instance: NonZeroU64::MIN,
        ipl: match settings.stock_ipl.as_ref() {
            Some(rom) => IplRequest::StockIpl(Some(rom)),
            None => IplRequest::OpenIpl,
        },
        mode: BootMode::Play,
        peripherals: settings.peripherals,
        initial_sram: None,
        chip: chip.as_ref(),
        machine_altering_options: Vec::new(),
    };
    let mut session = build_snes_session(&resolved, &launch)
        .map_err(|err| io::Error::other(format!("Could not boot SNES session: {err:?}")))?;
    session.set_run_ahead(settings.run_ahead);
    Ok(session)
}

/// Build a headless SNES XBAND + game pass-through session, mirroring MD's
/// `--xband-game` flow through the shared D8 SNES game resolver.
#[allow(clippy::too_many_arguments)]
pub(crate) fn headless_xband_session(
    config: &Config,
    xband_path: &Path,
    xband_bytes: &[u8],
    game_path: &Path,
    game_key: &str,
    game_bytes: &[u8],
    offline_modem: bool,
    keyboard_port2: bool,
) -> io::Result<SnesSession> {
    use sha2::{Digest, Sha256};

    let xband_ext = xband_path.extension().and_then(|ext| ext.to_str());
    let normalized_xband = normalize_layout(xband_bytes, xband_ext, None, |candidate| {
        let digest: [u8; 32] = Sha256::digest(candidate).into();
        identify_snes_xband_sha256(candidate.len(), digest).map(|_| Mapper::HiRom)
    })
    .map_err(|err| io::Error::other(format!("Could not normalize SNES XBAND ROM: {err}")))?;
    let game_opts = SnesLoadOptions {
        file_name: game_path
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    };
    let resolved_game = resolve_snes_for_loader(game_bytes, &game_opts, SnesLoaderKind::Headless)
        .map_err(|err| io::Error::other(err.to_string()))?;
    let settings = resolve_settings(config, game_key, infer_region(&resolved_game), None)
        .map_err(|problem| io::Error::other(problem.summary))?;
    let launch = SnesXbandLaunch {
        base: SnesLaunch {
            board: settings.board,
            power: PowerOnPolicy::Zeroed,
            instance: NonZeroU64::MIN,
            ipl: match settings.stock_ipl.as_ref() {
                Some(rom) => IplRequest::StockIpl(Some(rom)),
                None => IplRequest::OpenIpl,
            },
            mode: BootMode::Play,
            peripherals: settings.peripherals,
            initial_sram: None,
            chip: None,
            machine_altering_options: Vec::new(),
        },
        offline_modem,
        initial_xband_sram: None,
        xband_keyboard_port2: keyboard_port2 || settings.xband_keyboard_port2,
    };
    let mut session = build_snes_xband_session(&normalized_xband.prg, &resolved_game, &launch)
        .map_err(|err| io::Error::other(format!("Could not boot SNES XBAND session: {err:?}")))?;
    session.set_run_ahead(settings.run_ahead);
    Ok(session)
}

/// Populate the Cartridge settings page for a SNES image.
pub(crate) fn cartridge_page(
    page: &mut CartridgePage,
    source: &Source,
    bytes: &[u8],
    remembered_xband: Option<String>,
) {
    let ext = source.game_path().extension().and_then(|e| e.to_str());
    if let Some((_, spec)) = identify_snes_xband(bytes, ext) {
        page.xband = Some((
            format!("{} · {}", source.title(), xband_profile_label(spec.profile)),
            remembered_xband.unwrap_or_else(|| "None selected".into()),
        ));
        return;
    }
    let opts = load_options(source);
    match resolve_snes_for_loader(bytes, &opts, SnesLoaderKind::Desktop) {
        Ok(resolved) => {
            let mapper = board_name(&resolved.board);
            let speed = if resolved.board.fast_rom {
                "FastROM"
            } else {
                "SlowROM"
            };
            let mut text = format!("{mapper} ({speed}), {}.", sram_label(resolved.board.sram));
            if let Some(note) = copier_note(resolved.copier_header) {
                text.push(' ');
                text.push_str(note);
                text.push('.');
            }
            page.in_use = text;
            page.problem = false;
        }
        Err(error) => {
            page.in_use = error.to_string();
            page.problem = true;
        }
    }
}

/// Short board summary shown in the library details Technical section.
pub(crate) fn describe_board_short(source: &Source, bytes: &[u8]) -> Option<String> {
    let ext = source.game_path().extension().and_then(|e| e.to_str());
    if let Some((_, spec)) = identify_snes_xband(bytes, ext) {
        return Some(format!(
            "SNES {} · 64 KiB battery SRAM",
            xband_profile_label(spec.profile)
        ));
    }
    let opts = load_options(source);
    let resolved = resolve_snes_for_loader(bytes, &opts, SnesLoaderKind::Desktop).ok()?;
    let mapper = board_name(&resolved.board);
    let speed = if resolved.board.fast_rom {
        "FastROM"
    } else {
        "SlowROM"
    };
    Some(format!(
        "{mapper} ({speed}) · {}",
        sram_label(resolved.board.sram)
    ))
}
