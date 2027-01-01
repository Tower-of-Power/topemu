// SPDX-License-Identifier: MPL-2.0
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod attached;
mod bios;
mod console;
mod desktop;
mod diagnostic_log;
mod disc_target;
mod family;
mod folders;
mod games_index;
mod headless;
mod headless_movie;
mod launch;
mod library;
mod load_error;
mod load_trace;
mod mcp;
mod pack;
mod pairing;
mod patch_text;
mod presenter;
#[cfg(test)]
mod sdl_tests;
mod shading;
#[cfg(all(test, target_os = "linux"))]
mod shading_bench;
mod test_profile;

use std::{
    env,
    ffi::OsString,
    io,
    net::SocketAddr,
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::ExitCode,
};
use top_runtime::{Event, FrameReceiver, Runtime, config::Config};
use top_session::{DebugSession, Format, MdLoadError, MdSettings};

const USAGE_HELP: &str = "Usage: topemu [ROM] [--gdb [ADDR]] [--gdb-read-only] [--gdb-write] [--living-room] [--console|--no-console] [--core ID-OR-PATH]\n       \
topemu --mcp [--config PATH] [--bios-dir DIR]\n       \
topemu --mcp-script FILE [--config PATH] [--bios-dir DIR]\n       \
topemu --headless --script FILE\n       \
topemu --headless-libretro ID-OR-PATH [ROM] [--fields N]\n       \
topemu --headless-mega-cd BIOS [FIELDS] [--region usa|europe|japan]\n       \
topemu --headless-cd ROM CUE|- BIOS [FIELDS]\n       \
topemu --headless-disc DISC BIOS [FIELDS] [--region usa|europe|japan] [--overlay PACK]...\n       \
topemu --headless ROM --device megasd [--cue PATH] [--firmware 1.03|1.04]\n       \
topemu --headless ROM --device m92 [--cue PATH] [--fields N]\n       \
topemu --headless XBAND --xband-game GAME [--fields N] [--no-offline-modem] [--keyboard]\n       \
topemu --headless ROM|DISC --overlay PACK [--overlay PACK]... [--fields N]\n       \
topemu --headless ROM --movie-out FILE [--fields N]\n       \
topemu --headless ROM --movie-in FILE [--verify]\n       \
topemu pack check FOLDER|ZIP [--base ROM|DISC]";

const USAGE_INLINE: &str = "usage: topemu [ROM] [--gdb [ADDR]] [--gdb-read-only] [--gdb-write] [--living-room] [--console|--no-console] [--core ID-OR-PATH], \
topemu --mcp [--config PATH] [--bios-dir DIR], \
topemu --mcp-script FILE [--config PATH] [--bios-dir DIR], \
topemu --headless --script FILE, \
topemu --headless-libretro ID-OR-PATH [ROM] [--fields N], \
topemu --headless-mega-cd BIOS [FIELDS] [--region usa|europe|japan], \
topemu --headless-cd ROM CUE|- BIOS [FIELDS], \
topemu --headless-disc DISC BIOS [FIELDS] [--region usa|europe|japan] [--overlay PACK]..., \
topemu --headless ROM --device megasd [--cue PATH] [--firmware 1.03|1.04], \
topemu --headless ROM --device m92 [--cue PATH] [--fields N], \
topemu --headless XBAND --xband-game GAME [--fields N] [--no-offline-modem] [--keyboard], \
topemu --headless ROM|DISC --overlay PACK [--overlay PACK]... [--fields N], \
topemu --headless ROM --movie-out FILE [--fields N], \
topemu --headless ROM --movie-in FILE [--verify], \
or topemu pack check FOLDER|ZIP [--base ROM|DISC]";

const DEFAULT_HEADLESS_LIBRETRO_FIELDS: u32 = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GdbLaunch {
    pub addr: SocketAddr,
    pub config: top_runtime::gdb::GdbConfig,
    pub pce_writes: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct DesktopArgs {
    pub rom: Option<PathBuf>,
    pub core: Option<PathBuf>,
    pub gdb: Option<GdbLaunch>,
    /// `--living-room`: start in the living room, full screen (UX-D5,
    /// ADR-0024 §10), whatever the "Start in living room" setting says.
    pub living_room: bool,
}

fn looks_like_socket_addr(text: &str) -> bool {
    if text.starts_with('[') {
        return true;
    }
    let Some((host, rest)) = text.rsplit_once(':') else {
        return false;
    };
    !(host.len() == 1
        && host.as_bytes()[0].is_ascii_alphabetic()
        && (rest.starts_with('\\') || rest.starts_with('/')))
}

fn parse_gdb_addr(text: &str) -> io::Result<SocketAddr> {
    let addr: SocketAddr = text
        .parse()
        .map_err(|_| io::Error::other(format!("gdb: invalid address {text:?}")))?;
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("gdb: refusing non-loopback address {addr}"),
        ));
    }
    Ok(addr)
}

#[allow(clippy::too_many_lines)] // Parses all desktop CLI flags in one pass.
pub(crate) fn parse_desktop_args(args: &[OsString]) -> io::Result<DesktopArgs> {
    let has_headless = args
        .iter()
        .any(|arg| arg.to_string_lossy().starts_with("--headless"));
    let has_gdb = args.iter().any(|arg| {
        let s = arg.to_string_lossy();
        s == "--gdb"
            || s.starts_with("--gdb=")
            || matches!(s.as_ref(), "--gdb-read-only" | "--gdb-write")
    });
    if has_headless && has_gdb {
        return Err(io::Error::other(
            "gdb: --gdb is not supported with headless modes",
        ));
    }
    if has_headless {
        return Err(io::Error::other(USAGE_INLINE));
    }

    let mut rom: Option<PathBuf> = None;
    let mut core: Option<PathBuf> = None;
    let mut gdb_seen = false;
    let mut gdb_addr: Option<SocketAddr> = None;
    let mut gdb_read_only = false;
    let mut gdb_write = false;
    let mut living_room = false;

    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if let Some(text) = arg.to_str() {
            if text == "--core" {
                if core.is_some() {
                    return Err(io::Error::other("core: --core may only be specified once"));
                }
                let Some(next) = args.get(index) else {
                    return Err(io::Error::other("core: --core requires an ID or path"));
                };
                if next.to_string_lossy().starts_with('-') {
                    return Err(io::Error::other("core: --core requires an ID or path"));
                }
                core = Some(PathBuf::from(next));
                index += 1;
                continue;
            }
            if let Some(path_text) = text.strip_prefix("--core=") {
                if core.is_some() {
                    return Err(io::Error::other("core: --core may only be specified once"));
                }
                if path_text.is_empty() {
                    return Err(io::Error::other("core: --core requires an ID or path"));
                }
                core = Some(PathBuf::from(path_text));
                continue;
            }
            if text == "--gdb" {
                if gdb_seen {
                    return Err(io::Error::other("gdb: --gdb may only be specified once"));
                }
                gdb_seen = true;
                if let Some(next) = args.get(index)
                    && !next.to_string_lossy().starts_with('-')
                {
                    if let Some(next_str) = next.to_str()
                        && let Ok(parsed) = next_str.parse::<SocketAddr>()
                    {
                        if !parsed.ip().is_loopback() {
                            return Err(io::Error::new(
                                io::ErrorKind::PermissionDenied,
                                format!("gdb: refusing non-loopback address {parsed}"),
                            ));
                        }
                        gdb_addr = Some(parsed);
                        index += 1;
                    } else {
                        let another_positional = args[index + 1..]
                            .iter()
                            .any(|tail| !tail.to_string_lossy().starts_with('-'));
                        let addr_shaped = next.to_str().is_some_and(looks_like_socket_addr);
                        if rom.is_some() || another_positional || addr_shaped {
                            return Err(io::Error::other(format!(
                                "gdb: invalid address {:?}",
                                next.to_string_lossy()
                            )));
                        }
                    }
                }
                continue;
            }
            if let Some(addr_text) = text.strip_prefix("--gdb=") {
                if gdb_seen {
                    return Err(io::Error::other("gdb: --gdb may only be specified once"));
                }
                gdb_seen = true;
                gdb_addr = Some(parse_gdb_addr(addr_text)?);
                continue;
            }
            if text == "--gdb-read-only" {
                gdb_read_only = true;
                continue;
            }
            if text == "--gdb-write" {
                gdb_write = true;
                continue;
            }
            if text == "--living-room" {
                living_room = true;
                continue;
            }
            if text.starts_with('-') {
                return Err(io::Error::other(USAGE_INLINE));
            }
        }
        if rom.is_some() {
            return Err(io::Error::other(USAGE_INLINE));
        }
        rom = Some(PathBuf::from(arg));
    }

    if gdb_read_only && !gdb_seen {
        return Err(io::Error::other("gdb: --gdb-read-only requires --gdb"));
    }
    if gdb_write && !gdb_seen {
        return Err(io::Error::other("gdb: --gdb-write requires --gdb"));
    }
    if gdb_write && gdb_read_only {
        return Err(io::Error::other(
            "gdb: --gdb-write conflicts with --gdb-read-only",
        ));
    }
    let gdb = if gdb_seen {
        let addr = gdb_addr.unwrap_or_else(|| {
            top_runtime::gdb::DEFAULT_ADDR
                .parse()
                .expect("valid default GDB address")
        });
        Some(GdbLaunch {
            addr,
            pce_writes: gdb_write,
            config: top_runtime::gdb::GdbConfig {
                allow_writes: !gdb_read_only,
            },
        })
    } else {
        None
    };
    Ok(DesktopArgs {
        rom,
        core,
        gdb,
        living_room,
    })
}

pub(crate) fn parse_headless_libretro_args(
    args: &[OsString],
) -> io::Result<(PathBuf, Option<PathBuf>, u32)> {
    let mut core: Option<PathBuf> = None;
    let mut rom: Option<PathBuf> = None;
    let mut fields: Option<u32> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if let Some(text) = arg.to_str() {
            if text == "--fields" {
                if fields.is_some() {
                    return Err(io::Error::other("--fields may only be specified once"));
                }
                let Some(value) = args.get(index) else {
                    return Err(io::Error::other("--fields requires a number"));
                };
                index += 1;
                let parsed = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| io::Error::other("FIELDS must be a number"))?;
                fields = Some(parsed);
                continue;
            }
            if let Some(value) = text.strip_prefix("--fields=") {
                if fields.is_some() {
                    return Err(io::Error::other("--fields may only be specified once"));
                }
                let parsed = value
                    .parse()
                    .map_err(|_| io::Error::other("FIELDS must be a number"))?;
                fields = Some(parsed);
                continue;
            }
            if text.starts_with('-') {
                return Err(io::Error::other("Expected ID-OR-PATH [ROM] [--fields N]"));
            }
        }
        if core.is_none() {
            core = Some(PathBuf::from(arg));
        } else if rom.is_none() {
            rom = Some(PathBuf::from(arg));
        } else {
            return Err(io::Error::other("Expected ID-OR-PATH [ROM] [--fields N]"));
        }
    }
    let core = core.ok_or_else(|| io::Error::other("Expected ID-OR-PATH [ROM] [--fields N]"))?;
    Ok((
        core,
        rom,
        fields.unwrap_or(DEFAULT_HEADLESS_LIBRETRO_FIELDS),
    ))
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result = if console::is_window(&args) {
        desktop::console_window::run()
    } else {
        run(&args)
    };
    match result {
        Ok(()) => {
            console::finish(None);
            ExitCode::SUCCESS
        }
        Err(error) => {
            crate::diagnostic_log::stderr!("topemu: {error}");
            console::finish(Some(error.to_string()));
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> io::Result<()> {
    #[cfg(windows)]
    if args.len() > 1
        || args
            .first()
            .is_some_and(|option| option.to_string_lossy().starts_with('-'))
    {
        top_platform_sdl::attach_parent_console();
    }

    match args {
        [option] if option == "--help" || option == "-h" => {
            println!("{USAGE_HELP}");
            println!("{}", launch::jag::usage());
            println!("{}", top_i18n::t!("a8-headless-usage"));
            Ok(())
        }
        [mode, option, path] if mode == "--headless" && option == "--script" => {
            headless::run(Path::new(path))
        }
        [mode, rest @ ..] if mode == "--headless-libretro" => {
            let (core, rom, fields) = parse_headless_libretro_args(rest)?;
            headless::run_libretro(&core, rom.as_deref(), fields)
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
            if mode == "--headless"
                && device == "--device"
                && matches!(name.to_str(), Some("megasd" | "m92")) =>
        {
            let mut cue = None;
            let mut firmware = None;
            let mut fields = 3;
            for pair in rest.chunks(2) {
                match pair {
                    [key, value] if key == "--cue" => cue = Some(Path::new(value)),
                    [key, value] if key == "--firmware" && name == "megasd" => {
                        firmware = Some(value.to_str().ok_or_else(|| {
                            io::Error::other("MegaSD firmware must be 1.03 or 1.04.")
                        })?);
                    }
                    [key, value] if key == "--fields" && name == "m92" => {
                        fields = value
                            .to_string_lossy()
                            .parse()
                            .map_err(|_| io::Error::other("FIELDS must be a number."))?;
                    }
                    _ => {
                        return Err(io::Error::other(if name == "m92" {
                            "Expected --cue PATH or --fields N."
                        } else {
                            "Expected --cue PATH or --firmware 1.03|1.04."
                        }));
                    }
                }
            }
            headless::run_cartridge_device(
                Path::new(rom),
                name.to_str().unwrap(),
                cue,
                firmware,
                fields,
            )
        }
        [mode, xband, flag, game, rest @ ..] if mode == "--headless" && flag == "--xband-game" => {
            run_headless_xband_args(xband, game, rest)
        }
        _ => run_other_mode(args),
    }
}

fn run_other_mode(args: &[OsString]) -> io::Result<()> {
    match args {
        [mode, family, rest @ ..] if mode == "--headless" && family == "--a8" => {
            headless::run_a8(rest)
        }
        [mode, rest @ ..] if mode == "--headless-disc" => headless::run_disc(rest),
        [mode, rom, rest @ ..]
            if mode == "--headless" && rest.first().is_some_and(|flag| flag == "--overlay") =>
        {
            let (packs, fields) = parse_overlay_args(rest)?;
            headless::run_overlay(Path::new(rom), packs, fields)
        }
        [mode, rom, rest @ ..]
            if mode == "--headless"
                && rest
                    .first()
                    .is_some_and(|flag| flag == "--movie-in" || flag == "--movie-out") =>
        {
            headless_movie::run(Path::new(rom), rest)
        }
        [mode, flag] if mode == "--jaguar" && flag == "--help" => {
            println!("{}", launch::jag::usage());
            Ok(())
        }
        [mode, rest @ ..] if mode == "--jaguar" => {
            let (rest, choice) = console::take_option(rest);
            let launch = launch::jag::Args::parse(&rest)?;
            console::start(choice);
            desktop::run_jaguar(launch)
        }
        [mode, options @ ..] if mode == "--mcp" => mcp::run(options),
        [mode, script, options @ ..] if mode == "--mcp-script" => {
            mcp::run_script(Path::new(script), options)
        }
        [command, action, rest @ ..] if command == "pack" && action == "check" => pack::check(rest),
        _ => {
            let (args, choice) = console::take_option(args);
            let launch = parse_desktop_args(&args)?;
            console::start(choice);
            desktop::run(launch)
        }
    }
}

/// The overlays in the order they apply, and how many fields to run.
fn parse_overlay_args(args: &[OsString]) -> io::Result<(Vec<PathBuf>, u32)> {
    let mut packs = Vec::new();
    let mut fields = None;
    for pair in args.chunks(2) {
        match pair {
            [key, pack] if key == "--overlay" => packs.push(PathBuf::from(pack)),
            [key, value] if key == "--fields" && fields.is_none() => {
                let value = value.to_string_lossy().parse();
                fields = Some(value.map_err(|_| io::Error::other("FIELDS must be a number."))?);
            }
            _ => return Err(io::Error::other("Expected --overlay PACK or --fields N.")),
        }
    }
    Ok((packs, fields.unwrap_or(3)))
}

fn run_headless_xband_args(xband: &OsString, game: &OsString, rest: &[OsString]) -> io::Result<()> {
    let mut fields = 3u32;
    let mut offline_modem = true;
    let mut keyboard = false;
    let mut idx = 0usize;
    while idx < rest.len() {
        match rest[idx].to_str() {
            Some("--fields") => {
                let value = rest
                    .get(idx + 1)
                    .ok_or_else(|| io::Error::other("Expected number after --fields."))?;
                fields = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| io::Error::other("FIELDS must be a number."))?;
                idx += 2;
            }
            Some("--no-offline-modem") => {
                offline_modem = false;
                idx += 1;
            }
            Some("--keyboard") => {
                keyboard = true;
                idx += 1;
            }
            _ => {
                return Err(io::Error::other(
                    "Expected [--fields N] [--no-offline-modem] [--keyboard].",
                ));
            }
        }
    }
    headless::run_snes_xband(
        Path::new(xband),
        Path::new(game),
        fields,
        offline_modem,
        keyboard,
    )
}

pub(crate) struct GameRuntime {
    runtime: Runtime,
    execution: Option<top_host_api::ExecutionReport>,
    frames: FrameReceiver,
    tag: u64,
    diagnostic_log: Option<diagnostic_log::Log>,
    media: Option<top_session::MountedMedia>,
    hosted_snapshot: Option<top_runtime::libretro::HostedCoreSnapshot>,
}

impl GameRuntime {
    fn new((runtime, frames): (Runtime, FrameReceiver)) -> Self {
        Self {
            runtime,
            frames,
            execution: None,
            tag: 0,
            diagnostic_log: None,
            media: None,
            hosted_snapshot: None,
        }
    }

    #[cfg(any(unix, windows))]
    fn new_libretro(
        (runtime, frames, snapshot): (
            Runtime,
            FrameReceiver,
            top_runtime::libretro::HostedCoreSnapshot,
        ),
    ) -> Self {
        Self {
            runtime,
            frames,
            execution: None,
            tag: 0,
            diagnostic_log: None,
            media: None,
            hosted_snapshot: Some(snapshot),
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

/// Settings for one cartridge, with the region its header declares.
fn cartridge_settings(
    config: &Config,
    key: &str,
    family: top_content::Family,
    bytes: &[u8],
) -> MdSettings {
    let mut settings = family_settings(config, key, family);
    settings.detect_region(top_content::cartridge_region(bytes, bytes.len() as u64));
    settings
}

fn configure_settings(mut settings: MdSettings, config: &Config, key: &str) -> MdSettings {
    for (name, value) in config
        .options
        .iter()
        .filter(|(name, _)| name.as_str() != top_session::X32_FAST_CARTRIDGE_ROM_KEY)
        .chain(config.game_options.get(key).into_iter().flatten())
    {
        // The legacy row still binds old states. It is never a direct launch input.
        if name != top_session::X32CD_PROFILE_KEY {
            let _ = settings.select(name, value);
        }
    }
    if top_host_api::OptionSet::value(&settings, top_session::X32CD_PROFILE_KEY).is_some() {
        let profile = config.launch_profile(top_ui::game_list::System::X32Cd, key);
        // The native row and existing files retain the schedule's original spelling.
        let schedule = match profile {
            top_host_api::ExecutionProfile::Fast => "play",
            top_host_api::ExecutionProfile::Exact | top_host_api::ExecutionProfile::Play => "exact",
        };
        let _ = settings.select(top_session::X32CD_PROFILE_KEY, schedule);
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
    assert_eq!(settings(&config, "another").audio_mix().psg_percent, 60);
    let mix = settings(&config, "game").audio_mix();
    assert_eq!(
        (mix.fm_percent, mix.psg_percent, mix.fm_enabled),
        (100, 150, 0x3f)
    );
}

fn svp_irom(path: &Path) -> io::Result<Vec<u8>> {
    top_runtime::firmware::Slot::Svp
        .read(path)
        .map_err(|cause| {
            io::Error::other(load_error::SvpIromFile {
                path: path.to_owned(),
                cause,
            })
        })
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
    let loaded = if wants_svp && let Some(path) = firmware.svp() {
        load(tmss, &svp_irom(path)?)
    } else {
        loaded
    };
    loaded.map_err(|error| io::Error::other(load_error::Refused(error)))
}

fn game_key(rom: &[u8]) -> String {
    top_runtime::content_key::image(rom)
}

fn mdplus_firmware(value: Option<&str>) -> io::Result<top_session::MegaSdFirmware> {
    match value.unwrap_or("1.04") {
        "1.03" => Ok(top_session::MegaSdFirmware::V103),
        "1.04" => Ok(top_session::MegaSdFirmware::V104),
        _ => Err(io::Error::other("MegaSD firmware must be 1.03 or 1.04.")),
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    use top_runtime::gdb::{DEFAULT_ADDR, GdbConfig};

    fn parse(items: &[&str]) -> io::Result<DesktopArgs> {
        let args: Vec<OsString> = items.iter().map(OsString::from).collect();
        parse_desktop_args(&args)
    }

    #[test]
    fn desktop_args_plain_and_rom_only() {
        assert_eq!(parse(&[]).unwrap(), DesktopArgs::default());
        assert_eq!(
            parse(&["game.md"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: None,
                living_room: false,
            }
        );
    }

    #[test]
    fn desktop_args_gdb_default_and_explicit_addresses() {
        let default_addr: SocketAddr = DEFAULT_ADDR.parse().unwrap();
        assert_eq!(
            parse(&["game.md", "--gdb"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: default_addr,
                    pce_writes: false,
                    config: GdbConfig { allow_writes: true },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--gdb"]).unwrap(),
            DesktopArgs {
                rom: None,
                core: None,
                gdb: Some(GdbLaunch {
                    addr: default_addr,
                    pce_writes: false,
                    config: GdbConfig { allow_writes: true },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["game.md", "--gdb", "127.0.0.1:0", "--gdb-read-only"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: "127.0.0.1:0".parse().unwrap(),
                    pce_writes: false,
                    config: GdbConfig {
                        allow_writes: false,
                    },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--gdb", "127.0.0.1:2345", "game.md"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: default_addr,
                    pce_writes: false,
                    config: GdbConfig { allow_writes: true },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--gdb", "game.md"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: default_addr,
                    pce_writes: false,
                    config: GdbConfig { allow_writes: true },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--gdb", "--gdb-read-only", "game.md"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: default_addr,
                    pce_writes: false,
                    config: GdbConfig {
                        allow_writes: false,
                    },
                }),
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--gdb=[::1]:0", "game.md"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: Some(GdbLaunch {
                    addr: "[::1]:0".parse().unwrap(),
                    pce_writes: false,
                    config: GdbConfig { allow_writes: true },
                }),
                living_room: false,
            }
        );
    }

    #[test]
    fn desktop_pce_gdb_writes_require_explicit_opt_in() {
        let defaults = parse(&["--gdb", "game.pce"]).unwrap().gdb.unwrap();
        assert!(!defaults.pce_writes);
        let writable = parse(&["--gdb", "--gdb-write", "game.pce"])
            .unwrap()
            .gdb
            .unwrap();
        assert!(writable.pce_writes);
        assert!(parse(&["--gdb-write", "game.pce"]).is_err());
        assert!(parse(&["--gdb", "--gdb-write", "--gdb-read-only"]).is_err());
    }

    #[test]
    fn desktop_args_reject_invalid_gdb_flags_and_addresses() {
        for bad in [
            &["--gdb-read-only"][..],
            &["game.md", "--gdb-read-only"],
            &["game.md", "--gdb", "not-an-address"],
            &["--gdb", "not-an-address", "game.md"],
            &["--gdb", "127.0.0.1:99999"],
            &["--gdb=not-an-address", "game.md"],
            &["--gdb", "--gdb", "game.md"],
            &["--headless", "--script", "s.txt", "--gdb"],
            &["--gdb", "--headless", "--script", "s.txt"],
            &["a.md", "b.md"],
            &["--unknown"],
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }
        let non_loopback = parse(&["--gdb", "0.0.0.0:2345", "game.md"]).unwrap_err();
        assert_eq!(non_loopback.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn desktop_args_living_room_flag_starts_in_the_living_room() {
        assert!(!parse(&[]).unwrap().living_room);
        assert!(!parse(&["game.md"]).unwrap().living_room);
        assert_eq!(
            parse(&["--living-room"]).unwrap(),
            DesktopArgs {
                rom: None,
                core: None,
                gdb: None,
                living_room: true,
            }
        );
        assert_eq!(
            parse(&["game.md", "--living-room"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.md")),
                core: None,
                gdb: None,
                living_room: true,
            }
        );
        // It never takes the place of the address after --gdb.
        let with_gdb = parse(&["--gdb", "--living-room", "game.md"]).unwrap();
        assert!(with_gdb.living_room);
        assert_eq!(with_gdb.rom, Some(PathBuf::from("game.md")));
        assert!(with_gdb.gdb.is_some());
        assert!(parse(&["--living-rooms"]).is_err());
        assert!(USAGE_HELP.contains("topemu --mcp ["));
        assert!(USAGE_INLINE.contains("topemu --mcp-script FILE"));
        assert!(USAGE_HELP.contains("[--living-room]"));
        assert!(USAGE_INLINE.contains("[--living-room]"));
    }

    #[test]
    fn usage_documents_desktop_gdb_flags() {
        assert!(USAGE_HELP.contains("topemu [ROM] [--gdb [ADDR]] [--gdb-read-only]"));
        assert!(USAGE_INLINE.contains("--gdb [ADDR]"));
        assert!(USAGE_INLINE.contains("--gdb-read-only"));
        assert!(USAGE_HELP.contains("[--core ID-OR-PATH]"));
        assert!(USAGE_INLINE.contains("[--core ID-OR-PATH]"));
        assert!(USAGE_HELP.contains("--headless-libretro ID-OR-PATH [ROM] [--fields N]"));
        assert!(USAGE_INLINE.contains("--headless-libretro ID-OR-PATH [ROM] [--fields N]"));
    }

    #[test]
    fn overlay_args_keep_the_order_of_the_chain() {
        let parse = |items: &[&str]| {
            let args: Vec<OsString> = items.iter().map(OsString::from).collect();
            parse_overlay_args(&args)
        };
        assert_eq!(
            parse(&["--overlay", "b", "--fields", "9", "--overlay", "a.zip"]).unwrap(),
            (vec!["b".into(), "a.zip".into()], 9)
        );
        assert_eq!(parse(&["--overlay", "b"]).unwrap(), (vec!["b".into()], 3));
        for bad in [
            &["--overlay"][..],
            &["--overlay", "a", "--fields", "x"],
            &["--overlay", "a", "--fields", "1", "--fields", "2"],
            &["--overlay", "a", "--cue", "b"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn desktop_args_core_flag_and_headless_libretro_parsing() {
        assert_eq!(
            parse(&["--core", "cores/example.so"]).unwrap(),
            DesktopArgs {
                rom: None,
                core: Some(PathBuf::from("cores/example.so")),
                gdb: None,
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--core", "cores/example.so", "game.rom"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.rom")),
                core: Some(PathBuf::from("cores/example.so")),
                gdb: None,
                living_room: false,
            }
        );
        assert_eq!(
            parse(&["--core=cores/example.so", "game.rom"]).unwrap(),
            DesktopArgs {
                rom: Some(PathBuf::from("game.rom")),
                core: Some(PathBuf::from("cores/example.so")),
                gdb: None,
                living_room: false,
            }
        );
        for bad in [
            &["--core"][..],
            &["--core="],
            &["--core", "--living-room"],
            &["--core", "a.so", "--core", "b.so"],
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }

        let parse_hl = |items: &[&str]| {
            let args: Vec<OsString> = items.iter().map(OsString::from).collect();
            parse_headless_libretro_args(&args)
        };
        assert_eq!(
            parse_hl(&["core.so"]).unwrap(),
            (
                PathBuf::from("core.so"),
                None,
                DEFAULT_HEADLESS_LIBRETRO_FIELDS
            )
        );
        assert_eq!(
            parse_hl(&["core.so", "game.bin"]).unwrap(),
            (
                PathBuf::from("core.so"),
                Some(PathBuf::from("game.bin")),
                DEFAULT_HEADLESS_LIBRETRO_FIELDS,
            )
        );
        assert_eq!(
            parse_hl(&["core.so", "game.bin", "--fields", "12"]).unwrap(),
            (
                PathBuf::from("core.so"),
                Some(PathBuf::from("game.bin")),
                12
            )
        );
        assert_eq!(
            parse_hl(&["core.so", "--fields=5"]).unwrap(),
            (PathBuf::from("core.so"), None, 5)
        );
        for bad in [
            &[][..],
            &["core.so", "--fields"],
            &["core.so", "--fields", "abc"],
            &["core.so", "--fields", "1", "--fields", "2"],
            &["core.so", "a.bin", "b.bin"],
            &["core.so", "--unknown"],
        ] {
            assert!(parse_hl(bad).is_err(), "expected error for {bad:?}");
        }
    }
}
