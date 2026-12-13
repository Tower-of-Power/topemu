// SPDX-License-Identifier: MPL-2.0
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod bios;
mod desktop;
mod diagnostic_log;
mod disc_target;
mod folders;
mod games_index;
mod headless;
mod launch;
mod library;
mod load_error;
mod load_trace;
mod pairing;
mod presenter;
mod shading;
#[cfg(all(test, target_os = "linux"))]
mod shading_bench;
mod test_profile;

use std::{
    env, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::ExitCode,
};
use top_runtime::{Event, FrameReceiver, Runtime, config::Config};
use top_session::{DebugSession, Format, MdLoadError, MdSettings};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            crate::diagnostic_log::stderr!("topemu: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(windows)]
    if args.len() > 1
        || args
            .first()
            .is_some_and(|option| option.to_string_lossy().starts_with('-'))
    {
        top_platform_sdl::attach_parent_console();
    }

    match args.as_slice() {
        [option] if option == "--help" || option == "-h" => {
            println!(
                "Usage: topemu [ROM]\n       topemu --headless --script FILE\n       topemu --headless-mega-cd BIOS [FIELDS] [--region usa|europe|japan]\n       topemu --headless-cd ROM CUE|- BIOS [FIELDS]\n       topemu --headless ROM --device megasd [--cue PATH] [--firmware 1.03|1.04]"
            );
            Ok(())
        }
        [mode, option, path] if mode == "--headless" && option == "--script" => {
            headless::run(Path::new(path))
        }
        [mode, bios, rest @ ..] if mode == "--headless-mega-cd" => {
            let (fields, region) = match rest {
                [] => (None, None),
                [fields] => (Some(fields), None),
                [option, region] if option == "--region" => (None, Some(region)),
                [fields, option, region] if option == "--region" => (Some(fields), Some(region)),
                _ => {
                    return Err(io::Error::other(
                        "Expected BIOS [FIELDS] [--region usa|europe|japan]",
                    ));
                }
            };
            let fields = fields.map_or(Ok(3), |fields| {
                fields
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| io::Error::other("FIELDS must be a number"))
            })?;
            let region = region
                .map(|region| headless::MegaCdRegion::parse(&region.to_string_lossy()))
                .transpose()?;
            headless::run_mega_cd(Path::new(bios), fields, region)
        }
        [mode, rom, cue, bios] if mode == "--headless-cd" => {
            headless::run_cd(Path::new(rom), Path::new(cue), Path::new(bios), 3)
        }
        [mode, rom, cue, bios, fields] if mode == "--headless-cd" => {
            let fields = fields
                .to_string_lossy()
                .parse()
                .map_err(|_| io::Error::other("FIELDS must be a number"))?;
            headless::run_cd(Path::new(rom), Path::new(cue), Path::new(bios), fields)
        }
        [mode, rom, device, name, rest @ ..]
            if mode == "--headless" && device == "--device" && name == "megasd" =>
        {
            let mut cue = None;
            let mut firmware = None;
            for pair in rest.chunks(2) {
                match pair {
                    [key, value] if key == "--cue" => cue = Some(Path::new(value)),
                    [key, value] if key == "--firmware" => {
                        firmware = Some(value.to_str().ok_or_else(|| {
                            io::Error::other("MegaSD firmware must be 1.03 or 1.04.")
                        })?);
                    }
                    _ => {
                        return Err(io::Error::other(
                            "Expected --cue PATH or --firmware 1.03|1.04.",
                        ));
                    }
                }
            }
            headless::run_megasd(Path::new(rom), cue, firmware)
        }
        [] => desktop::run(None),
        [path] if !path.to_string_lossy().starts_with('-') => {
            desktop::run(Some(PathBuf::from(path)))
        }
        _ => Err(io::Error::other(
            "usage: topemu [ROM], topemu --headless --script FILE, topemu --headless-mega-cd BIOS [FIELDS] [--region usa|europe|japan], topemu --headless-cd ROM CUE|- BIOS [FIELDS], or topemu --headless ROM --device megasd [--cue PATH] [--firmware 1.03|1.04]",
        )),
    }
}

pub(crate) struct GameRuntime {
    runtime: Runtime,
    frames: FrameReceiver,
    tag: u64,
    diagnostic_log: Option<diagnostic_log::Log>,
    media: Option<top_session::MountedMedia>,
}

impl GameRuntime {
    fn new((runtime, frames): (Runtime, FrameReceiver)) -> Self {
        Self {
            runtime,
            frames,
            tag: 0,
            diagnostic_log: None,
            media: None,
        }
    }

    fn send(&mut self, command: top_runtime::Command) -> io::Result<u64> {
        self.tag += 1;
        if let Some(log) = &self.diagnostic_log {
            log.command(self.tag, &command);
        }
        self.runtime.send(self.tag, command)?;
        Ok(self.tag)
    }

    fn drain(&self, out: &mut Vec<Event>) {
        self.runtime.events().drain_frame(out);
    }
}

fn settings(config: &Config, key: &str) -> MdSettings {
    configure_settings(MdSettings::default(), config, key)
}

fn family_settings(config: &Config, key: &str, family: top_content::Family) -> MdSettings {
    let mut settings = MdSettings::default();
    if family == top_content::Family::S32x {
        settings.add_s32x_hacks();
    }
    configure_settings(settings, config, key)
}

fn configure_settings(mut settings: MdSettings, config: &Config, key: &str) -> MdSettings {
    for (name, value) in config
        .options
        .iter()
        .filter(|(name, _)| name.as_str() != top_session::X32_FAST_CARTRIDGE_ROM_KEY)
        .chain(config.game_options.get(key).into_iter().flatten())
    {
        // Keep choices from newer editions in the config, as in the settings UI.
        let _ = settings.select(name, value);
    }
    // An unknown board key, from a newer edition, stays in the file and
    // runs as "Auto".
    if let Some(board) = config.game_boards.get(key) {
        let _ = settings.set_cartridge_board(board);
    }
    settings
}

#[cfg(test)]
#[test]
fn md_video_area_defaults_to_active_and_honors_saved_full_aperture() {
    use top_host_api::OptionSet;

    let mut config = Config::default();
    assert_eq!(
        settings(&config, "game").value("md_aperture"),
        Some("active")
    );
    config
        .options
        .insert("md_aperture".into(), "aperture".into());
    assert_eq!(
        settings(&config, "game").value("md_aperture"),
        Some("aperture")
    );
}

#[cfg(test)]
#[test]
fn game_mix_inherits_global_and_overrides_only_its_entries() {
    let mut config = Config::default();
    config.options.insert("md_mix_profile".into(), "cdx".into());
    config.options.insert("md_dac".into(), "off".into());
    let game = config.game_options.entry("game".into()).or_default();
    game.insert("md_mix_profile".into(), "custom".into());
    game.insert("md_psg_volume".into(), "150".into());
    assert_eq!(settings(&config, "another").audio_mix().psg_percent, 59);
    let mix = settings(&config, "game").audio_mix();
    assert_eq!(
        (mix.fm_percent, mix.psg_percent, mix.fm_enabled),
        (100, 150, 0x3f)
    );
}

fn svp_irom(path: &Path) -> io::Result<Vec<u8>> {
    top_runtime::firmware::Slot::Svp
        .read(path)
        .map_err(|_| io::Error::other(load_error::SvpIromFile(path.to_owned())))
}

fn native(
    settings: &MdSettings,
    rom: &[u8],
    firmware: &bios::MdFirmware,
    save: Option<&[u8]>,
) -> io::Result<DebugSession> {
    let tmss = firmware.tmss(settings)?;
    let load = |tmss, irom: &[u8]| {
        settings.load_with_save(rom, Format::Auto, tmss, irom, NonZeroU64::MIN, save)
    };
    let loaded = load(tmss.clone(), &[]);
    let wants_svp = matches!(loaded, Err(MdLoadError::SvpIromMissing))
        || loaded
            .as_ref()
            .is_ok_and(DebugSession::using_svp_cartridge_boot);
    let loaded = if wants_svp && let Some(path) = &firmware.svp {
        load(tmss, &svp_irom(path)?)
    } else {
        loaded
    };
    loaded.map_err(|error| io::Error::other(load_error::Refused(error)))
}

fn game_key(rom: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(rom))
}

fn mdplus_firmware(value: Option<&str>) -> io::Result<top_session::MegaSdFirmware> {
    match value.unwrap_or("1.04") {
        "1.03" => Ok(top_session::MegaSdFirmware::V103),
        "1.04" => Ok(top_session::MegaSdFirmware::V104),
        _ => Err(io::Error::other("MegaSD firmware must be 1.03 or 1.04.")),
    }
}

/// SDL initialization, driver hints and device counters are process-wide.
/// Hold this until every SDL handle owned by the test has been dropped.
#[cfg(test)]
static SDL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
