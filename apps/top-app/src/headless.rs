// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
    thread,
    time::{Duration, Instant},
};

use crate::test_profile::SYNTHETIC;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use top_gfx::{GfxBackend, reference::Reference};
use top_host_api::{HostEvent, HostEventKind, RuleId, StepUnit, StopReason};
use top_runtime::{
    AudioConfig, Command, Event, MonotonicClock, NullAudioDevice, Reply, Runtime, RuntimeOptions,
    atomic_replace, config::ConfigFile,
};
use top_session::{DacProfile, M68K};
use top_ui::{
    UiBridge, UiInput,
    game_list::GameId,
    shell::{RunningGame, Shell, ShellModel},
};

use crate::{
    GameRuntime, native,
    presenter::{Presenter, shell_status},
    settings,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    #[serde(default)]
    config: Option<PathBuf>,
    #[serde(default)]
    synthetic_dac: bool,
    #[cfg(target_os = "linux")]
    opengl: Option<OpenGl>,
    commands: Vec<Action>,
}

#[cfg(target_os = "linux")]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenGl {
    shader: Option<ShaderChoice>,
}

#[cfg(target_os = "linux")]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ShaderChoice {
    BuiltIn(String),
    File(PathBuf),
}

/// Explicit no-disc machine region, shared by script and trace CLI entry points.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MegaCdRegion {
    Usa,
    Europe,
    Japan,
}

impl MegaCdRegion {
    pub(crate) fn parse(value: &str) -> io::Result<Self> {
        match value {
            "usa" => Ok(Self::Usa),
            "europe" => Ok(Self::Europe),
            "japan" => Ok(Self::Japan),
            _ => Err(io::Error::other(
                "Mega CD region must be usa, europe or japan",
            )),
        }
    }

    const fn core(self) -> top_session::CdRegion {
        match self {
            Self::Usa => top_session::CdRegion::Usa,
            Self::Europe => top_session::CdRegion::Europe,
            Self::Japan => top_session::CdRegion::Japan,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    OpenA8 {
        options: Box<top_runtime::launch::a8::Options>,
    },
    OpenDisc {
        backup_cart_kib: Option<u16>,
        disc: PathBuf,
        bios: PathBuf,
        region: Option<MegaCdRegion>,
        /// Overlay packs, laid over the disc in this order.
        #[serde(default)]
        overlays: Vec<PathBuf>,
    },
    Tray {
        open: bool,
    },
    Insert {
        index: u32,
    },
    Open {
        rom: PathBuf,
        symbols: Option<PathBuf>,
        adapter: Option<AdapterFiles>,
        device: Option<String>,
        cue: Option<PathBuf>,
        firmware: Option<String>,
        #[serde(default)]
        xband_game: Option<PathBuf>,
        #[serde(default)]
        xband_keyboard: bool,
        #[serde(default)]
        xband_no_offline_modem: bool,
        /// Overlay packs for a ROM or a disc, in the order they apply.
        #[serde(default)]
        overlays: Vec<PathBuf>,
    },
    VideoView {
        view: String,
    },
    OpenMegaCd {
        backup_cart_kib: Option<u16>,
        region: Option<MegaCdRegion>,
        bios: Option<PathBuf>,
        bram: Option<PathBuf>,
        #[serde(default)]
        strict: bool,
    },
    OpenCd {
        rom: PathBuf,
        #[serde(default)]
        cue: Option<PathBuf>,
        bios: PathBuf,
    },
    OpenLibretro {
        core: PathBuf,
        #[serde(default)]
        rom: Option<PathBuf>,
        #[serde(default)]
        options: BTreeMap<String, String>,
    },
    Play {
        fields: u32,
        #[serde(default)]
        input: Vec<PadChange>,
    },
    Save {
        path: PathBuf,
    },
    Load {
        path: PathBuf,
    },
    ImportBram {
        path: PathBuf,
    },
    ExportBram {
        path: PathBuf,
    },
    Pause,
    FrameStep,
    BreakAt {
        label: String,
    },
    Hit {
        within_fields: u32,
    },
    Step,
    ClearBreakpoint,
    Continue {
        fields: u32,
    },
    Capture {
        path: PathBuf,
    },
    Screenshot {
        path: PathBuf,
    },
    Quit,
}

struct M92Request<'a> {
    cue: Option<&'a Path>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterFiles {
    m68k: PathBuf,
    master: PathBuf,
    slave: PathBuf,
    sram: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PadChange {
    field: u32,
    port: u32,
    buttons: u16,
}

#[derive(Default, Serialize)]
struct Transcript {
    frames: Vec<Frame>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    a8_frames: Vec<top_runtime::launch::a8::FrameDigest>,
    screenshots: Vec<String>,
    warnings: Vec<String>,
    frame_pumps: u64,
    /// Times the core found the event queue full and waited for the shell.
    event_stalls: u64,
    window_attempts: u64,
    audio_device_attempts: u64,
    /// The most windows SDL itself reported open after any field or at quit.
    sdl_windows: u64,
}

#[derive(Serialize)]
struct Frame {
    edge: u64,
    vid2: Option<String>,
    aud1: Option<String>,
    stop_rules: Vec<u64>,
    field_finalized: bool,
}

pub(crate) fn run_a8(args: &[std::ffi::OsString]) -> io::Result<()> {
    let options = top_runtime::launch::a8::parse_cli(args.iter().cloned())
        .map_err(crate::launch::a8::error)?;
    let session = crate::launch::a8::prepare(
        options,
        Path::new("."),
        &top_runtime::config::Config::default(),
        |digest| println!("{digest}"),
    )?;
    let seed = session.boot_identity().seed;
    println!("a8 power-on seed={} origin={seed:?}", seed.value());
    Ok(())
}

pub(crate) fn run(path: &Path) -> io::Result<()> {
    let script: Script = serde_json::from_slice(&fs::read(path)?)?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    #[cfg(target_os = "linux")]
    if let Some(gl) = &script.opengl {
        use top_gfx_gl::{BuiltIn, EglDevice, GlBackend, Preset, Shader};

        let device = std::env::var_os("TOP_GL_RENDER_NODE")
            .map_or(EglDevice::Surfaceless, |path| {
                EglDevice::RenderNode(path.into())
            });
        let backend = GlBackend::new(&device).map_err(io::Error::other)?;
        eprintln!("topemu: OpenGL renderer: {}", backend.renderer().unwrap());
        let mut presenter = Presenter::new(backend);
        presenter.shader = match &gl.shader {
            None => None,
            Some(ShaderChoice::File(path)) => Some(
                presenter
                    .backend
                    .shader_runtime()
                    .unwrap()
                    .create_chain(&base.join(path)),
            ),
            Some(ShaderChoice::BuiltIn(name)) => {
                let built_in = BuiltIn::ALL
                    .into_iter()
                    .find(|shader| shader.name() == name)
                    .ok_or_else(|| io::Error::other(format!("unknown built-in shader: {name}")))?;
                Some(Box::new(Shader::new(Preset::BuiltIn(built_in))))
            }
        };
        return run_on(base, script, presenter, "OpenGL");
    }
    run_on(
        base,
        script,
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// Apply the game's own region to a script that brings a settings file.
///
/// Without one the console stays the USA one, whatever the game declares, so
/// tests and benches keep the machine they were written for. A script picks
/// another with `md_region` in its file.
fn automatic_region(
    mut settings: top_session::MdSettings,
    configured: bool,
    rom: &[u8],
) -> top_session::MdSettings {
    if configured {
        settings.detect_region(top_content::cartridge_region(rom, rom.len() as u64));
    }
    settings
}

fn run_on<B: GfxBackend>(
    base: &Path,
    script: Script,
    presenter: Presenter<B>,
    backend: &'static str,
) -> io::Result<()> {
    if !matches!(script.commands.last(), Some(Action::Quit)) {
        return Err(io::Error::other("the script must end with quit"));
    }
    let profile = script.synthetic_dac.then_some(SYNTHETIC);
    let config_file = script
        .config
        .map(|path| {
            let path = base.join(path);
            if path.with_file_name("Games").is_dir() {
                ConfigFile::open_desktop(path)
            } else {
                ConfigFile::open(path)
            }
        })
        .transpose()?;
    let warnings = config_file.as_ref().map_or_else(Vec::new, |file| {
        file.warnings().iter().map(ToString::to_string).collect()
    });
    let config = config_file.as_ref().map(|file| &file.settings);
    #[cfg(test)]
    let attempts_before = top_platform_sdl::device_creation_attempts();
    let sdl = top_platform_sdl::init_headless()?;
    let mut transcript = Transcript {
        warnings,
        ..Transcript::default()
    };
    let mut runner = Runner {
        saves: None,
        game: None,
        field_step_only: false,
        mars_view: None,
        presenter,
        backend,
        bridge: UiBridge::default(),
        shell: Shell::default(),
        breakpoint: None,
        shutdown: false,
        transcript: &mut transcript,
        sdl: &sdl,
    };
    for (index, action) in script.commands.into_iter().enumerate() {
        let result = runner.configured_action(action, base, profile, config);
        result
            .map_err(|error| io::Error::other(format!("script command {}: {error}", index + 1)))?;
    }
    let [windows, audio] = top_platform_sdl::device_creation_attempts();
    // Unit tests share a process with the offscreen window test. Their SDL
    // lifetimes are serialized, so only this run's attempts belong here.
    #[cfg(test)]
    let [windows, audio] = [windows - attempts_before[0], audio - attempts_before[1]];
    transcript.window_attempts = windows;
    transcript.audio_device_attempts = audio;
    transcript.sdl_windows = transcript.sdl_windows.max(sdl.open_windows());
    assert_eq!(
        [windows, audio, transcript.sdl_windows],
        [0, 0, 0],
        "headless window and playback-device attempts, and SDL's open windows"
    );
    serde_json::to_writer_pretty(io::stdout().lock(), &transcript)?;
    println!();
    Ok(())
}

struct Runner<'a, B> {
    saves: Option<PathBuf>,
    game: Option<GameRuntime>,
    field_step_only: bool,
    mars_view: Option<top_host_api::S32xView>,
    presenter: Presenter<B>,
    backend: &'static str,
    bridge: UiBridge,
    shell: Shell,
    breakpoint: Option<RuleId>,
    shutdown: bool,
    transcript: &'a mut Transcript,
    sdl: &'a top_platform_sdl::Headless,
}

fn disc_options(config: Option<&top_runtime::config::Config>) -> top_content::StreamOptions {
    top_content::StreamOptions {
        preload: config.and_then(top_runtime::config::Config::game_preload),
        ..top_content::StreamOptions::default()
    }
}

fn report_cd_import(prepared: &top_runtime::PreparedMdCd) {
    if prepared
        .manifest
        .provenance
        .files
        .iter()
        .any(|f| f.audio.is_some_and(|a| a.trim.is_mp3()))
    {
        eprintln!("topemu: MP3 cross-platform normalization is unqualified");
    }
    if !prepared.manifest.provenance.source_status.is_empty() {
        eprintln!("topemu: {}", prepared.manifest.provenance.source_status);
    }
    for warning in &prepared.manifest.provenance.warnings {
        eprintln!("topemu: {warning}");
    }
    let media = prepared.session.mounted_media();
    let disc_hash = sha2::digest::Output::<Sha256>::from(media.fingerprint);
    let bios_hash = sha2::digest::Output::<Sha256>::from(media.bios.sha256);
    eprintln!(
        "topemu: {} disc-set={disc_hash:x} bios={bios_hash:x} ({:?}, {:?}, {:?})",
        media.profile.unwrap_or("strict"),
        media.bios.region,
        media.bios.model,
        media.bios.status
    );
}

impl<B: GfxBackend> Runner<'_, B> {
    #[allow(clippy::too_many_lines)] // Dispatches all scripted headless actions in one match.
    fn configured_action(
        &mut self,
        action: Action,
        base: &Path,
        profile: Option<DacProfile>,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        match action {
            Action::Open {
                rom,
                symbols,
                adapter,
                device,
                cue,
                firmware,
                xband_game,
                xband_keyboard,
                xband_no_offline_modem,
                overlays,
            } => {
                let path = base.join(rom);
                if !overlays.is_empty() {
                    if xband_game.is_some()
                        || adapter.is_some()
                        || symbols.is_some()
                        || device.is_some()
                        || cue.is_some()
                        || firmware.is_some()
                        || profile.is_some()
                    {
                        return Err(io::Error::other(
                            "Overlays cannot be combined with xband_game, adapter, device, cue, firmware, symbols, or synthetic_dac.",
                        ));
                    }
                    let packs: Vec<_> = overlays.iter().map(|pack| base.join(pack)).collect();
                    return self.open_overlaid(&path, &packs, config);
                }
                if let Some(game) = xband_game {
                    if adapter.is_some()
                        || symbols.is_some()
                        || device.is_some()
                        || cue.is_some()
                        || firmware.is_some()
                    {
                        return Err(io::Error::other(
                            "SNES --xband-game cannot be combined with adapter, device, cue, firmware, or symbols.",
                        ));
                    }
                    return self.open_snes_xband(
                        &path,
                        &base.join(game),
                        !xband_no_offline_modem,
                        xband_keyboard,
                        config,
                    );
                }
                if device.as_deref() == Some("megasd") {
                    if adapter.is_some() || symbols.is_some() {
                        return Err(io::Error::other(
                            "MegaSD requires device megasd without adapter or symbols.",
                        ));
                    }
                    self.open_megasd(
                        &path,
                        cue.map(|p| base.join(p)),
                        firmware.as_deref(),
                        config,
                    )
                } else if !matches!(device.as_deref(), None | Some("m92")) {
                    Err(io::Error::other(
                        "The supported devices are megasd and m92.",
                    ))
                } else if firmware.is_some() || (device.is_none() && cue.is_some()) {
                    Err(io::Error::other(
                        "A CUE requires device megasd or m92. Firmware selection requires device megasd.",
                    ))
                } else {
                    let cue = cue.map(|path| base.join(path));
                    self.open(
                        &path,
                        symbols.map(|path| base.join(path)),
                        profile,
                        config,
                        adapter.map(|files| AdapterFiles {
                            m68k: base.join(files.m68k),
                            master: base.join(files.master),
                            slave: base.join(files.slave),
                            sram: files.sram.map(|path| base.join(path)),
                        }),
                        device.map(|_| M92Request {
                            cue: cue.as_deref(),
                        }),
                    )
                }
            }
            Action::OpenA8 { options } => self.open_a8(*options, base, config),
            Action::OpenDisc {
                backup_cart_kib,
                disc,
                bios,
                region,
                overlays,
            } => {
                let disc = base.join(disc);
                let overlays: Vec<_> = overlays.iter().map(|pack| base.join(pack)).collect();
                self.open_disc_boot(
                    Some(&base.join(bios)),
                    None,
                    false,
                    profile,
                    config,
                    region,
                    Some((disc.as_path(), overlays.as_slice())),
                    backup_cart_kib,
                )
            }
            Action::OpenMegaCd {
                backup_cart_kib,
                region,
                bios,
                bram,
                strict,
            } => self.open_mega_cd(
                bios.map(|p| base.join(p)).as_deref(),
                bram.map(|p| base.join(p)).as_deref(),
                strict,
                profile,
                config,
                region,
                backup_cart_kib,
            ),
            Action::OpenCd { rom, cue, bios } => self.open_cd(
                &base.join(&rom),
                cue.map(|path| base.join(path)),
                &base.join(bios),
                profile,
                config,
            ),
            Action::OpenLibretro { core, rom, options } => self.open_libretro(
                &base.join(core),
                rom.map(|path| base.join(path)).as_deref(),
                &options,
                config,
            ),
            action => self.action(action, base),
        }
    }

    #[allow(clippy::too_many_lines)] // One branch per cartridge family before the session spawns.
    fn open(
        &mut self,
        path: &Path,
        symbols: Option<PathBuf>,
        profile: Option<DacProfile>,
        config: Option<&top_runtime::config::Config>,
        adapter: Option<AdapterFiles>,
        m92: Option<M92Request<'_>>,
    ) -> io::Result<()> {
        if self.shutdown || self.game.is_some() {
            return Err(io::Error::other(
                "open requires a script with no loaded cartridge",
            ));
        }
        let defaults = top_runtime::config::Config::default();
        if crate::launch::pcfx::is_huexe(path)
            || crate::launch::ngcd::disc_extension(path)
            || crate::disc_target::is_playlist(path)
        {
            if adapter.is_some() || m92.is_some() {
                return Err(io::Error::other(
                    "Adapter firmware and live M92 require a 32X cartridge.",
                ));
            }
            return self.open_disc(config.unwrap_or(&defaults), path, symbols);
        }
        if let Some(start) = crate::launch::family::headless_set(config.unwrap_or(&defaults), path)
        {
            return self.open_family(start?.as_ref());
        }
        let (rom, source) = crate::launch::read(&top_content::Source::file(path))?;
        let key = crate::game_key(&rom);
        let resolution = crate::launch::resolve(&source, &rom, config.unwrap_or(&defaults), &key)
            .map_err(|error| {
            io::Error::other(crate::load_error::family_problem(error).summary)
        })?;
        if resolution.payload.family == top_content::Family::Atari7800 {
            use top_ui::settings::DataFolder;

            let config = config.unwrap_or(&defaults);
            let folders = crate::folders::headless_folders()?;
            let saves = self
                .saves
                .clone()
                .unwrap_or_else(|| folders.path(DataFolder::Saves, config));
            let bios = folders.path(DataFolder::Bios, config);
            let music = top_runtime::launch::a7800::cartridge_music(
                &rom,
                top_runtime::launch::a7800::BoardChoice::Auto,
                config.a7800_hsc.expansion(),
                source.member.is_none().then_some(source.path.as_path()),
            )
            .unwrap_or_else(|error| {
                eprintln!("BupChip music: {error}");
                None
            });
            let prepared = top_runtime::launch::a7800::Prepared::new_with_hsc(
                rom,
                top_runtime::launch::a7800::BoardChoice::Auto,
                config.a7800_hsc,
                |slot| crate::bios::path(config, slot.key()).map(Path::to_owned),
                Some(&bios),
                Some(&saves),
                music,
            )?;
            let (symbols, diagnostics) = if source.member.is_none() {
                crate::launch::a7800_symbols::discover(&source.path)
            } else {
                Default::default()
            };
            for message in diagnostics {
                eprintln!("{message}");
            }
            self.game = Some(GameRuntime::new(prepared.spawn_with_symbols(
                MonotonicClock::default(),
                RuntimeOptions::default(),
                symbols,
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        if resolution.payload.family == top_content::Family::Lynx {
            let config = config.unwrap_or(&defaults);
            return self.open_lynx(config, &key, &rom);
        }
        if resolution.payload.family == top_content::Family::GameBoyAdvance {
            let config = config.unwrap_or(&defaults);
            self.game = Some(GameRuntime::new(crate::launch::gba::headless(
                config,
                &key,
                rom,
                self.saves.as_deref(),
                top_content::gba::ImageKind::of(source.game_path()),
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        if resolution.payload.family == top_content::Family::Intellivision {
            return self.open_intv(config.unwrap_or(&defaults), &key, &rom, &source);
        }
        if resolution.payload.family == top_content::Family::Channelf {
            return self.open_channelf(config.unwrap_or(&defaults), &rom);
        }
        if resolution.payload.family == top_content::Family::N64 {
            return self.open_n64(config.unwrap_or(&defaults), &key, &rom);
        }
        if resolution.payload.family == top_content::Family::VirtualBoy {
            return self.open_vb(config.unwrap_or(&defaults), &key, rom);
        }
        if resolution.payload.family == top_content::Family::Atari5200 {
            return self.open_a5200(config.unwrap_or(&defaults), &key, &rom);
        }
        if resolution.payload.family == top_content::Family::Coleco {
            let config = config.unwrap_or(&defaults);
            return self.open_session(crate::launch::coleco::headless(config, &rom)?);
        }
        let family = resolution.payload.family;
        if let Some(runtime) = top_runtime::family::starting(family) {
            let config = config.unwrap_or(&defaults);
            let start = crate::launch::family::headless(config, &key, family, runtime, &rom)?;
            return self.open_family(start.as_ref());
        }
        if (adapter.is_some() || m92.is_some())
            && resolution.payload.family != top_content::Family::S32x
        {
            return Err(io::Error::other(
                "Adapter firmware and live M92 require a 32X cartridge.",
            ));
        }
        if resolution.pbc {
            let pbc = crate::launch::PbcStart::new(config.unwrap_or(&defaults), &key)?;
            let session = pbc.load(rom, None)?;
            eprintln!(
                "topemu: {} {}",
                pbc.status(),
                session.pbc_diagnostics().expect("converter session")
            );
            self.game = Some(GameRuntime::new(Runtime::spawn_with(
                MonotonicClock::default(),
                None,
                RuntimeOptions::default(),
                move |_| Ok(session),
            )?));
            return Ok(());
        }
        let resolution = resolution.payload;
        if resolution.family == top_content::Family::S32x {
            let given = config.is_some();
            let config = config.unwrap_or(&defaults);
            let pro = crate::launch::prepare_cartridge_pro(
                config,
                &key,
                &source.path,
                &rom,
                m92.is_some(),
                m92.and_then(|request| request.cue),
            )?;
            let settings = automatic_region(
                crate::family_settings(config, &key, top_content::Family::S32x),
                given,
                &rom,
            );
            let firmware = crate::bios::MdFirmware::resolve(Some(config), &key, path, None);
            return self.open_mars(rom, settings, firmware, adapter, profile, pro);
        }
        if resolution.family.is_pocket() {
            let config = config.unwrap_or(&defaults);
            let explicit = resolution.provenance != top_content::FamilyProvenance::Header;
            return self.open_pocket(config, &key, rom, explicit);
        }
        if resolution.family.is_game_boy() {
            let config = config.unwrap_or(&defaults);
            let explicit = resolution.provenance != top_content::FamilyProvenance::Header;
            return self.open_gb(config, &key, rom, explicit);
        }
        if resolution.family == top_content::Family::Snes {
            let config = config.unwrap_or(&defaults).clone();
            let path = path.to_path_buf();
            self.game = Some(GameRuntime::new(Runtime::spawn_with(
                MonotonicClock::default(),
                None,
                RuntimeOptions {
                    audio_device: Box::new(NullAudioDevice::default()),
                    ..RuntimeOptions::default()
                },
                move |_| crate::launch::snes::headless_session(&config, &path, &key, &rom),
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        if resolution.family.is_pc_engine() {
            let config = config.unwrap_or(&defaults);
            let prepared = top_runtime::PreparedPce::from_bytes(
                &rom,
                crate::launch::pce::launch_options(config, &key, &source, resolution.family),
                &[],
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
            self.game = Some(GameRuntime::new(Runtime::spawn_pce(
                MonotonicClock::default(),
                prepared,
                RuntimeOptions {
                    audio_device: Box::new(NullAudioDevice::default()),
                    ..RuntimeOptions::default()
                },
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        if matches!(
            resolution.family,
            top_content::Family::Nes | top_content::Family::Fds
        ) {
            let config = config.unwrap_or(&defaults).clone();
            self.game = Some(GameRuntime::new(Runtime::spawn_with(
                MonotonicClock::default(),
                None,
                RuntimeOptions {
                    audio_device: Box::new(NullAudioDevice::default()),
                    ..RuntimeOptions::default()
                },
                move |_| crate::launch::nes::headless_session(&config, &key, &rom),
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        if resolution.family != top_content::Family::MegaDrive {
            let config = config.unwrap_or(&defaults);
            let settings = crate::launch::sms_settings(resolution.family, config, &key, &rom)
                .map_err(|error| io::Error::new(io::ErrorKind::Unsupported, error))?;
            let bios = crate::bios::sms_firmware(settings.board(), config, None)?;
            if let Some(bios) = &bios {
                eprintln!("{}", bios.notice());
            }
            self.game = Some(GameRuntime::new(Runtime::spawn_with(
                MonotonicClock::default(),
                None,
                RuntimeOptions::default(),
                move |_| crate::launch::load_sms(settings, rom, None, bios),
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        let settings = config.map_or_else(top_session::MdSettings::default, |config| {
            automatic_region(settings(config, &key), true, &rom)
        });
        let firmware = crate::bios::MdFirmware::resolve(config, &key, path, None);
        let imports = if let Some(path) = symbols {
            let mut imports = crate::launch::Sidecars::default();
            imports.load(&path);
            imports
        } else {
            crate::launch::Sidecars::discover(path)
        };
        for message in &imports.diagnostics {
            eprintln!("topemu: {message}");
        }
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| {
                let mut session = native(&settings, &rom, &firmware, None)?;
                imports.install(&mut session);
                if let Some(profile) = profile {
                    session.set_dac_profile(profile);
                }
                Ok(session)
            },
        )?));
        Ok(())
    }

    /// A PC-FX or `PlayStation` disc or a `HuEXE` program. A `symbols` file
    /// replaces the PC-FX sidecar search beside it.
    fn open_disc(
        &mut self,
        config: &top_runtime::config::Config,
        path: &Path,
        symbols: Option<PathBuf>,
    ) -> io::Result<()> {
        use top_ui::settings::DataFolder;

        let folders = crate::folders::headless_folders()?;
        let mut staged = crate::launch::stage_game_traced(
            config,
            &folders,
            &top_content::Source::file(path),
            None,
            &crate::load_trace::Trace::default(),
        )
        .map_err(|refusal| io::Error::other(refusal.problem.summary))?;
        for message in staged.files.take_launch_notices() {
            eprintln!("topemu: {message}");
        }
        if staged.pcfx().is_none() && staged.psx_titles().is_none() && staged.dc_titles().is_none()
        {
            return Err(io::Error::other(
                "open takes a cartridge, a PC-FX, PlayStation or Dreamcast disc or a HuEXE program.",
            ));
        }
        if let Some(symbols) = symbols {
            staged.name_pcfx_symbols(&[symbols]);
        }
        for message in staged
            .pcfx_symbols()
            .into_iter()
            .flat_map(|s| &s.diagnostics)
        {
            eprintln!("topemu: {message}");
        }
        let saves = self
            .saves
            .clone()
            .unwrap_or_else(|| folders.path(DataFolder::Saves, config));
        if let Some(name) = staged.files.save.file_name() {
            staged.files.save = saves.join(name);
        }
        self.game = Some(
            staged
                .spawn(
                    MonotonicClock::default(),
                    RuntimeOptions {
                        audio_device: Box::new(NullAudioDevice::default()),
                        ..RuntimeOptions::default()
                    },
                )
                .map_err(|refusal| io::Error::other(refusal.problem.summary))?,
        );
        self.field_step_only = true;
        Ok(())
    }

    /// A cartridge or a disc under a chain of overlay packs.
    fn open_overlaid(
        &mut self,
        rom: &Path,
        packs: &[PathBuf],
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        if self.shutdown || self.game.is_some() {
            return Err(io::Error::other(
                "open requires a script with no loaded cartridge",
            ));
        }
        let defaults = top_runtime::config::Config::default();
        let folders = crate::folders::headless_folders()?;
        let mut staged =
            crate::launch::overlay::stage(config.unwrap_or(&defaults), &folders, rom, packs)?;
        for message in staged.files.take_launch_notices() {
            eprintln!("topemu: {message}");
        }
        if let Some(saves) = &self.saves
            && let Some(name) = staged.files.save.file_name()
        {
            staged.files.save = saves.join(name);
        }
        self.game = Some(
            staged
                .spawn(
                    MonotonicClock::default(),
                    RuntimeOptions {
                        audio_device: Box::new(NullAudioDevice::default()),
                        ..RuntimeOptions::default()
                    },
                )
                .map_err(|refusal| io::Error::other(refusal.problem.summary))?,
        );
        self.field_step_only = staged.family != top_content::Family::MegaDrive;
        Ok(())
    }

    fn open_pocket(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: Vec<u8>,
        explicit: bool,
    ) -> io::Result<()> {
        let desktop = crate::launch::ngp::headless(config, key, rom, explicit)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions::default(),
            move |_| Ok(desktop),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_gb(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: Vec<u8>,
        explicit: bool,
    ) -> io::Result<()> {
        if crate::launch::gb::is_sgb_selection(config, key, &rom, explicit) {
            let session = crate::launch::gb::headless_sgb(config, key, rom, explicit)?;
            self.game = Some(GameRuntime::new(Runtime::spawn_snes(
                MonotonicClock::default(),
                None,
                None,
                RuntimeOptions {
                    audio_device: Box::new(NullAudioDevice::default()),
                    ..RuntimeOptions::default()
                },
                move |_, _| Ok(session),
            )?));
            self.field_step_only = true;
            return Ok(());
        }
        let desktop = crate::launch::gb::headless(config, key, rom, explicit)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions::default(),
            move |_| Ok(desktop),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_snes_xband(
        &mut self,
        xband_path: &Path,
        game_path: &Path,
        offline_modem: bool,
        keyboard_port2: bool,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        if self.shutdown || self.game.is_some() {
            return Err(io::Error::other(
                "open requires a script with no loaded cartridge",
            ));
        }
        let (xband_rom, _) = crate::launch::read(&top_content::Source::file(xband_path))?;
        let (game_rom, _) = crate::launch::read(&top_content::Source::file(game_path))?;
        let defaults = top_runtime::config::Config::default();
        let config = config.unwrap_or(&defaults).clone();
        let game_key = crate::game_key(&game_rom);
        let xband_path = xband_path.to_path_buf();
        let game_path = game_path.to_path_buf();
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| {
                crate::launch::snes::headless_xband_session(
                    &config,
                    &xband_path,
                    &xband_rom,
                    &game_path,
                    &game_key,
                    &game_rom,
                    offline_modem,
                    keyboard_port2,
                )
            },
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_a8(
        &mut self,
        options: top_runtime::launch::a8::Options,
        base: &Path,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        let mut frames = Vec::new();
        let defaults = top_runtime::config::Config::default();
        let session =
            crate::launch::a8::prepare(options, base, config.unwrap_or(&defaults), |digest| {
                frames.push(digest);
            })?;
        let runtime = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| Ok(session),
        )?;
        self.game = Some(GameRuntime::new(runtime));
        self.breakpoint = None;
        self.mars_view = None;
        self.presenter.picture.set(None);
        self.presenter.video_rotation = top_gfx::Rotation::R0;
        self.transcript.a8_frames.extend(frames);
        self.field_step_only = true;
        Ok(())
    }

    fn open_a5200(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: &[u8],
    ) -> io::Result<()> {
        self.open_session(crate::launch::a5200::headless(config, key, rom)?)
    }

    fn open_session<S: top_runtime::RuntimeSession + Send + 'static>(
        &mut self,
        session: S,
    ) -> io::Result<()> {
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| Ok(session),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_family(&mut self, start: &dyn top_runtime::start::FamilyStart) -> io::Result<()> {
        self.game = Some(GameRuntime::new(start.spawn(
            Box::new(MonotonicClock::default()),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_intv(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: &[u8],
        source: &top_content::Source,
    ) -> io::Result<()> {
        let session = crate::launch::intv::headless(config, key, rom, source)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| Ok(session),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_channelf(
        &mut self,
        config: &top_runtime::config::Config,
        rom: &[u8],
    ) -> io::Result<()> {
        let session = crate::launch::channelf::headless(config, rom)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| Ok(session),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_n64(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: &[u8],
    ) -> io::Result<()> {
        let game = crate::launch::n64::headless(config, key, rom)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| Ok(game),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_vb(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: Vec<u8>,
    ) -> io::Result<()> {
        self.game = Some(GameRuntime::new(
            crate::launch::vb::VbStart::new(config, key).spawn(
                MonotonicClock::default(),
                self.saves.clone(),
                RuntimeOptions {
                    audio_device: Box::new(NullAudioDevice::default()),
                    ..RuntimeOptions::default()
                },
                rom,
            )?,
        ));
        self.field_step_only = true;
        Ok(())
    }

    fn open_lynx(
        &mut self,
        config: &top_runtime::config::Config,
        key: &str,
        rom: &[u8],
    ) -> io::Result<()> {
        let session = crate::launch::lynx::headless(config, key, rom)?;
        self.game = Some(GameRuntime::new(Runtime::spawn_lynx(
            MonotonicClock::default(),
            None,
            None,
            RuntimeOptions::default(),
            move |_| Ok(session),
        )?));
        self.field_step_only = true;
        Ok(())
    }

    fn open_mars(
        &mut self,
        rom: Vec<u8>,
        settings: top_session::MdSettings,
        mut firmware: crate::bios::MdFirmware,
        adapter: Option<AdapterFiles>,
        profile: Option<DacProfile>,
        pro: Option<top_session::ProMount>,
    ) -> io::Result<()> {
        let save_path = if let Some(files) = adapter {
            firmware.mars = [Some(files.m68k), Some(files.master), Some(files.slave)];
            files.sram
        } else {
            None
        };
        self.game = Some(GameRuntime::new(Runtime::spawn_with(
            MonotonicClock::default(),
            save_path,
            RuntimeOptions::default(),
            move |save| {
                let mut session =
                    crate::launch::mars_session::<true>(&settings, &rom, &firmware, pro, save)?;
                if let Some(profile) = profile {
                    session.set_dac_profile(profile);
                }
                Ok(session)
            },
        )?));
        self.field_step_only = true;
        self.mars_view = Some(top_host_api::S32xView::Composite);
        Ok(())
    }

    fn open_megasd(
        &mut self,
        rom_path: &Path,
        cue: Option<PathBuf>,
        firmware: Option<&str>,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        if self.shutdown {
            return Err(io::Error::other("open after quit"));
        }
        let firmware = crate::mdplus_firmware(firmware)?;
        let (rom, source) = crate::launch::read(&top_content::Source::file(rom_path))?;
        let defaults = top_runtime::config::Config::default();
        let key = crate::game_key(&rom);
        let given = config.is_some();
        let config = config.unwrap_or(&defaults);
        let resolution = crate::launch::resolve(&source, &rom, config, &key)
            .map_err(|e| io::Error::other(crate::load_error::family_problem(e).summary))?;
        if resolution.pbc || resolution.payload.family != top_content::Family::MegaDrive {
            return Err(io::Error::other(
                "MD+ music requires a Mega Drive cartridge.",
            ));
        }
        let cue = cue
            .map_or_else(
                || top_runtime::megasd::companion_cue(rom_path),
                |p| Ok(Some(p)),
            )?
            .ok_or_else(|| {
                io::Error::other("No unambiguous MD+ CUE found. Choose a pack with --cue.")
            })?;
        let media =
            top_runtime::megasd::MegaSdMedia::import(&cue, &top_content::ImportOptions::new())
                .map_err(io::Error::other)?;
        let settings = automatic_region(settings(config, &key), given, &rom);
        let bios = crate::bios::MdFirmware::resolve(Some(config), &key, rom_path, None);
        let replacement = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::<NullAudioDevice>::default(),
                ..RuntimeOptions::default()
            },
            move |_| {
                let session = media
                    .session(
                        top_runtime::mdcd::CartridgeLaunch {
                            settings: &settings,
                            rom: &rom,
                            format: top_session::Format::Auto,
                            tmss: bios.tmss(&settings)?,
                            svp_path: None,
                            save: None,
                            instance: std::num::NonZeroU64::MIN,
                        },
                        firmware,
                    )
                    .map_err(|error| {
                        io::Error::other(crate::load_error::refused(error, Path::new("")).summary)
                    })?;
                eprintln!("topemu: MD+ · MegaSD {}", firmware.label());
                for warning in &media.pack.manifest().provenance.warnings {
                    eprintln!("topemu: {warning}");
                }
                Ok(session)
            },
        )?;
        if let Some(previous) = self.game.replace(GameRuntime::new(replacement)) {
            previous.runtime.shutdown()?;
        }
        self.breakpoint = None;
        self.field_step_only = false;
        Ok(())
    }

    fn import_bram(&mut self, path: &Path) -> io::Result<()> {
        let bytes = fs::read(path)?;
        if bytes.len() != top_session::CD_BRAM_LEN {
            return Err(io::Error::other(format!(
                "{} is {} bytes; Mega CD backup RAM must be 8,192 bytes.",
                path.display(),
                bytes.len()
            )));
        }
        self.command(Command::ImportCdBram(bytes), false)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // Script launch inputs and configuration context.
    fn open_mega_cd(
        &mut self,
        bios: Option<&Path>,
        bram: Option<&Path>,
        strict: bool,
        profile: Option<DacProfile>,
        config: Option<&top_runtime::config::Config>,
        region: Option<MegaCdRegion>,
        backup_cart_kib: Option<u16>,
    ) -> io::Result<()> {
        self.open_disc_boot(
            bios,
            bram,
            strict,
            profile,
            config,
            region,
            None,
            backup_cart_kib,
        )
    }

    #[allow(clippy::too_many_arguments)] // Existing launch context plus optional prepared disc set.
    fn open_disc_boot(
        &mut self,
        bios: Option<&Path>,
        bram: Option<&Path>,
        strict: bool,
        profile: Option<DacProfile>,
        config: Option<&top_runtime::config::Config>,
        region: Option<MegaCdRegion>,
        disc: Option<(&Path, &[PathBuf])>,
        backup_cart_kib: Option<u16>,
    ) -> io::Result<()> {
        if self.shutdown {
            return Err(io::Error::other("open_mega_cd after quit"));
        }
        let options = top_content::ImportOptions::new();
        let streaming = disc_options(config);
        // The disc chooses the console only when the script leaves both the
        // region and the BIOS to its settings file.
        let automatic = config.is_some() && region.is_none() && bios.is_none();
        let prepared = disc
            .filter(|(_, overlays)| automatic || !overlays.is_empty())
            .map(|(path, overlays)| -> io::Result<_> {
                let path = top_runtime::mdcd::disc_image_path(path)?;
                let disc = top_content::stream_disc(&path, &options, &streaming)
                    .map_err(io::Error::other)?;
                // The selected disc of a set takes the overlays. A refusal
                // ends the launch: the base disc never starts in its place.
                crate::pack::overlay_disc(disc, overlays, &options, &streaming)
            })
            .transpose()?;
        let game = match &prepared {
            Some(disc) if automatic => {
                let evidence = top_content::identify_disc(Some(disc)).map_err(io::Error::other)?;
                Some(crate::launch::DiscGame::new([disc], evidence.sega_region))
            }
            _ => None,
        };
        let media = crate::launch::no_disc_media(
            config,
            None,
            bios,
            region.map(MegaCdRegion::core),
            game.as_ref(),
            strict,
        )?;
        let media = if let Some((path, _)) = disc {
            media.with_prepared_discs(path, &options, &streaming, prepared)?
        } else {
            media
        };
        if let Some(message) = crate::launch::preload_message(streaming.preload.as_ref()) {
            eprintln!("topemu: {message}");
        }
        let saves = match &self.saves {
            Some(path) => path.clone(),
            None => crate::folders::headless_saves(config)?,
        };
        let bram_path = bram.map_or_else(
            || saves.join(media.region().bram_filename()),
            Path::to_owned,
        );
        let cart = backup_cart_kib
            .map(|kib| top_runtime::mdcd::backup_cart(&saves, &bram_path, kib))
            .transpose()?;
        let (cart, cart_path) = cart.unzip();
        top_runtime::mdcd::NoDiscMedia::check_bram(&bram_path)?;
        let line = media.launch_line();
        let resume = self.hold()?;
        let replacement = Runtime::spawn_with_bram(
            MonotonicClock::default(),
            cart_path,
            Some(bram_path),
            RuntimeOptions {
                audio_device: Box::<NullAudioDevice>::default(),
                ..RuntimeOptions::default()
            },
            move |save, bram| {
                let mut session = media.session_with_slot(bram, cart.map(|size| (size, save)))?;
                if let Some(profile) = profile {
                    session.set_dac_profile(profile);
                }
                Ok(session)
            },
        );
        let replacement = match replacement {
            Ok(runtime) => runtime,
            Err(error) => {
                if resume {
                    self.command(Command::Resume, false)?;
                }
                return Err(error);
            }
        };
        if let Some(previous) = self.game.replace(GameRuntime::new(replacement))
            && let Err(error) = previous.runtime.shutdown()
        {
            self.transcript
                .warnings
                .push(format!("previous session shutdown: {error}"));
        }
        eprintln!("{line}");
        self.breakpoint = None;
        self.field_step_only = false;
        self.mars_view = None;
        self.presenter.picture.set(None);
        Ok(())
    }

    /// Build a Mode 1 session first; only on success replace the running
    /// game. A failed media/BIOS launch leaves the existing session intact.
    #[allow(clippy::too_many_lines)]
    fn open_cd(
        &mut self,
        rom_path: &Path,
        cue: Option<PathBuf>,
        bios_path: &Path,
        profile: Option<DacProfile>,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        if self.shutdown {
            return Err(io::Error::other("open_cd after quit"));
        }
        let source = top_content::Source::file(rom_path);
        if let Some(config) = config
            && config
                .game_options
                .keys()
                .any(|key| crate::launch::system_choice(config, key) == Some(top_content::PBC_KEY))
        {
            let (bytes, _) = crate::launch::read(&source)?;
            if crate::launch::system_choice(config, &crate::game_key(&bytes))
                == Some(top_content::PBC_KEY)
            {
                return Err(io::Error::other(
                    "Detach the CD before using the Power Base Converter.",
                ));
            }
        }
        let (rom, source) = source.read(top_content::CartridgeKind::MegaDrive)?;
        if source.game_path().extension().is_some_and(|ext| {
            [
                "sms", "gg", "sg", "sg1000", "sc", "sc3000", "gb", "gbc", "cgb", "sgb", "gba",
                "agb",
            ]
            .into_iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
        }) && config
            .and_then(|config| crate::launch::system_choice(config, &crate::game_key(&rom)))
            != Some("md")
        {
            return Err(io::Error::other(
                "A companion CD requires a Mega Drive cartridge.",
            ));
        }
        let cue = match cue {
            Some(path) => path,
            None => top_runtime::companion_cue(rom_path)?
                .ok_or_else(|| io::Error::other("no same-stem CUE companion found"))?,
        };
        // The script names the BIOS file, so its region is the configured
        // one: Automatic stays on the USA console here.
        let settings = config.map_or_else(top_session::MdSettings::default, |config| {
            settings(config, &crate::game_key(&rom))
        });
        let firmware =
            crate::bios::MdFirmware::resolve(config, &crate::game_key(&rom), rom_path, None);
        let streaming = disc_options(config);
        let mut prepared = top_runtime::build_mdcd_session(top_runtime::MdCdLaunch {
            settings: &settings,
            rom: &rom,
            format: top_session::Format::Auto,
            tmss: firmware.tmss(&settings)?,
            svp_path: firmware.svp.as_deref(),
            save: None,
            cue: &cue,
            streaming: &streaming,
            bios: bios_path,
            instance: std::num::NonZeroU64::MIN,
        })?;
        if let Some(message) = crate::launch::preload_message(streaming.preload.as_ref()) {
            eprintln!("topemu: {message}");
        }
        let saves = match &self.saves {
            Some(path) => path.clone(),
            None => crate::folders::headless_saves(config)?,
        };
        fs::create_dir_all(&saves)?;
        let bram_path = saves.join(prepared.session.mounted_media().bios.region.bram_filename());
        // Flush and pause the old owner before the replacement reads the shared file.
        let resume = self.hold()?;
        let replacement = Runtime::spawn_with_bram(
            MonotonicClock::default(),
            None,
            Some(bram_path),
            RuntimeOptions {
                audio_device: Box::<NullAudioDevice>::default(),
                ..RuntimeOptions::default()
            },
            move |_, bram| {
                report_cd_import(&prepared);
                if let Some(bram) = bram {
                    prepared
                        .session
                        .load_initial_cd_bram(bram)
                        .map_err(|e| io::Error::other(format!("Invalid backup RAM: {e:?}")))?;
                }
                if let Some(profile) = profile {
                    prepared.session.set_dac_profile(profile);
                }
                Ok(prepared.session)
            },
        );
        let replacement = match replacement {
            Ok(runtime) => runtime,
            Err(error) => {
                if resume {
                    self.command(Command::Resume, false)?;
                }
                return Err(error);
            }
        };
        if let Some(previous) = self.game.replace(GameRuntime::new(replacement)) {
            previous.runtime.shutdown()?;
        }
        self.breakpoint = None;
        self.field_step_only = false;
        self.mars_view = None;
        self.presenter.picture.set(None);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    fn open_libretro(
        &mut self,
        core: &Path,
        rom: Option<&Path>,
        options: &BTreeMap<String, String>,
        config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        if self.shutdown {
            return Err(io::Error::other("open_libretro after quit"));
        }
        let core_id = core.file_stem().map_or_else(
            || "libretro".to_owned(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let mut variables = config
            .and_then(|cfg| cfg.libretro.core_options.get(&core_id))
            .cloned()
            .unwrap_or_default();
        for (key, value) in options {
            variables.insert(key.clone(), value.clone());
        }
        let content = match rom {
            None => top_runtime::libretro::HostedContent::NoGame,
            Some(rom_path) => {
                let ext = crate::launch::libretro::normalized_extension(rom_path);
                if crate::launch::libretro::is_disc_extension(&ext) {
                    top_runtime::libretro::HostedContent::Path(rom_path.to_path_buf())
                } else {
                    let bytes = fs::read(rom_path)?;
                    top_runtime::libretro::HostedContent::Data {
                        path: Some(rom_path.to_path_buf()),
                        bytes,
                    }
                }
            }
        };
        let launch = top_runtime::libretro::HostedLaunch {
            core_path: core.to_path_buf(),
            content,
            system_dir: config
                .and_then(|cfg| crate::bios::path(cfg, crate::bios::FOLDER))
                .map(Path::to_path_buf),
            save_dir: self.saves.clone(),
            assets_dir: None,
            variables,
            username: None,
        };
        let resume = self.hold()?;
        let started = Runtime::spawn_libretro(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::<NullAudioDevice>::default(),
                ..RuntimeOptions::default()
            },
            launch,
        );
        let started = match started {
            Ok(started) => started,
            Err(error) => {
                if resume {
                    self.command(Command::Resume, false)?;
                }
                return Err(io::Error::new(
                    error.kind(),
                    crate::load_error::from_start(&error, Path::new("")).summary,
                ));
            }
        };
        eprintln!(
            "topemu: hosted libretro {} ({})",
            started.2.info.name, started.2.info.version
        );
        if let Some(previous) = self.game.replace(GameRuntime::new_libretro(started))
            && let Err(error) = previous.runtime.shutdown()
        {
            self.transcript
                .warnings
                .push(format!("previous session shutdown: {error}"));
        }
        self.breakpoint = None;
        self.field_step_only = true;
        self.mars_view = None;
        self.presenter.picture.set(None);
        self.presenter.video_rotation = top_gfx::Rotation::R0;
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    fn open_libretro(
        &mut self,
        _core: &Path,
        _rom: Option<&Path>,
        _options: &BTreeMap<String, String>,
        _config: Option<&top_runtime::config::Config>,
    ) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Hosted libretro cores are only supported on Unix and Windows targets.",
        ))
    }

    fn hold(&mut self) -> io::Result<bool> {
        let Some(game) = &mut self.game else {
            return Ok(false);
        };
        let reply = game.runtime.hold()?;
        let mut events = Vec::new();
        loop {
            game.drain(&mut events);
            match reply.recv_timeout(Duration::from_millis(2)) {
                Ok(result) => return result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(error) => return Err(io::Error::other(error)),
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Central script action dispatch.
    fn action(&mut self, action: Action, base: &Path) -> io::Result<()> {
        if self.shutdown {
            return Err(io::Error::other("command after quit"));
        }
        match action {
            Action::Open { .. }
            | Action::OpenA8 { .. }
            | Action::OpenCd { .. }
            | Action::OpenMegaCd { .. }
            | Action::OpenDisc { .. }
            | Action::OpenLibretro { .. } => {
                unreachable!("open supplies configuration")
            }
            Action::VideoView { view } => {
                let view = top_session::S32xView::parse(&view)
                    .ok_or_else(|| io::Error::other("Unknown 32X view"))?;
                self.command(
                    Command::Input(top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Option {
                            key: "32x_video_view".into(),
                            value: view.key().into(),
                        },
                    }),
                    false,
                )?;
                self.mars_view = Some(view);
            }
            Action::Tray { open } => {
                self.command(
                    Command::Input(HostEvent {
                        at: None,
                        kind: HostEventKind::DiscEjected(open),
                    }),
                    false,
                )?;
            }
            Action::Insert { index } => {
                self.command(
                    Command::Input(HostEvent {
                        at: None,
                        kind: HostEventKind::DiscIndex(index),
                    }),
                    false,
                )?;
            }
            Action::Play { fields, input } => self.play(fields, &input)?,
            Action::Save { path } => {
                let Reply::State(bytes) = self
                    .command(
                        Command::Save {
                            label: "Script save".into(),
                        },
                        false,
                    )?
                    .0
                else {
                    return Err(io::Error::other("missing save bytes"));
                };
                atomic_replace(&base.join(path), &bytes)?;
            }
            Action::ImportBram { path } => self.import_bram(&base.join(path))?,
            Action::ExportBram { path } => {
                let Reply::State(bytes) = self.command(Command::ExportCdBram, false)?.0 else {
                    return Err(io::Error::other("missing backup RAM bytes"));
                };
                atomic_replace(&base.join(path), &bytes)?;
            }
            Action::Load { path } => {
                self.command(Command::Load(fs::read(base.join(path))?), false)?;
            }
            Action::Pause => {
                self.command(Command::Pause, false)?;
            }
            Action::FrameStep if self.field_step_only => self.play(1, &[])?,
            Action::FrameStep => self.step(StepUnit::Field)?,
            Action::BreakAt { label } => {
                if self.breakpoint.is_some() {
                    return Err(io::Error::other(
                        "clear the existing scripted breakpoint first",
                    ));
                }
                let Reply::Rule(rule) = self.command(Command::BreakAtLabel(label), false)?.0 else {
                    return Err(io::Error::other("missing breakpoint ID"));
                };
                self.breakpoint = Some(rule);
            }
            Action::Hit { within_fields } => self.hit(within_fields)?,
            Action::Step => self.step(StepUnit::Instruction { master: M68K })?,
            Action::ClearBreakpoint => {
                let rule = self
                    .breakpoint
                    .ok_or_else(|| io::Error::other("no scripted breakpoint"))?;
                self.command(Command::ClearRule(rule), false)?;
                self.breakpoint = None;
            }
            Action::Continue { fields } => self.play(fields, &[])?,
            Action::Capture { path } => {
                let png = if self.mars_view.is_some() {
                    let Reply::NativeCapture(Some(frame)) =
                        self.command(Command::NativeCapture, false)?.0
                    else {
                        return Err(io::Error::other("no completed 32X composite to capture"));
                    };
                    Presenter::<Reference>::encode_picture(
                        &frame,
                        top_ui::shell::GgView::default(),
                        top_gfx::Rotation::R0,
                    )?
                } else {
                    self.presenter.capture_png()?
                };
                atomic_replace(&base.join(path), &png)?;
            }
            Action::Screenshot { path } => self.screenshot(&base.join(path))?,
            Action::Quit => {
                if let Some(game) = self.game.take() {
                    game.runtime.shutdown()?;
                }
                self.shutdown = true;
            }
        }
        Ok(())
    }

    fn play(&mut self, fields: u32, input: &[PadChange]) -> io::Result<()> {
        if input
            .iter()
            .any(|entry| entry.field >= fields || entry.port > 1)
            || input.windows(2).any(|pair| pair[0].field > pair[1].field)
        {
            return Err(io::Error::other(
                "input changes must have ordered field indices and port 0 or 1",
            ));
        }
        let mut input = input.iter().peekable();
        for field in 0..fields {
            while let Some(pad) = input.next_if(|pad| pad.field == field) {
                self.command(
                    Command::Input(HostEvent {
                        at: None,
                        kind: HostEventKind::Pad {
                            port: pad.port,
                            buttons: pad.buttons,
                        },
                    }),
                    false,
                )?;
            }
            if let Some(stop) = self.command(Command::RunField, false)?.1 {
                return Err(io::Error::other(format!("execution stopped: {stop:?}")));
            }
            self.record(None)?;
        }
        Ok(())
    }

    fn hit(&mut self, fields: u32) -> io::Result<()> {
        let rule = self
            .breakpoint
            .ok_or_else(|| io::Error::other("no scripted breakpoint"))?;
        for _ in 0..fields {
            let (_, stop) = self.command(Command::RunField, false)?;
            self.record(stop.as_ref())?;
            if let Some(stop) = stop {
                return check_stop(&stop, rule);
            }
        }
        Err(io::Error::other(
            "breakpoint did not fire within the field limit",
        ))
    }

    fn step(&mut self, unit: StepUnit) -> io::Result<()> {
        let (Reply::Rule(rule), Some(stop)) = self.command(Command::Step(unit), true)? else {
            return Err(io::Error::other("step did not stop"));
        };
        check_stop(&stop, rule)?;
        self.record(Some(&stop))
    }

    fn command(
        &mut self,
        command: Command,
        await_stop: bool,
    ) -> io::Result<(Reply, Option<StopReason>)> {
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| io::Error::other("open a cartridge first"))?;
        let is_field = matches!(command, Command::RunField | Command::Step(_));
        let tag = game.send(command)?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut reply = None;
        let mut stop = None;
        let mut events = Vec::new();
        loop {
            game.drain(&mut events);
            for event in events.drain(..) {
                match event {
                    Event::Command {
                        tag: received,
                        result,
                    } if received == tag => {
                        reply = Some(result.map_err(|e| io::Error::other(format!("{e:?}")))?);
                    }
                    Event::Stopped(reason) => stop = Some(reason),
                    // A script runs its author's own image, so the card is a
                    // toast in the Developer view, as for any own build.
                    Event::GuestDiagnostic(diagnostic) => self.shell.show_guest_diagnostic(
                        GameId(0),
                        crate::desktop::guest_card(&diagnostic, None, None),
                    ),
                    Event::InputFailed(error) => {
                        return Err(io::Error::other(format!("input: {error:?}")));
                    }
                    _ => {}
                }
            }
            if game.runtime.events().disconnected() {
                let game = self.game.take().expect("the runtime being polled");
                return Err(match game.runtime.shutdown() {
                    Err(error) => error,
                    Ok(()) => io::Error::other("the core thread exited"),
                });
            }
            if (!await_stop || stop.is_some())
                && let Some(reply) = reply.take()
            {
                // Both the bounded run and a step stop are quiescent here.
                // The drain itself asserts emptiness while holding the queue lock.
                game.drain(&mut events);
                assert!(matches!(
                    game.runtime.events().try_recv(),
                    Err(TryRecvError::Empty)
                ));
                if is_field {
                    self.transcript.frame_pumps += 1;
                }
                self.presenter.take(&mut game.frames);
                self.presenter.video_rotation = game.runtime.status().video_rotation;
                return Ok((reply, stop));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other("timed out waiting for the runtime"));
            }
            thread::sleep(Duration::from_micros(250));
        }
    }

    fn record(&mut self, stop: Option<&StopReason>) -> io::Result<()> {
        let runtime = &self
            .game
            .as_ref()
            .ok_or_else(|| io::Error::other("no cartridge"))?
            .runtime;
        let status = runtime.status();
        self.transcript.event_stalls = runtime.events().stalls();
        self.transcript.sdl_windows = self.transcript.sdl_windows.max(self.sdl.open_windows());
        let digest = |value| format!("{value:016x}");
        self.transcript.frames.push(Frame {
            edge: status.cut.edge,
            vid2: status.digests.map(|d| digest(d.vid2)),
            aud1: status.digests.map(|d| digest(d.aud1)),
            stop_rules: stop.map_or_else(Vec::new, |s| {
                s.stops.iter().map(|hit| hit.rule_id).collect()
            }),
            field_finalized: stop.is_none_or(|s| s.field_finalized),
        });
        Ok(())
    }

    fn screenshot(&mut self, path: &Path) -> io::Result<()> {
        const MAX_UI_PASSES: usize = 3;
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| io::Error::other("no cartridge"))?;
        if self.presenter.picture.is_none() {
            return Err(io::Error::other("no picture to capture"));
        }
        let size = [800, 600];
        let status = game.runtime.status();
        self.presenter.video_rotation = status.video_rotation;
        let hosted_core =
            game.hosted_snapshot
                .as_ref()
                .map(|snapshot| top_ui::shell::HostedCoreReading {
                    name: &snapshot.info.name,
                    version: &snapshot.info.version,
                    serialization_note: None,
                });
        let model = ShellModel {
            game: Some(RunningGame {
                id: GameId(0),
                paused: status.paused,
                slot_ready: status.slot_ready,
                debug_stop: false,
                video: self.presenter.game_video(),
                slots: &[None; 10],
            }),
            status: top_ui::shell::ShellStatus {
                mars_view: self.mars_view,
                hosted_core,
                ..shell_status(&status, AudioConfig::default(), self.backend, &[])
            },
            ..ShellModel::default()
        };
        // Settle the interface layout on the same machine frame before
        // drawing: on the first pass, `Panel::top` clips to its default
        // height until egui persists the measured bar heights. Repeat
        // interface passes only (never stepping the machine, reading new
        // input, or advancing time) until the layout stops changing and no
        // immediate repaint is requested, up to three passes.
        let mut textures = top_ui::TexturesDelta::default();
        let mut previous = None;
        let mut pass = 0;
        let (rect, mut ui) = loop {
            pass += 1;
            let mut rect = None;
            let mut game_rect = None;
            let mut paint = |ui: &mut _| {
                let output = self.shell.show(ui, model);
                rect = output.video_rect;
                game_rect = output.game_rect;
            };
            let mut ui = self.bridge.run(
                UiInput {
                    size,
                    scale: 1.,
                    time: 0.,
                    focused: true,
                },
                [],
                &mut paint,
            );
            textures.append(std::mem::take(&mut ui.textures));
            let layout = (
                rect,
                game_rect,
                ui.meshes
                    .iter()
                    .map(|primitive| primitive.clip_rect)
                    .collect::<Vec<_>>(),
            );
            if pass >= MAX_UI_PASSES
                || (ui.repaint_after > Duration::ZERO && previous.as_ref() == Some(&layout))
            {
                break (rect, ui);
            }
            previous = Some(layout);
        };
        ui.textures = textures;
        self.presenter
            .draw(size, rect, ui, top_gfx::Vsync::Off, None, None)?;
        let ppm = self.presenter.screenshot()?;
        self.transcript
            .screenshots
            .push(format!("{:x}", Sha256::digest(&ppm)));
        atomic_replace(path, &ppm)?;
        Ok(())
    }
}

/// Same runner and transcript as a scripted open, play and quit.
pub(crate) fn run_cd(rom: &Path, cue: &Path, bios: &Path, fields: u32) -> io::Result<()> {
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::OpenCd {
                    rom: rom.into(),
                    cue: (cue != Path::new("-")).then(|| cue.to_owned()),
                    bios: bios.into(),
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// No-disc trace entry using the same scripted launch and field runner.
pub(crate) fn run_mega_cd(
    bios: &Path,
    fields: u32,
    region: Option<MegaCdRegion>,
) -> io::Result<()> {
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::OpenMegaCd {
                    backup_cart_kib: None,
                    region,
                    bios: Some(bios.into()),
                    bram: None,
                    strict: false,
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// `--headless-disc DISC BIOS [FIELDS] [--region R] [--overlay PACK]...`
pub(crate) fn run_disc(args: &[std::ffi::OsString]) -> io::Result<()> {
    let args = DiscArgs::parse(args)?;
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::OpenDisc {
                    backup_cart_kib: None,
                    disc: args.disc,
                    bios: args.bios,
                    region: args.region,
                    overlays: args.overlays,
                },
                Action::Play {
                    fields: args.fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

struct DiscArgs {
    disc: PathBuf,
    bios: PathBuf,
    fields: u32,
    region: Option<MegaCdRegion>,
    overlays: Vec<PathBuf>,
}

impl DiscArgs {
    fn parse(args: &[std::ffi::OsString]) -> io::Result<Self> {
        let usage = || {
            io::Error::other(
                "Expected DISC BIOS [FIELDS] [--region usa|europe|japan] [--overlay PACK]...",
            )
        };
        let [disc, bios, rest @ ..] = args else {
            return Err(usage());
        };
        let mut parsed = Self {
            disc: disc.into(),
            bios: bios.into(),
            fields: 3,
            region: None,
            overlays: Vec::new(),
        };
        let options = match rest {
            [fields, options @ ..] if !fields.to_string_lossy().starts_with("--") => {
                parsed.fields = fields
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| io::Error::other("FIELDS must be a number"))?;
                options
            }
            options => options,
        };
        for option in options.chunks(2) {
            match option {
                [key, pack] if key == "--overlay" => parsed.overlays.push(pack.into()),
                [key, region] if key == "--region" => {
                    parsed.region = Some(MegaCdRegion::parse(&region.to_string_lossy())?);
                }
                _ => return Err(usage()),
            }
        }
        Ok(parsed)
    }
}

#[cfg(test)]
mod disc_args_tests {
    use super::*;

    fn parse(args: &[&str]) -> io::Result<DiscArgs> {
        DiscArgs::parse(&args.iter().map(Into::into).collect::<Vec<_>>())
    }

    #[test]
    fn overlay_options_keep_their_order() {
        let args = parse(&[
            "a.cue",
            "bios",
            "7",
            "--overlay",
            "one",
            "--region",
            "japan",
            "--overlay",
            "two",
        ])
        .unwrap();
        assert_eq!(args.fields, 7);
        assert!(matches!(args.region, Some(MegaCdRegion::Japan)));
        assert_eq!(args.overlays, ["one", "two"].map(PathBuf::from));
        assert_eq!(parse(&["a.cue", "bios"]).unwrap().fields, 3);
        for bad in [
            &["a.cue"][..],
            &["a.cue", "bios", "--overlay"],
            &["a.cue", "bios", "many"],
            &["a.cue", "bios", "--unknown", "x"],
        ] {
            assert!(parse(bad).is_err());
        }
    }
}

fn check_stop(stop: &StopReason, rule: RuleId) -> io::Result<()> {
    if stop.stops.iter().any(|hit| hit.rule_id == rule) && stop.device_errors.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!("unexpected stop: {stop:?}")))
    }
}

#[cfg(test)]
mod mdcd_tests {
    use super::*;

    #[test]
    fn l5_open_mega_cd_explicit_and_configured_bios_runs_fields() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let bios = dir.path().join("bios.bin");
            fs::write(&bios, crate::launch::no_disc_tests::stand_in()).unwrap();
            let sdl = top_platform_sdl::init_headless().unwrap();
            let mut transcript = Transcript::default();
            let mut runner = Runner {
                saves: Some(dir.path().join("Saves")),
                game: None,
                field_step_only: false,
                mars_view: None,
                presenter: Presenter::new(Reference::default()),
                backend: "Reference",
                bridge: UiBridge::default(),
                shell: Shell::default(),
                breakpoint: None,
                shutdown: false,
                transcript: &mut transcript,
                sdl: &sdl,
            };
            let mut config = top_runtime::config::Config::default();
            crate::bios::set_path(&mut config, "mega_cd_usa", bios.to_str());
            runner
                .configured_action(
                    serde_json::from_str(r#"{"op":"open_mega_cd"}"#).unwrap(),
                    dir.path(),
                    Some(crate::test_profile::SYNTHETIC),
                    Some(&config),
                )
                .unwrap();
            runner.play(2, &[]).unwrap();
            assert_eq!(runner.transcript.frames.len(), 2);
            let before = runner.game.as_ref().unwrap().runtime.status().cut;
            let bad = dir.path().join("bad.brm");
            fs::write(&bad, [0; 3]).unwrap();
            assert!(
                runner
                    .open_mega_cd(Some(&bios), Some(&bad), false, None, None, None, None)
                    .is_err()
            );
            assert_eq!(runner.game.as_ref().unwrap().runtime.status().cut, before);
            runner
                .open_mega_cd(
                    Some(&bios),
                    Some(&dir.path().join("absent.brm")),
                    false,
                    Some(crate::test_profile::SYNTHETIC),
                    None,
                    None,
                    None,
                )
                .unwrap();
            runner.play(1, &[]).unwrap();
            assert_eq!(runner.transcript.frames.len(), 3);
            runner.action(Action::Quit, dir.path()).unwrap();
            assert!(!dir.path().join("Saves/mega-cd-usa.brm").exists());
        });
    }

    #[test]
    fn no_disc_first_bram_write_creates_fresh_saves_directory() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let bios = dir.path().join("writer.bin");
            fs::write(&bios, crate::launch::no_disc_tests::battery_writer(true)).unwrap();
            let saves = dir.path().join("Saves");
            assert!(!saves.exists());
            let sdl = top_platform_sdl::init_headless().unwrap();
            let mut transcript = Transcript::default();
            let mut runner = Runner {
                saves: Some(saves.clone()),
                game: None,
                field_step_only: false,
                mars_view: None,
                presenter: Presenter::new(Reference::default()),
                backend: "Reference",
                bridge: UiBridge::default(),
                shell: Shell::default(),
                breakpoint: None,
                shutdown: false,
                transcript: &mut transcript,
                sdl: &sdl,
            };
            let action = r#"{"op":"open_mega_cd","bios":"writer.bin","backup_cart_kib":128}"#;
            runner
                .configured_action(
                    serde_json::from_str(action).unwrap(),
                    dir.path(),
                    Some(SYNTHETIC),
                    None,
                )
                .unwrap();
            runner.play(1, &[]).unwrap();
            runner.action(Action::Quit, dir.path()).unwrap();
            let mut expected = vec![0; top_core::CD_BRAM_LEN];
            expected[0] = 0x5a;
            assert_eq!(fs::read(saves.join("mega-cd-usa.brm")).unwrap(), expected);
            let mut cart = vec![0; 128 * 1024];
            cart[0] = 0xa5;
            assert_eq!(fs::read(saves.join("mega-cd-cart-128k.ram")).unwrap(), cart);
        });
    }

    #[test]
    fn failed_composite_replacement_keeps_the_playable_md_session() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let rom = dir.path().join("cart.md");
            let mut bytes = vec![0; 0x800];
            bytes[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
            bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
            bytes[0x200..0x204].copy_from_slice(&[0x4e, 0x72, 0x27, 0]);
            fs::write(&rom, bytes).unwrap();
            let cue = rom.with_extension("cue");
            fs::write(
                &cue,
                "FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
            )
            .unwrap();
            fs::write(dir.path().join("audio.bin"), [0; 2352]).unwrap();
            let bios = dir.path().join("short.bin");
            fs::write(&bios, [0; 32]).unwrap();
            let sdl = top_platform_sdl::init_headless().unwrap();
            let mut transcript = Transcript::default();
            let mut runner = Runner {
                saves: Some(dir.path().join("Saves")),
                game: None,
                field_step_only: false,
                mars_view: None,
                presenter: Presenter::new(Reference::default()),
                backend: "Reference",
                bridge: UiBridge::default(),
                shell: Shell::default(),
                breakpoint: None,
                shutdown: false,
                transcript: &mut transcript,
                sdl: &sdl,
            };
            runner.open(&rom, None, None, None, None, None).unwrap();
            runner.play(1, &[]).unwrap();
            let save = |r: &mut Runner<'_, Reference>| {
                let Reply::State(bytes) = r
                    .command(
                        Command::Save {
                            label: "retained".into(),
                        },
                        false,
                    )
                    .unwrap()
                    .0
                else {
                    panic!("missing slot")
                };
                bytes
            };
            let before = save(&mut runner);
            assert!(runner.open_cd(&rom, None, &bios, None, None).is_err());
            assert_eq!(save(&mut runner), before);
            fs::write(&cue, "malformed").unwrap();
            assert!(runner.open_cd(&rom, Some(cue), &bios, None, None).is_err());
            assert_eq!(save(&mut runner), before);
            runner.play(1, &[]).unwrap();
            assert_ne!(save(&mut runner), before);
            runner.action(Action::Quit, dir.path()).unwrap();
        });
    }
}

/// Hosted libretro headless entry using the same scripted runner (zero SDL
/// windows or audio devices).
pub(crate) fn run_libretro(core: &Path, rom: Option<&Path>, fields: u32) -> io::Result<()> {
    let (core, options) = crate::launch::libretro::headless_core(core)?;
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::OpenLibretro {
                    core,
                    rom: rom.map(Path::to_owned),
                    options,
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// Explicit command-line cartridge device launch through the scripted open path.
pub(crate) fn run_cartridge_device(
    rom: &Path,
    device: &str,
    cue: Option<&Path>,
    firmware: Option<&str>,
    fields: u32,
) -> io::Result<()> {
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::Open {
                    rom: rom.into(),
                    symbols: None,
                    adapter: None,
                    device: Some(device.into()),
                    cue: cue.map(Path::to_owned),
                    firmware: firmware.map(str::to_owned),
                    xband_game: None,
                    xband_keyboard: false,
                    xband_no_offline_modem: false,
                    overlays: Vec::new(),
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// Command-line launch of a cartridge or a disc under a chain of overlay packs.
pub(crate) fn run_overlay(rom: &Path, packs: Vec<PathBuf>, fields: u32) -> io::Result<()> {
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::Open {
                    rom: rom.into(),
                    symbols: None,
                    adapter: None,
                    device: None,
                    cue: None,
                    firmware: None,
                    xband_game: None,
                    xband_keyboard: false,
                    xband_no_offline_modem: false,
                    overlays: packs,
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

/// Explicit command-line SNES XBAND + game pass-through launch mirroring MD `--xband-game`.
pub(crate) fn run_snes_xband(
    xband: &Path,
    game: &Path,
    fields: u32,
    offline_modem: bool,
    keyboard: bool,
) -> io::Result<()> {
    run_on(
        Path::new("."),
        Script {
            config: None,
            synthetic_dac: false,
            #[cfg(target_os = "linux")]
            opengl: None,
            commands: vec![
                Action::Open {
                    rom: xband.into(),
                    symbols: None,
                    adapter: None,
                    device: None,
                    cue: None,
                    firmware: None,
                    xband_game: Some(game.into()),
                    xband_keyboard: keyboard,
                    xband_no_offline_modem: !offline_modem,
                    overlays: Vec::new(),
                },
                Action::Play {
                    fields,
                    input: Vec::new(),
                },
                Action::Quit,
            ],
        },
        Presenter::new(Reference::default()),
        "Reference",
    )
}

#[cfg(test)]
mod mdplus_tests {
    use super::*;
    fn assert_megasd_firmware_construction(media: &top_runtime::megasd::MegaSdMedia, bytes: &[u8]) {
        for firmware in [
            top_session::MegaSdFirmware::default(),
            top_session::MegaSdFirmware::V103,
        ] {
            let session = media
                .session(
                    top_runtime::mdcd::CartridgeLaunch {
                        settings: &top_session::MdSettings::default(),
                        rom: bytes,
                        format: top_session::Format::Auto,
                        tmss: Box::default(),
                        svp_path: None,
                        save: None,
                        instance: std::num::NonZeroU64::MIN,
                    },
                    firmware,
                )
                .unwrap();
            let state = session.megasd_state().unwrap();
            assert_eq!(state.firmware, firmware.identity());
            assert!(!state.tracks_not_installed && state.cursor.hz != 0);
        }
    }

    #[test]
    fn mdplus_session_construction_headless_open_and_state_identity() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let rom = dir.path().join("cart.md");
            let bytes = crate::load_error::tests::synthetic_cartridge();
            fs::write(&rom, &bytes).unwrap();
            let cue = rom.with_extension("cue");
            let text = "FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n";
            fs::write(&cue, text).unwrap();
            fs::write(dir.path().join("audio.bin"), [7; 2352]).unwrap();
            let media =
                top_runtime::megasd::MegaSdMedia::import(&cue, &top_content::ImportOptions::new())
                    .unwrap();
            assert_megasd_firmware_construction(&media, &bytes);
            let sdl = top_platform_sdl::init_headless().unwrap();
            let mut transcript = Transcript::default();
            let mut runner = Runner {
                saves: Some(dir.path().join("Saves")),
                game: None,
                field_step_only: false,
                mars_view: None,
                presenter: Presenter::new(Reference::default()),
                backend: "Reference",
                bridge: UiBridge::default(),
                shell: Shell::default(),
                breakpoint: None,
                shutdown: false,
                transcript: &mut transcript,
                sdl: &sdl,
            };
            runner.open_megasd(&rom, None, None, None).unwrap();
            runner.play(1, &[]).unwrap();
            let save = |r: &mut Runner<'_, Reference>| {
                let Reply::State(bytes) = r
                    .command(
                        Command::Save {
                            label: "identity".into(),
                        },
                        false,
                    )
                    .unwrap()
                    .0
                else {
                    panic!("missing state")
                };
                bytes
            };
            let original = save(&mut runner);
            runner
                .command(Command::Load(original.clone()), false)
                .unwrap();
            runner.open_megasd(&rom, None, Some("1.03"), None).unwrap();
            runner.play(1, &[]).unwrap();
            let before = save(&mut runner);
            assert!(
                runner
                    .command(Command::Load(original.clone()), false)
                    .is_err()
            );
            assert_eq!(save(&mut runner), before);
            // Both loop directives and PCM bytes bind the pack independently of paths.
            for (cue_text, audio) in [(format!("{text} REM NOLOOP\n"), 7), (text.into(), 8)] {
                fs::write(&cue, cue_text).unwrap();
                fs::write(dir.path().join("audio.bin"), [audio; 2352]).unwrap();
                runner
                    .open_megasd(&rom, Some(cue.clone()), None, None)
                    .unwrap();
                runner.play(1, &[]).unwrap();
                let before = save(&mut runner);
                assert!(
                    runner
                        .command(Command::Load(original.clone()), false)
                        .is_err()
                );
                assert_eq!(save(&mut runner), before);
            }
            fs::write(&cue, text).unwrap();
            fs::write(dir.path().join("audio.bin"), [7; 2352]).unwrap();
            let mut changed = bytes;
            changed[0x180] ^= 1;
            fs::write(&rom, changed).unwrap();
            runner
                .open_megasd(&rom, Some(cue.clone()), None, None)
                .unwrap();
            runner.play(1, &[]).unwrap();
            let before = save(&mut runner);
            assert!(runner.command(Command::Load(original), false).is_err());
            assert_eq!(save(&mut runner), before);
            fs::remove_file(dir.path().join("audio.bin")).unwrap();
            assert!(runner.open_megasd(&rom, Some(cue), None, None).is_err());
            assert_eq!(save(&mut runner), before);
            assert!(runner.open_megasd(&rom, None, Some("1.02"), None).is_err());
            runner.action(Action::Quit, dir.path()).unwrap();
            drop(runner);
            drop(sdl);
            fs::write(dir.path().join("audio.bin"), [7; 2352]).unwrap();
            assert_scripted_megasd_open(dir.path());
        });
    }

    fn assert_scripted_megasd_open(base: &Path) {
        let script: Script = serde_json::from_str(r#"{"commands":[{"op":"open","rom":"cart.md","device":"megasd","cue":"cart.cue","firmware":"1.03"},{"op":"play","fields":1},{"op":"quit"}]}"#).unwrap();
        run_on(
            base,
            script,
            Presenter::new(Reference::default()),
            "Reference",
        )
        .unwrap();
    }
}

#[cfg(test)]
#[test]
fn mdplus_folder_rule_only_checks_direct_paths() {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("game.MD");
    fs::write(&rom, []).unwrap();
    let find = || top_runtime::megasd::companion_cue(&rom);
    assert!(find().unwrap().is_none());
    let sole = dir.path().join("soundtrack.cue");
    fs::write(&sole, []).unwrap();
    assert!(find().unwrap().is_none());
    fs::write(dir.path().join("other.cue"), []).unwrap();
    assert!(find().unwrap().is_none());
    let matching = dir.path().join("game.CUE");
    fs::write(&matching, []).unwrap();
    // A file system that ignores case finds the same file under either name.
    assert_eq!(
        fs::canonicalize(find().unwrap().unwrap()).unwrap(),
        fs::canonicalize(&matching).unwrap()
    );
    let collision = dir.path().join("game.cue");
    if !collision.exists() {
        fs::write(collision, []).unwrap();
        assert_eq!(find().unwrap(), Some(dir.path().join("game.cue")));
    }
}

#[cfg(test)]
mod libretro_script_tests {
    use super::*;

    #[test]
    fn open_libretro_script_serde_supports_optional_rom_and_options() {
        let script: Script = serde_json::from_str(
            r#"{
                "commands": [
                    {
                        "op": "open_libretro",
                        "core": "cores/sample.so",
                        "rom": null,
                        "options": { "region": "auto" }
                    },
                    { "op": "play", "fields": 4 },
                    { "op": "quit" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(script.commands.len(), 3);
        match &script.commands[0] {
            Action::OpenLibretro { core, rom, options } => {
                assert_eq!(core, Path::new("cores/sample.so"));
                assert_eq!(rom, &None);
                assert_eq!(options.get("region").map(String::as_str), Some("auto"));
            }
            _ => panic!("expected OpenLibretro action"),
        }

        let with_rom: Action = serde_json::from_str(
            r#"{"op":"open_libretro","core":"cores/sample.so","rom":"game.bin"}"#,
        )
        .unwrap();
        match with_rom {
            Action::OpenLibretro { core, rom, options } => {
                assert_eq!(core, Path::new("cores/sample.so"));
                assert_eq!(rom, Some(PathBuf::from("game.bin")));
                assert!(options.is_empty());
            }
            _ => panic!("expected OpenLibretro action"),
        }

        assert!(
            serde_json::from_str::<Action>(
                r#"{"op":"open_libretro","core":"cores/sample.so","unknown":1}"#
            )
            .is_err()
        );
    }
}

#[cfg(test)]
#[test]
fn a_script_without_settings_stays_on_the_usa_console() {
    use top_session::{CdRegion, MdSettings};
    let mut rom = crate::load_error::tests::synthetic_cartridge();
    rom[0x1f0] = b'E';
    let region = |configured| automatic_region(MdSettings::default(), configured, &rom).region();
    assert_eq!(region(false), CdRegion::Usa);
    assert_eq!(region(true), CdRegion::Europe);
}
