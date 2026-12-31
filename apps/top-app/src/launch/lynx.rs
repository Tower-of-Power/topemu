// SPDX-License-Identifier: MPL-2.0
//! Starting an Atari Lynx cartridge or BLL executable (ADR-0027 §§6.2, 9.1, 10, 11.1–11.2).
//!
//! Uses the single shared `top_content::lynx::resolve` resolver for staging,
//! cartridge inspection, and headless launch. Stock cartridges require a
//! verified 512-byte `lynx-boot` image; unlisted raw `.lyx` files with
//! ambiguous geometry request an explicit geometry choice before touching any
//! running game.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Source,
    firmware::Slot,
    lynx::{
        self as cart, BootMode, Eeprom, EepromChip, EepromOrg, Foreign, Format, Geometry,
        HeaderError, ResolveError, ResolveOptions, Resolved, SdApi,
    },
};
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::lynx::{
        self as rt, LYNX_BLL_DIRECT_LOAD_KEY, LYNX_GEOMETRY_KEY, LYNX_HLE_BOOT_KEY, LYNX_MODEL_KEY,
        LynxLaunchParams, LynxModel,
    },
    movie::BenchMovie,
};
use top_session::{LynxInitialSaves, LynxSession};
use top_ui::settings::DataFolder;

use super::{
    BoardStatus, Launch, Refusal, Staged,
    replay::{self, Replays},
    system_status,
};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Unlisted raw `.lyx` geometry candidates waiting for an explicit user pick.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GeometryChoice {
    pub key: String,
    pub file_len: usize,
    pub candidates: Vec<Geometry>,
}

/// Resolved Atari Lynx launch bundle ready to spawn on the runtime thread.
#[derive(Clone)]
pub(crate) struct LynxStart {
    params: LynxLaunchParams,
    eeprom_path: Option<PathBuf>,
    nvram_path: Option<PathBuf>,
    boot_path: Option<PathBuf>,
    boot_sha1: Option<String>,
    bll_active: bool,
    hle_active: bool,
}

impl LynxStart {
    pub(super) const fn model_label(&self) -> &'static str {
        rt::model_display_name(self.params.model)
    }

    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        if self.bll_active {
            return crate::diagnostic_log::Firmware::Known(
                "BLL direct load (HACK-0029)".into(),
                "Direct DRAM executable load without stock boot ROM".into(),
            );
        }
        if self.hle_active {
            return crate::diagnostic_log::Firmware::Known(
                "Atari Lynx HLE boot".into(),
                "Optional clean-room HLE boot without stock boot ROM (refused under Hardcore, Ranked and Verify)".into(),
            );
        }
        match (&self.boot_path, &self.boot_sha1) {
            (Some(path), _) => {
                crate::diagnostic_log::Firmware::File("Atari Lynx boot ROM", path.clone())
            }
            (None, Some(sha1)) => crate::diagnostic_log::Firmware::Known(
                "Atari Lynx boot ROM".into(),
                format!("SHA-1 {sha1}"),
            ),
            (None, None) => crate::diagnostic_log::Firmware::Known(
                "Atari Lynx boot ROM".into(),
                "Unavailable".into(),
            ),
        }
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        if let Some(path) = &self.eeprom_path
            && let Some(parent) = path.parent()
        {
            fs::create_dir_all(parent)?;
        }
        if let Some(path) = &self.nvram_path
            && let Some(parent) = path.parent()
        {
            fs::create_dir_all(parent)?;
        }
        let params = self.params.clone();
        Runtime::spawn_lynx(
            clock,
            self.eeprom_path.clone(),
            self.nvram_path.clone(),
            options,
            move |initial| rt::boot_session(&params, &bytes, initial),
        )
    }
}

impl<C: Clock + Send + 'static> Replays<C> for LynxStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let params = self.params.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = rt::LynxMedia {
                cartridge: &bytes,
                boot: params.boot_bytes.as_ref().map(<[u8; 512]>::as_slice),
            };
            rt::from_movie(&movie, media, Some(params.presentation)).map_err(replay::refused)
        })
    }
}

/// Read an effective Lynx setting (per-game override before global setting).
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// Saved explicit geometry override for `key`, when the user picked one.
pub(crate) fn saved_geometry(config: &Config, key: &str) -> Option<Geometry> {
    option(config, key, LYNX_GEOMETRY_KEY).and_then(rt::decode_geometry)
}

fn ambiguous_geometry_problem(file_len: usize) -> Problem {
    Problem::new(
        "This raw Atari Lynx (.lyx) image matches more than one cartridge layout. Choose its geometry to start it.",
        format!("ResolveError::AmbiguousRawGeometry ({file_len} bytes)"),
    )
}

fn resolve_problem(error: ResolveError) -> Problem {
    match error {
        ResolveError::Foreign(Foreign::Empty) => {
            Problem::new("This file is empty.", "ResolveError::Foreign(Empty)")
        }
        ResolveError::Foreign(Foreign::Archive) => Problem::new(
            "This file is an archive rather than an Atari Lynx image.",
            "ResolveError::Foreign(Archive)",
        ),
        ResolveError::Foreign(Foreign::Firmware) => Problem::new(
            "This file is the 512-byte Atari Lynx boot ROM, not a game cartridge. Configure it in Settings → BIOS.",
            "ResolveError::Foreign(Firmware)",
        ),
        ResolveError::Foreign(Foreign::NotCartridge) => Problem::new(
            "This file is not a valid Atari Lynx cartridge or BLL executable.",
            "ResolveError::Foreign(NotCartridge)",
        ),
        ResolveError::InvalidImage(field) => Problem::new(
            invalid_header_message(field),
            format!("ResolveError::InvalidImage({field:?})"),
        ),
        ResolveError::AmbiguousRawGeometry(candidates) => Problem::new(
            "This raw Atari Lynx (.lyx) image needs an explicit cartridge geometry.",
            format!(
                "ResolveError::AmbiguousRawGeometry ({} candidates)",
                candidates.len()
            ),
        ),
        ResolveError::UnsupportedHardware(api) => {
            let label = match api {
                SdApi::GameDrive => "RetroHQ GameDrive / LynxSD",
                SdApi::ElCheapoSd => "BennVenn ElCheapoSD",
            };
            Problem::new(
                format!(
                    "This cartridge requires the {label} SD-card API, which this build does not emulate."
                ),
                format!("ResolveError::UnsupportedHardware({api:?})"),
            )
        }
    }
}

const fn invalid_header_message(field: HeaderError) -> &'static str {
    match field {
        HeaderError::Truncated => "This Atari Lynx image is truncated.",
        HeaderError::Magic => "This Atari Lynx header magic is invalid.",
        HeaderError::Version => "This Atari Lynx header uses an unsupported version.",
        HeaderError::Geometry => "This Atari Lynx header declares an invalid bank geometry.",
        HeaderError::Flags => "This Atari Lynx header has unsupported flag bits.",
        HeaderError::Eeprom => "This Atari Lynx header declares an invalid EEPROM configuration.",
        HeaderError::SdApi => "This Atari Lynx header declares an unknown SD-card API.",
        HeaderError::PayloadSize => {
            "This Atari Lynx image payload size does not fit its header or limits."
        }
        HeaderError::BllAddressRange => {
            "This BLL .o executable loads outside Atari Lynx usable DRAM ($0000–$FBFF)."
        }
    }
}

fn read_optional_save(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Stage an Atari Lynx cartridge or BLL executable before touching any running game.
#[allow(clippy::too_many_lines)] // Keep resolution, firmware and save preflight transactional.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal {
        locator: Box::new(source.clone().into()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };

    let geometry = saved_geometry(config, &key);
    let resolved = match cart::resolve(
        &bytes,
        ResolveOptions {
            geometry,
            ..ResolveOptions::default()
        },
    ) {
        Ok(resolved) => resolved,
        Err(ResolveError::AmbiguousRawGeometry(candidates)) => {
            return Err(Refusal {
                locator: Box::new(source.into()),
                key: Some(key.clone()),
                choose_system: false,
                disc_choice: None,
                lynx_geometry: Some(Box::new(GeometryChoice {
                    key,
                    file_len: bytes.len(),
                    candidates,
                })),
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(ambiguous_geometry_problem(bytes.len())),
            });
        }
        Err(error) => return Err(refuse(resolve_problem(error))),
    };

    let bll_direct_load =
        rt::bll_direct_load_enabled(option(config, &key, LYNX_BLL_DIRECT_LOAD_KEY));
    let bll_active = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
    if bll_active && !bll_direct_load {
        return Err(refuse(Problem::new(
            "BLL direct load (HACK-0029) is disabled. Enable BLL direct load in Settings → Atari Lynx → General to run .o executables.",
            "HACK-0029 disabled by lynx.bll_direct_load=off",
        )));
    }
    let hle_boot = rt::hle_boot_enabled(option(config, &key, LYNX_HLE_BOOT_KEY));

    let (boot_bytes, boot_path, boot_sha1, hle_active) = if bll_active {
        (None, None, None, false)
    } else if hle_boot {
        (None, None, None, true)
    } else {
        let bios_dir = folders.path(DataFolder::Bios, config);
        let explicit_bios = crate::bios::path(config, Slot::LynxBoot.key());
        let boot = rt::resolve_firmware(explicit_bios, &bios_dir)
            .map_err(|error| refuse(Problem::lynx_firmware(error)))?;
        (Some(boot.bytes), Some(boot.path), Some(boot.sha1), false)
    };

    let model = rt::resolve_model(&resolved, option(config, &key, LYNX_MODEL_KEY));
    let presentation = rt::resolve_presentation(&resolved, |name| option(config, &key, name));
    let params = LynxLaunchParams {
        model,
        bll_direct_load,
        hle_boot: hle_active,
        boot_bytes,
        geometry,
        presentation,
    };

    let saves_dir = folders.path(DataFolder::Saves, config);
    let states_dir = folders.path(DataFolder::States, config);
    let eeprom_path = rt::eeprom_save_filename(&key, &resolved).map(|name| saves_dir.join(name));
    let nvram_path = rt::nvram_save_filename(&key, &resolved).map(|name| saves_dir.join(name));

    let eeprom_bytes = eeprom_path
        .as_deref()
        .map(read_optional_save)
        .transpose()
        .map_err(|error| {
            refuse(load_error::from_start(
                &error,
                eeprom_path.as_deref().unwrap_or(&source.path),
            ))
        })?
        .flatten();
    let nvram_bytes = nvram_path
        .as_deref()
        .map(read_optional_save)
        .transpose()
        .map_err(|error| {
            refuse(load_error::from_start(
                &error,
                nvram_path.as_deref().unwrap_or(&source.path),
            ))
        })?
        .flatten();

    // Preflight boot + save import before touching any running session.
    rt::boot_session(
        &params,
        &bytes,
        LynxInitialSaves {
            eeprom: eeprom_bytes.as_deref(),
            nvram: nvram_bytes.as_deref(),
        },
    )
    .map_err(|error| refuse(Problem::new(error.to_string(), "Atari Lynx preflight")))?;

    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let save_enabled = eeprom_path.is_some() || nvram_path.is_some();
    let primary_save = eeprom_path
        .clone()
        .or_else(|| nvram_path.clone())
        .unwrap_or_else(|| saves_dir.join(format!("lynx-{key}.e2p")));
    let files = GameFiles {
        save: primary_save,
        slots: std::array::from_fn(|i| states_dir.join(format!("lynx-{key}.slot{}.state", i + 1))),
        notice: None,
    };

    let board = build_board_status(resolution, &resolved, model, bll_active, hle_active);
    let start = LynxStart {
        params,
        eeprom_path,
        nvram_path,
        boot_path,
        boot_sha1,
        bll_active,
        hle_active,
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
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Lynx(Box::new(start)),
        save_enabled,
        bytes,
    })
}

fn build_board_status(
    resolution: top_content::FamilyResolution,
    resolved: &Resolved<'_>,
    model: LynxModel,
    bll_active: bool,
    hle_active: bool,
) -> BoardStatus {
    let mut status = system_status(resolution);
    let format_label = match resolved.format() {
        Format::Lnx => "LNX",
        Format::Lnx2 => "LNX2",
        Format::Lyx => "LYX",
        Format::Bll => "BLL .o",
    };
    status.short = format!("{} · {format_label}", rt::model_short_name(model));
    let mut detail = format!(
        "Runs on {} ({format_label}: {}).",
        rt::model_display_name(model),
        rt::describe_geometry(resolved.board().geometry),
    );
    if let Some(eeprom) = describe_eeprom(resolved.board().eeprom) {
        detail.push(' ');
        detail.push_str(&eeprom);
    }
    if bll_active {
        detail.push_str(" Uses BLL direct load (HACK-0029).");
    } else if hle_active {
        detail.push_str(
            " Using the optional HLE boot (skips the stock boot ROM; refused under Hardcore, Ranked and Verify).",
        );
    }
    status.full = detail;
    status
}

fn describe_eeprom(eeprom: Eeprom) -> Option<String> {
    let Eeprom::Microwire(chip, org) = eeprom else {
        return None;
    };
    let chip_name = match chip {
        EepromChip::C46 => "93C46",
        EepromChip::C56 => "93C56",
        EepromChip::C66 => "93C66",
        EepromChip::C76 => "93C76",
        EepromChip::C86 => "93C86",
    };
    let org_name = match org {
        EepromOrg::X16 => "16-bit",
        EepromOrg::X8 => "8-bit",
    };
    Some(format!(
        "EEPROM: {chip_name} ({org_name}, {} B).",
        chip.byte_len()
    ))
}

/// Cartridge summary for the Game settings → Cartridge page and library sidebar.
pub(crate) fn cartridge_status(config: &Config, key: &str, bytes: &[u8]) -> (String, bool) {
    let geometry = saved_geometry(config, key);
    match cart::resolve(
        bytes,
        ResolveOptions {
            geometry,
            ..ResolveOptions::default()
        },
    ) {
        Ok(resolved) => {
            let model = rt::resolve_model(&resolved, option(config, key, LYNX_MODEL_KEY));
            let bll_active = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
            let format = match resolved.format() {
                Format::Lnx => "LNX",
                Format::Lnx2 => "LNX2",
                Format::Lyx => "LYX",
                Format::Bll => "BLL .o",
            };
            let mut text = format!(
                "{format} · {} · {}",
                rt::model_short_name(model),
                rt::describe_geometry(resolved.board().geometry),
            );
            if let Some(eeprom) = describe_eeprom(resolved.board().eeprom) {
                text.push_str(" · ");
                text.push_str(eeprom.trim_end_matches('.'));
            }
            if bll_active {
                text.push_str(" · BLL direct load (HACK-0029)");
            } else if rt::hle_boot_enabled(option(config, key, LYNX_HLE_BOOT_KEY)) {
                text.push_str(" · HLE boot (refused under integrity claims)");
            }
            (text, false)
        }
        Err(error) => (resolve_problem(error).summary, true),
    }
}

/// Save and savestate paths for a Lynx library entry (sidebar Saves tab).
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let e2p = saves.join(format!("lynx-{key}.e2p"));
    let nvram = saves.join(format!("lynx-{key}.nvram"));
    let save = if e2p.is_file() {
        e2p
    } else if nvram.is_file() {
        nvram
    } else {
        e2p
    };
    GameFiles {
        save,
        slots: std::array::from_fn(|i| states.join(format!("lynx-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// Build a deterministic headless Atari Lynx session using the shared resolver.
///
/// # Errors
/// Returns cartridge resolution, firmware, or boot errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<LynxSession> {
    let geometry = saved_geometry(config, key);
    let resolved = cart::resolve(
        rom,
        ResolveOptions {
            geometry,
            ..ResolveOptions::default()
        },
    )
    .map_err(|error| io::Error::other(resolve_problem(error).summary))?;
    let bll_direct_load =
        rt::bll_direct_load_enabled(option(config, key, LYNX_BLL_DIRECT_LOAD_KEY));
    let bll_active = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
    if bll_active && !bll_direct_load {
        return Err(io::Error::other(
            "BLL direct load (HACK-0029) is disabled by lynx.bll_direct_load=off.",
        ));
    }
    let hle_boot = rt::hle_boot_enabled(option(config, key, LYNX_HLE_BOOT_KEY));
    let (boot_bytes, hle_active) = if bll_active {
        (None, false)
    } else if hle_boot {
        (None, true)
    } else {
        let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
        let explicit_bios = crate::bios::path(config, Slot::LynxBoot.key());
        let boot = rt::resolve_firmware(explicit_bios, bios_dir)
            .map_err(|error| io::Error::other(Problem::lynx_firmware(error).summary))?;
        (Some(boot.bytes), false)
    };
    let model = rt::resolve_model(&resolved, option(config, key, LYNX_MODEL_KEY));
    let presentation = rt::resolve_presentation(&resolved, |name| option(config, key, name));
    let params = LynxLaunchParams {
        model,
        bll_direct_load,
        hle_boot: hle_active,
        boot_bytes,
        geometry,
        presentation,
    };
    rt::boot_session(&params, rom, LynxInitialSaves::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::{Family, FamilyProvenance, FamilyResolution};
    use top_host_api::CoreSession;
    use top_runtime::launch::lynx::{LYNX_ROTATION_KEY, encode_geometry};
    use top_ui::game_list::System;

    fn sample_lnx() -> Vec<u8> {
        let mut header = [0u8; 64];
        header[0..4].copy_from_slice(b"LYNX");
        header[4..6].copy_from_slice(&256u16.to_le_bytes());
        header[8..10].copy_from_slice(&1u16.to_le_bytes());
        let mut bytes = header.to_vec();
        bytes.resize(header.len() + 64 * 1024, 0xea);
        bytes
    }

    fn sample_bll() -> Vec<u8> {
        // Minimal valid BS93 executable loaded at $0200 (infinite BRA $0200).
        let code = [0x80u8, 0xfe];
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut bytes = vec![
            0x80, 0x08, 0x02, 0x00, len[0], len[1], b'B', b'S', b'9', b'3',
        ];
        bytes.extend_from_slice(&code);
        bytes
    }

    fn lynx_resolution() -> FamilyResolution {
        FamilyResolution {
            family: Family::Lynx,
            provenance: FamilyProvenance::Header,
            conflicting_hints: false,
        }
    }

    #[test]
    fn missing_boot_rom_refuses_stock_cart_and_points_to_bios_settings() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let config = Config::default();
        let rom_path = dir.path().join("cart.lnx");
        let bytes = sample_lnx();
        fs::write(&rom_path, &bytes).unwrap();
        let key = crate::game_key(&bytes);

        let refusal = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key,
            bytes,
            lynx_resolution(),
        )
        .err()
        .expect("stock cart without lynx-boot must refuse");
        assert!(refusal.problem.firmware);
        assert_eq!(refusal.problem.firmware_system, Some(System::Lynx));
        assert!(refusal.lynx_geometry.is_none());
        assert!(
            refusal.problem.message().contains("Settings → BIOS")
                || refusal.problem.message().contains("BIOS"),
            "{}",
            refusal.problem.message()
        );
    }

    #[test]
    fn ambiguous_raw_lyx_requests_explicit_geometry_and_honors_choice() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();
        let rom_path = dir.path().join("unlisted_512k.lyx");
        // Unlisted 512 KiB raw .lyx is ambiguous between 2048 B single-bank and 1024 B AUDIN.
        let bytes = vec![0x42u8; 512 * 1024];
        fs::write(&rom_path, &bytes).unwrap();
        let key = crate::game_key(&bytes);

        let refusal = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key.clone(),
            bytes.clone(),
            lynx_resolution(),
        )
        .err()
        .expect("unlisted 512 KiB .lyx must request explicit geometry");
        let choice = refusal
            .lynx_geometry
            .expect("refusal must carry candidate geometries");
        assert!(choice.candidates.len() >= 2);

        // Once the user picks a geometry, resolution proceeds to the stock firmware check.
        config.game_options.entry(key.clone()).or_default().insert(
            LYNX_GEOMETRY_KEY.into(),
            encode_geometry(choice.candidates[0]),
        );
        let next = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key,
            bytes,
            lynx_resolution(),
        )
        .err()
        .expect("without lynx-boot it now refuses on missing firmware");
        assert!(next.lynx_geometry.is_none());
        assert!(next.problem.firmware);
        assert_eq!(next.problem.firmware_system, Some(System::Lynx));
    }

    #[test]
    fn bll_direct_load_toggle_controls_bs93_launch_and_rotation_av_info() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();
        let rom_path = dir.path().join("demo.o");
        let bytes = sample_bll();
        fs::write(&rom_path, &bytes).unwrap();
        let key = crate::game_key(&bytes);

        // Turning off HACK-0029 refuses BLL .o cleanly before boot.
        config
            .options
            .insert(LYNX_BLL_DIRECT_LOAD_KEY.into(), "off".into());
        let refused = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key.clone(),
            bytes.clone(),
            lynx_resolution(),
        )
        .err()
        .expect("disabling BLL direct load must refuse .o executable");
        assert!(refused.problem.summary.contains("HACK-0029"));

        // Re-enabling BLL allows staging and headless boot without stock boot ROM.
        config
            .options
            .insert(LYNX_BLL_DIRECT_LOAD_KEY.into(), "on".into());
        let staged = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key.clone(),
            bytes.clone(),
            lynx_resolution(),
        )
        .expect("BLL .o should stage with HACK-0029 enabled");
        assert!(matches!(staged.launch, Launch::Lynx(_)));

        // Rotation option updates CoreSession::av_info dimensions (160x102 vs 102x160).
        let landscape = headless(&config, &key, &bytes).unwrap();
        assert_eq!(
            (landscape.av_info().width, landscape.av_info().height),
            (160, 102)
        );

        config
            .options
            .insert(LYNX_ROTATION_KEY.into(), "cw90".into());
        let portrait = headless(&config, &key, &bytes).unwrap();
        assert_eq!(
            (portrait.av_info().width, portrait.av_info().height),
            (102, 160)
        );
    }

    fn sample_cc65_lnx() -> Vec<u8> {
        let code = [0xa9u8, 0x42, 0x85, 0x80, 0x80, 0xfe];
        let mut header = [0u8; 64];
        header[0..4].copy_from_slice(b"LYNX");
        header[4..6].copy_from_slice(&1024u16.to_le_bytes());
        header[8..10].copy_from_slice(&1u16.to_le_bytes());
        let mut bank0 = vec![0u8; 1024];
        bank0[0] = 0xff;
        bank0[0x00cb] = 0;
        bank0[0x00cc..0x00ce].copy_from_slice(&0x00d3u16.to_le_bytes());
        bank0[0x00ce] = 0x88;
        bank0[0x00cf..0x00d1].copy_from_slice(&0x0200u16.to_le_bytes());
        let len = u16::try_from(code.len()).unwrap();
        bank0[0x00d1..0x00d3].copy_from_slice(&len.to_le_bytes());
        bank0[0x00d3..0x00d3 + code.len()].copy_from_slice(&code);
        let mut bytes = header.to_vec();
        bytes.extend_from_slice(&bank0);
        bytes
    }

    #[test]
    fn hle_boot_toggle_stages_and_boots_headless_without_firmware_and_defaults_off() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();
        let rom_path = dir.path().join("homebrew.lnx");
        let bytes = sample_cc65_lnx();
        fs::write(&rom_path, &bytes).unwrap();
        let key = crate::game_key(&bytes);

        // Off by default: missing lynx-boot must still refuse.
        let refusal = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key.clone(),
            bytes.clone(),
            lynx_resolution(),
        )
        .err()
        .expect("stock cart with default lynx.hle_boot=off must refuse without firmware");
        assert!(refusal.problem.firmware);

        // Opting in via lynx.hle_boot=on stages and boots headless without lynx-boot.
        config.options.insert(LYNX_HLE_BOOT_KEY.into(), "on".into());
        let staged = stage(
            &config,
            &folders,
            Source::file(&rom_path),
            key.clone(),
            bytes.clone(),
            lynx_resolution(),
        )
        .expect("cart with lynx.hle_boot=on stages without lynx-boot");
        assert!(staged.board.full.contains("HLE boot"));
        let Launch::Lynx(start) = &staged.launch else {
            panic!("expected Launch::Lynx");
        };
        assert!(start.hle_active);
        assert!(matches!(
            start.diagnostic_firmware(),
            crate::diagnostic_log::Firmware::Known(label, _) if label.contains("HLE boot")
        ));

        let mut session = headless(&config, &key, &bytes).expect("HLE headless boots");
        assert_eq!(session.options().value(LYNX_HLE_BOOT_KEY), Some("on"));
        let report = session.integrity();
        assert!(report.hacks.is_empty());
        assert!(
            report
                .enhancements
                .contains(&top_host_api::EnhancementClass::MachineAltering)
        );
    }
}
