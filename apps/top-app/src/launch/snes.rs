// SPDX-License-Identifier: MPL-2.0
//! Starting a Super Nintendo / Super Famicom cartridge (ADR-0028 §§7–8).
//!
//! Both desktop and headless loaders resolve SNES images through the shared D8
//! pipeline in [`top_runtime::snes`]. Machine-defining settings (`snes.region`,
//! `snes.board`, `snes.ipl`) are read at boot and take effect on the next
//! launch; `snes.port2` and `snes.run_ahead` apply live without restarting.
use std::{
    io,
    num::{NonZeroU8, NonZeroU64},
    path::{Path, PathBuf},
};

use top_content::{
    Family, FamilyResolution, Source,
    snes::{
        CopierHeaderKind, HeaderLocation, Mapper, SnesLoadOptions, SnesLoaderKind,
        SnesResolvedContent, SramKind, normalize_layout, score_headers,
    },
};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    snes::{
        Board, BootMode, IplRequest, PowerOnPolicy, RtcBootPolicy, SnesLaunch, SnesXbandLaunch,
        build_snes_session, build_snes_session_with_rtc, build_snes_xband_session, cartridge_rtc,
        identify_snes_xband_sha256, persisted_rtc_boot, resolve_snes_for_loader, rtc_host_epoch,
    },
};
use top_session::{
    SNES_BOARD_KEY, SNES_IPL_KEY, SNES_PORT_KEYS, SNES_REGION_KEY, SNES_RUN_AHEAD_KEY,
    SnesPeripheral, SnesSession, snes_peripheral_from_option,
};
use top_ui::{
    game_list::System,
    settings::{CartridgePage, DataFolder},
    shell::BoardSource,
};

use super::{BoardStatus, Launch, Refusal, Staged, read_save, system_status};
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
    run_ahead: Option<NonZeroU8>,
}

/// A staged SNES cartridge ready to spawn on the core thread.
pub(crate) struct SnesStart {
    pub(crate) resolved: SnesResolvedContent,
    board: Board,
    region_label: &'static str,
    stock_ipl: Option<[u8; 64]>,
    peripherals: [SnesPeripheral; 2],
    rtc_path: Option<PathBuf>,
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
    resolved: &SnesResolvedContent,
    default_bios: Option<&Path>,
) -> Result<ResolvedSettings, Problem> {
    let region = match option(config, key, SNES_REGION_KEY) {
        Some("ntsc-j") => SnesRegion::NtscJ,
        Some("pal") => SnesRegion::Pal,
        Some("ntsc-u") => SnesRegion::NtscU,
        _ => infer_region(resolved),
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
        run_ahead,
    })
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
    let mapper = mapper_name(resolved.board.mapper);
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

/// Stage a SNES cartridge for desktop launch through the shared D8 pipeline.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let opts = load_options(&source);
    let resolved = resolve_snes_for_loader(&bytes, &opts, SnesLoaderKind::Desktop)
        .map_err(|error| refuse(Problem::new(error.to_string(), format!("{error:?}"))))?;
    let settings = resolve_settings(config, &key, &resolved, Some(&folders.default_bios()))
        .map_err(&refuse)?;
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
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
            Some(rom) => IplRequest::StockIpl(rom),
            None => IplRequest::OpenIpl,
        },
        mode: BootMode::Play,
        peripherals: settings.peripherals,
        initial_sram: on_disk.as_deref(),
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
    let start = SnesStart {
        resolved,
        rtc_path,
        board: settings.board,
        region_label: settings.region_label,
        stock_ipl: settings.stock_ipl,
        peripherals: settings.peripherals,
        run_ahead: settings.run_ahead,
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        source,
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: Family::Snes,
        disc_targets: Vec::new(),
        launch: Launch::Snes(Box::new(start)),
        save_enabled,
        bytes,
    })
}

impl SnesStart {
    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
    ) -> io::Result<GameRuntime> {
        let resolved = self.resolved.clone();
        let board = self.board;
        let stock_ipl = self.stock_ipl;
        let peripherals = self.peripherals;
        let run_ahead = self.run_ahead;
        Runtime::spawn_snes(
            clock,
            save_path,
            self.rtc_path.clone(),
            options,
            move |save, rtc| {
                if let Some(save) = save.as_deref()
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
                        Some(rom) => IplRequest::StockIpl(rom),
                        None => IplRequest::OpenIpl,
                    },
                    mode: BootMode::Play,
                    peripherals,
                    initial_sram: save.as_deref(),
                    machine_altering_options: Vec::new(),
                };
                let rtc_policy = match cartridge_rtc(resolved.board.mapper) {
                    Some(chip) => persisted_rtc_boot(chip, rtc, rtc_host_epoch())?,
                    None => RtcBootPolicy::FactoryCold,
                };
                let mut session = build_snes_session_with_rtc(&resolved, &launch, rtc_policy)
                    .map_err(|err| {
                        io::Error::other(format!("Could not boot SNES session: {err:?}"))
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
        info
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
    let settings = resolve_settings(config, key, &resolved, None)
        .map_err(|problem| io::Error::other(problem.summary))?;
    let launch = SnesLaunch {
        board: settings.board,
        power: PowerOnPolicy::Zeroed,
        instance: NonZeroU64::MIN,
        ipl: match settings.stock_ipl.as_ref() {
            Some(rom) => IplRequest::StockIpl(rom),
            None => IplRequest::OpenIpl,
        },
        mode: BootMode::Play,
        peripherals: settings.peripherals,
        initial_sram: None,
        machine_altering_options: Vec::new(),
    };
    let mut session = build_snes_session(&resolved, &launch)
        .map_err(|err| io::Error::other(format!("Could not boot SNES session: {err:?}")))?;
    session.set_run_ahead(settings.run_ahead);
    Ok(session)
}

/// Build a headless SNES XBAND + game pass-through session, mirroring MD's
/// `--xband-game` flow through the shared D8 SNES game resolver.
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
    let settings = resolve_settings(config, game_key, &resolved_game, None)
        .map_err(|problem| io::Error::other(problem.summary))?;
    let launch = SnesXbandLaunch {
        base: SnesLaunch {
            board: settings.board,
            power: PowerOnPolicy::Zeroed,
            instance: NonZeroU64::MIN,
            ipl: match settings.stock_ipl.as_ref() {
                Some(rom) => IplRequest::StockIpl(rom),
                None => IplRequest::OpenIpl,
            },
            mode: BootMode::Play,
            peripherals: settings.peripherals,
            initial_sram: None,
            machine_altering_options: Vec::new(),
        },
        offline_modem,
        initial_xband_sram: None,
        xband_keyboard_port2: keyboard_port2,
    };
    let mut session = build_snes_xband_session(&normalized_xband.prg, &resolved_game, &launch)
        .map_err(|err| io::Error::other(format!("Could not boot SNES XBAND session: {err:?}")))?;
    session.set_run_ahead(settings.run_ahead);
    Ok(session)
}

/// Populate the Cartridge settings page for a SNES image.
pub(crate) fn cartridge_page(page: &mut CartridgePage, source: &Source, bytes: &[u8]) {
    let opts = load_options(source);
    match resolve_snes_for_loader(bytes, &opts, SnesLoaderKind::Desktop) {
        Ok(resolved) => {
            let mapper = mapper_name(resolved.board.mapper);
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
    let opts = load_options(source);
    let resolved = resolve_snes_for_loader(bytes, &opts, SnesLoaderKind::Desktop).ok()?;
    let mapper = mapper_name(resolved.board.mapper);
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
