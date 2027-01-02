// SPDX-License-Identifier: MPL-2.0
//! The `topemu --mcp` host: games opened like the desktop opens them, on a
//! core thread that only advances when a tool asks.

mod libretro;
mod movie;
mod profile;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;
use top_content::{Family, Source};
use top_gfx::{Rotation, reference::Reference};
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, DomainId, ExecutionProfile, HostEvent, HostEventKind,
    StopReason, TapeStatus, Time, Ym2610VgmCapture,
};
use top_mcp::{
    AudioChunk, AvSummary, LoadRequest, Machine, MachineInfo, MoviePlayback, MovieRequest, Opener,
    OptionSummary, Picture, ProbeOperation, Result, Server, ToolError, VgmExport,
};
use top_music::vgm::{self, OpnbBank, Ym2610Capture, Ym2610CaptureWrite};
use top_runtime::{
    Command, CommandError, Event, MonotonicClock, NeoGeoCabinetAction, PlaybackConfig, Reply,
    RuntimeOptions,
    config::Config,
    content::{CARTRIDGE_SYSTEM, CARTRIDGE_SYSTEMS},
    input::ConsoleAction,
    movie::MovieCommand,
};
use top_ui::settings::DataFolder;

use crate::{
    GameRuntime,
    folders::{self, Folders},
    launch::{self, Staged},
    load_trace::Trace,
    presenter::Presenter,
};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Both desktop MCP entry points accept trusted local native ports and export
/// YM2610 captures with the desktop's VGM encoder.
fn server(options: &[OsString]) -> io::Result<Server> {
    Ok(Server::new(Box::new(Host::parse(options)?))
        .with_native_ports()
        .with_ym2610_vgm_exporter(Box::new(export_ym2610_vgm)))
}

/// Encode the whole file first, then replace the target in one step.
fn export_ym2610_vgm(capture: &Ym2610VgmCapture, path: &Path) -> Result<VgmExport> {
    let failed = |error: vgm::Error| ToolError(format!("VGM export failed: {error}"));
    let writes: Vec<_> = capture
        .writes
        .iter()
        .map(|write| Ym2610CaptureWrite {
            tick: write.tick,
            bank: if write.bank == 0 {
                OpnbBank::A
            } else {
                OpnbBank::B
            },
            reg: write.reg,
            value: write.value,
        })
        .collect();
    let payload = Ym2610Capture {
        tick_hz: capture.tick_hz,
        chip_hz: capture.chip_hz,
        duration_ticks: capture.duration_ticks,
        writes: &writes,
        adpcm_a: &capture.adpcm_a,
        adpcm_b: &capture.adpcm_b,
        system: capture.board_name,
        system_ja: capture.board_name_ja,
        title: "YM2610 Capture",
        notes: "Captured with TopEmu YM2610 debugger",
    };
    let compressed = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vgz"));
    let format = if compressed {
        vgm::Format::Vgz
    } else {
        vgm::Format::Vgm
    };
    let samples = payload.total_samples().map_err(failed)?;
    let image = vgm::encode_ym2610_capture(&payload, format).map_err(failed)?;
    top_runtime::atomic_replace(path, &image)
        .map_err(|error| ToolError(format!("Could not write {}: {error}", path.display())))?;
    Ok(VgmExport {
        bytes: image.len(),
        samples,
    })
}

/// Serve the standard streams until the client closes them.
pub(crate) fn run(options: &[OsString]) -> io::Result<()> {
    let mut server = server(options)?;
    top_mcp::serve(&mut server, io::stdin().lock(), io::stdout().lock())
}

/// Run one script, print its report and fail when a step failed.
pub(crate) fn run_script(path: &Path, options: &[OsString]) -> io::Result<()> {
    let mut server = server(options)?;
    let report = top_mcp::run_file(&mut server, path).map_err(io::Error::other)?;
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    println!();
    if report["ok"] == true {
        Ok(())
    } else {
        Err(io::Error::other("the script stopped at a failed step"))
    }
}

struct Host {
    config: Config,
    explicit_config: bool,
    bios_dir: Option<PathBuf>,
}

impl Host {
    fn parse(options: &[OsString]) -> io::Result<Self> {
        let mut host = Self {
            config: Config::default(),
            explicit_config: false,
            bios_dir: None,
        };
        for pair in options.chunks(2) {
            match pair {
                [key, path] if key == "--config" => {
                    let path = Path::new(path);
                    if !path.is_file() {
                        return Err(io::Error::other(format!(
                            "There is no settings file at {}.",
                            path.display()
                        )));
                    }
                    host.config = folders::read_toml(path)?;
                    host.explicit_config = true;
                }
                [key, path] if key == "--bios-dir" => host.bios_dir = Some(path.into()),
                _ => {
                    return Err(io::Error::other(
                        "Expected --config PATH or --bios-dir DIR.",
                    ));
                }
            }
        }
        Ok(host)
    }

    /// The firmware folder: the call's, then the command line's, then the
    /// one the desktop uses.
    fn bios_folder(&self, bios: Option<&Path>) -> Result<PathBuf> {
        if let Some(bios) = bios {
            if bios.is_dir() {
                return Ok(bios.to_owned());
            }
            if !bios.is_file() {
                return Err(ToolError(format!(
                    "There is no firmware at {}.",
                    bios.display()
                )));
            }
            return Ok(match bios.parent() {
                Some(folder) if !folder.as_os_str().is_empty() => folder.to_owned(),
                _ => PathBuf::from("."),
            });
        }
        if let Some(folder) = &self.bios_dir {
            return Ok(folder.clone());
        }
        Ok(folders::headless_folders()
            .map_err(|error| ToolError(error.to_string()))?
            .path(DataFolder::Bios, &self.config))
    }
}

/// What `system` asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum System {
    /// A saved cartridge choice, by its settings key.
    Cartridge(&'static str),
    Arcade,
    CpsChanger,
    A8,
    /// These follow from the file, so the request is only checked.
    Mars,
    MegaCd,
    MarsCd,
}

fn system(name: &str) -> Result<Option<System>> {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_lowercase())
            .collect()
    };
    let asked = plain(name);
    Ok(Some(match asked.as_str() {
        "auto" | "" => return Ok(None),
        "arcade" => System::Arcade,
        "cpschanger" | "capcomcpschanger" => System::CpsChanger,
        "genesis" | "segagenesis" | "segamegadrive" => System::Cartridge("md"),
        "a8" | "xegs" | "atarixegs" => System::A8,
        "32x" | "mega32x" | "sega32x" => System::Mars,
        "mcd" | "megacd" | "segacd" => System::MegaCd,
        "32xcd" | "megacd32x" | "segacd32x" => System::MarsCd,
        _ => CARTRIDGE_SYSTEMS
            .iter()
            .find(|(key, label)| plain(key) == asked || plain(label) == asked)
            .map(|(key, _)| System::Cartridge(key))
            .ok_or_else(|| {
                let known: Vec<_> = CARTRIDGE_SYSTEMS.iter().map(|(key, _)| *key).collect();
                ToolError(format!(
                    "Unknown system `{name}`. Use one of {}, cps_changer, 32x, mcd, 32xcd or a8.",
                    known.join(", ")
                ))
            })?,
    }))
}

fn check_system(asked: Option<System>, staged: &Staged) -> Result<()> {
    let found = match asked {
        None | Some(System::Cartridge(_)) => return Ok(()),
        Some(System::A8) => false,
        Some(System::CpsChanger) => staged.family == Family::CpsChanger,
        Some(System::Arcade) => staged.family == Family::Arcade,
        Some(System::Mars) => staged.family == Family::S32x && !staged.is_x32cd(),
        Some(System::MegaCd) => staged.is_mega_cd(),
        Some(System::MarsCd) => staged.is_x32cd(),
    };
    if found {
        Ok(())
    } else {
        Err(ToolError(format!(
            "The file is for {}. Omit `system` to open it.",
            staged.system_label()
        )))
    }
}

impl Host {
    fn open_a8(&self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let failed = |error: io::Error| ToolError(error.to_string());
        // It has one profile, so there is nothing to apply.
        profile::asked(&request.options, Family::Atari8Bit.system(), None)?;
        let mut options: top_runtime::launch::a8::Options = request
            .a8
            .clone()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| ToolError(error.to_string()))?
            .unwrap_or_default();
        if options.cartridge.is_some() {
            return Err(ToolError::new(top_i18n::t!("a8-mcp-cartridge")));
        }
        let cartridge = request.path != Path::new("-") && !request.path.as_os_str().is_empty();
        options.cartridge = cartridge.then(|| request.path.clone());
        if let Some(bios) = &request.bios {
            if options.bios.is_some() || options.bios_dir.is_some() {
                return Err(ToolError::new(top_i18n::t!("a8-mcp-firmware")));
            }
            if bios.is_dir() {
                options.bios_dir = Some(bios.clone());
            } else {
                options.bios = Some(bios.clone());
            }
        }
        if options.bios.is_none() && options.bios_dir.is_none() && options.testboot.is_none() {
            options.bios_dir.clone_from(&self.bios_dir);
        }
        let initial_fields = u64::from(options.frames);
        let core =
            launch::a8::prepare(options, Path::new("."), &self.config, |_| {}).map_err(failed)?;
        let (pcm_buf, pcm_tap) = make_pcm_tap();
        let runtime = top_runtime::Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                pcm_tap: Some(pcm_tap),
                playback: PlaybackConfig {
                    rewind_enabled: Some(false),
                    ..PlaybackConfig::default()
                },
                ..RuntimeOptions::default()
            },
            move |_| Ok(core),
        )
        .map_err(failed)?;
        Ok(Box::new(Session {
            changer: false,
            cabinet: 0,
            info: MachineInfo {
                system: top_i18n::t!("a8-system-name"),
                game: if cartridge {
                    request
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    top_i18n::t!("a8-system-name")
                },
            },
            xegs_initial_fields: Some(initial_fields),
            composite: false,
            game: GameRuntime::new(runtime),
            presenter: Presenter::new(Reference::default()),
            last_composed: None,
            pcm_buf,
            movie: None,
            _scratch: None,
        }))
    }
}

fn apply_launch_options(
    config: &mut Config,
    source: &Source,
    request: &LoadRequest,
    asked: Option<System>,
) -> Result<()> {
    if profile::named(&request.options) {
        config.forget_game_profiles();
    }
    for (key, value) in &request.options {
        config.options.insert(key.clone(), value.clone());
    }
    if matches!(asked, Some(System::Arcade | System::CpsChanger))
        || top_runtime::family::scan_set(&request.path).is_some()
    {
        return Ok(());
    }
    let game = launch::cartridge_key(source).map_err(|error| ToolError(error.to_string()))?;
    if let Some(game) = game {
        if !request.options.is_empty() {
            let entry = config.game_options.entry(game.clone()).or_default();
            for (key, value) in &request.options {
                entry.insert(key.clone(), value.clone());
            }
        }
        if let Some(System::Cartridge(key)) = asked {
            config
                .game_options
                .entry(game)
                .or_default()
                .insert(CARTRIDGE_SYSTEM.into(), key.into());
        }
    } else if matches!(asked, Some(System::Cartridge(_))) {
        return Err(ToolError::new(
            "A disc names its own system. Omit `system` to open it.",
        ));
    }
    Ok(())
}

fn format_refusal(refusal: launch::Refusal) -> ToolError {
    let summary = refusal.problem.summary;
    let detail = refusal.problem.detail;
    if detail.is_empty() || detail == summary {
        ToolError(summary)
    } else {
        ToolError(format!("{summary} {detail}"))
    }
}

impl Opener for Host {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let asked = request.system.as_deref().map(system).transpose();
        if matches!(asked, Ok(Some(Some(System::A8)))) {
            return self.open_a8(request);
        }
        if !request.path.is_file()
            && !(request.path.is_dir()
                && (matches!(asked, Ok(Some(Some(System::Arcade | System::CpsChanger))))
                    || top_runtime::family::scan_set(&request.path).is_some()))
        {
            return Err(ToolError(format!(
                "There is no game at {}.",
                request.path.display()
            )));
        }
        let asked = asked?.flatten();
        if request.a8.is_some() {
            return Err(ToolError::new(top_i18n::t!("a8-mcp-options")));
        }
        let (folders, scratch) = session_folders(request)?;
        let mut config = self.config.clone();
        crate::bios::set_path(
            &mut config,
            crate::bios::FOLDER,
            Some(&self.bios_folder(request.bios.as_deref())?.to_string_lossy()),
        );
        let source = Source::file(&request.path);
        apply_launch_options(&mut config, &source, request, asked)?;
        let forced = match asked {
            Some(System::Arcade) => Some(Family::Arcade),
            Some(System::CpsChanger) => Some(Family::CpsChanger),
            _ => None,
        };
        let staged = if let Some(family) = forced {
            launch::family::stage_set(&config, &folders, &source, Some(family), None)
                .ok_or_else(|| ToolError::new("Unrecognized ROM set."))?
        } else {
            launch::stage_game_traced(&config, &folders, &source, None, &Trace::default())
        }
        .map_err(format_refusal)?;
        check_system(asked, &staged)?;
        let wanted = if staged.is_libretro() {
            profile::refuse_hosted(&request.options)?;
            None
        } else {
            profile::asked(&request.options, staged.system(), Some(&staged.key))?
        };
        let machine = start(request, &staged, scratch)?;
        profile::confirm(wanted, machine.as_ref())?;
        Ok(machine)
    }

    fn inspect_movie(&self, path: &Path) -> Result<serde_json::Value> {
        movie::inspect(path)
    }

    fn open_movie(&mut self, request: &MovieRequest) -> Result<Box<dyn Machine>> {
        self.start_movie(request)
    }

    fn libretro_cores(&self) -> Result<Vec<top_mcp::LibretroCore>> {
        self.list_cores()
    }

    fn open_libretro(&mut self, core: &Path, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        self.start_libretro(core, request)
    }
}

fn session_folders(request: &LoadRequest) -> io::Result<(Folders, Option<TempDir>)> {
    if let Some(root) = &request.base_dir {
        std::fs::create_dir_all(root)?;
        Ok((Folders::legacy(root.clone()), None))
    } else {
        let scratch = tempfile::tempdir()?;
        Ok((Folders::legacy(scratch.path().to_owned()), Some(scratch)))
    }
}

fn start(
    request: &LoadRequest,
    staged: &Staged,
    scratch: Option<TempDir>,
) -> Result<Box<dyn Machine>> {
    let (pcm_buf, pcm_tap) = make_pcm_tap();
    let game = staged
        .spawn(
            MonotonicClock::default(),
            RuntimeOptions {
                pcm_tap: Some(pcm_tap),
                playback: PlaybackConfig {
                    rewind_enabled: Some(false),
                    ..PlaybackConfig::default()
                },
                ..RuntimeOptions::default()
            },
        )
        .map_err(format_refusal)?;
    Ok(Box::new(Session {
        changer: staged.family == Family::CpsChanger,
        cabinet: 0,
        info: MachineInfo {
            system: if staged.libretro().is_some() {
                "libretro".into()
            } else {
                staged.system_label()
            },
            game: request
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        },
        xegs_initial_fields: None,
        composite: staged.family == Family::S32x || staged.is_x32cd(),
        game,
        presenter: Presenter::new(Reference::default()),
        last_composed: None,
        pcm_buf,
        movie: None,
        _scratch: scratch,
    }))
}

type PcmQueue = Arc<Mutex<Vec<AudioChunk>>>;

#[allow(clippy::cast_precision_loss)]
fn make_pcm_tap() -> (PcmQueue, top_runtime::PcmTap) {
    let queue: PcmQueue = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&queue);
    let tap: top_runtime::PcmTap = Arc::new(move |rate, frames| {
        if frames.is_empty() || rate.numerator == 0 {
            return;
        }
        let sample_rate = rate.numerator as f64 / rate.denominator.get() as f64;
        let mut guard = sink.lock().unwrap_or_else(PoisonError::into_inner);
        guard.push(AudioChunk {
            sample_rate,
            samples: frames.to_vec(),
        });
    });
    (queue, tap)
}

struct Session {
    changer: bool,
    cabinet: u32,
    info: MachineInfo,
    xegs_initial_fields: Option<u64>,
    /// The 32X picture is composed on request.
    composite: bool,
    // Declared before `_scratch`, so the core stops before its folder goes.
    game: GameRuntime,
    presenter: Presenter<Reference>,
    /// Cached last completed composed picture for 32X so mid-frame stops keep
    /// the same native 320x224 dimensions instead of falling back to 1280x224.
    last_composed: Option<Picture>,
    pcm_buf: PcmQueue,
    /// The movie that the session was opened from or recorded last.
    movie: Option<movie::Playback>,
    _scratch: Option<TempDir>,
}

fn refusal(error: CommandError) -> ToolError {
    match error {
        CommandError::Debug(error) => error.into(),
        CommandError::MustBePaused => ToolError::new("The game is running."),
        CommandError::Io(error) => ToolError(error.to_string()),
        CommandError::Movie(error) => ToolError(format!("The session refused: {error}.")),
        error => ToolError(format!("The session refused: {error:?}")),
    }
}

impl Session {
    fn cabinet_input(&mut self, actions: u32) -> Result<()> {
        self.input(HostEvent {
            at: None,
            kind: HostEventKind::Device {
                path: DevicePath::CONSOLE,
                input: DeviceInput {
                    actions,
                    ..DeviceInput::default()
                },
            },
        })?;
        self.cabinet = actions;
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<(Reply, Option<StopReason>)> {
        let lost = |error: io::Error| ToolError(format!("The core thread failed: {error}"));
        let tag = self.game.send(command).map_err(lost)?;
        let deadline = Instant::now() + TIMEOUT;
        let mut events = Vec::new();
        let mut reply = None;
        let mut stop = None;
        loop {
            // Read before the drain, so a last reply is not lost.
            let gone = self.game.runtime.events().disconnected();
            self.game.drain(&mut events);
            for event in events.drain(..) {
                match event {
                    Event::Command {
                        tag: received,
                        result,
                    } if received == tag => reply = Some(result.map_err(refusal)),
                    Event::Stopped(reason) => stop = Some(reason),
                    Event::Movie(event) => {
                        if let Some(movie) = &mut self.movie {
                            movie.paused(event);
                        }
                    }
                    Event::InputFailed(error) => {
                        return Err(ToolError(format!("The input was refused: {error:?}")));
                    }
                    _ => {}
                }
            }
            if let Some(reply) = reply.take() {
                // The core queues a stop before the reply to the command. A
                // refused command can still have left the movie.
                self.presenter.take(&mut self.game.frames);
                if let Some(movie) = &mut self.movie {
                    movie.follow(self.game.runtime.status().movie);
                }
                return reply.map(|reply| (reply, stop));
            }
            if gone {
                return Err(ToolError::new(
                    "The core thread stopped. Open the game again.",
                ));
            }
            if Instant::now() >= deadline {
                return Err(ToolError::new("The core did not answer in 30 seconds."));
            }
            thread::sleep(Duration::from_micros(100));
        }
    }
}

impl Session {
    /// Run a command after which the last picture is no longer the machine's.
    /// The core may publish the restored one with its reply.
    fn discontinuity(&mut self, command: Command) -> Result<()> {
        let before = std::mem::take(&mut self.presenter.picture);
        let before_composed = self.last_composed.take();
        let result = self.command(command);
        if result.is_err() && self.presenter.picture.is_none() {
            self.presenter.picture = before;
            self.last_composed = before_composed;
        }
        result.map(drop)
    }
}

impl Machine for Session {
    fn region_memory(&mut self) -> Option<&mut dyn top_mcp::RegionMemory> {
        self.game.hosted_snapshot.as_ref()?;
        Some(self)
    }

    fn info(&self) -> MachineInfo {
        self.info.clone()
    }

    fn execution_profile(&self) -> Option<ExecutionProfile> {
        let report = self
            .game
            .runtime
            .inspect(|_, inspected| inspected.execution)
            .ok()?;
        Some(report.recv_timeout(TIMEOUT).ok()??.selected)
    }

    fn initial_fields(&self) -> u64 {
        self.xegs_initial_fields
            .or(self.movie.as_ref().map(movie::Playback::start))
            .unwrap_or(0)
    }

    fn field_digests(&self) -> Option<(u64, u64)> {
        self.xegs_initial_fields?;
        self.game
            .runtime
            .status()
            .digests
            .map(|digest| (digest.vid2, digest.aud1))
    }

    fn av_info(&self) -> Option<AvSummary> {
        let av = self.game.runtime.status().av_info?;
        Some(AvSummary {
            width: av.width,
            height: av.height,
            fps_num: av.fps.numerator,
            fps_den: av.fps.denominator.get(),
            sample_rate_num: av.sample_rate.numerator,
            sample_rate_den: av.sample_rate.denominator.get(),
            aspect_num: av.aspect.numerator,
            aspect_den: av.aspect.denominator.get(),
        })
    }

    fn tape(&self) -> Option<TapeStatus> {
        self.game.runtime.status().tape
    }

    fn movie(&self) -> Option<MoviePlayback> {
        self.movie.as_ref().map(movie::Playback::report)
    }

    fn take_movie_pause(&mut self) -> bool {
        self.movie.as_mut().is_some_and(movie::Playback::take_pause)
    }

    fn stop_movie(&mut self) -> Result<()> {
        self.command(Command::Movie(MovieCommand::Stop)).map(drop)
    }

    fn record_movie(&mut self, from_power_on: bool) -> Result<()> {
        self.record(from_power_on)
    }

    fn finish_recording(&mut self) -> Result<Vec<u8>> {
        self.finish_record()
    }

    fn take_audio(&mut self) -> Vec<AudioChunk> {
        let mut guard = self.pcm_buf.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *guard)
    }

    fn console_action(&mut self, action: &str) -> Result<()> {
        let key = action.trim().to_ascii_lowercase();
        if self.changer {
            return Err(ToolError::new("CPS Changer uses pad controls only."));
        }
        if self.cut().domain == DomainId::Arcade {
            let bit = match key.as_str() {
                "coin" | "coin1" => 0,
                "coin2" => 1,
                "coin3" => 2,
                "coin4" => 3,
                "service" => 4,
                "service2" => 5,
                "test" => 6,
                "tilt" => 7,
                "start" | "start1" => 8,
                "start2" => 9,
                _ => return Err(ToolError(format!("Unknown Arcade cabinet switch {action}"))),
            };
            return self.cabinet_input(self.cabinet | (1 << bit));
        }
        let command = match key.as_str() {
            "coin" | "coin1" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin1),
            "coin2" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin2),
            "coin3" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin3),
            "coin4" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin4),
            "service" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Service),
            "test" => Command::NeoGeoCabinet(NeoGeoCabinetAction::Test),
            "next_game" => Command::NeoGeoCabinet(NeoGeoCabinetAction::NextGame),
            "prev_game" => Command::NeoGeoCabinet(NeoGeoCabinetAction::PrevGame),
            "game_reset" | "reset" => Command::Console(ConsoleAction::GameReset),
            "select" => Command::Console(ConsoleAction::Select),
            "color" | "colour" | "bw" | "toggle_colour" => {
                Command::Console(ConsoleAction::ToggleColour)
            }
            "left_difficulty" => Command::Console(ConsoleAction::ToggleLeftDifficulty),
            "right_difficulty" => Command::Console(ConsoleAction::ToggleRightDifficulty),
            "pause" => Command::Console(ConsoleAction::Pause),
            "start" => Command::Console(ConsoleAction::Start),
            "option" => Command::Console(ConsoleAction::Option),
            _ => {
                return Err(ToolError(format!(
                    "Unknown console action `{action}`. Use coin1..coin4, service, test, next_game, prev_game, reset, select, pause, start, option, toggle_colour, left_difficulty or right_difficulty."
                )));
            }
        };
        self.command(command).map(drop)
    }

    fn available_options(&self) -> Vec<OptionSummary> {
        let Ok(rx) = self.game.runtime.inspect(|_, inspected| inspected.options) else {
            return Vec::new();
        };
        let Ok(defs) = rx.recv_timeout(TIMEOUT) else {
            return Vec::new();
        };
        defs.into_iter()
            .map(|(def, current)| OptionSummary {
                key: def.key,
                label: def.label,
                default: def.default,
                current,
                values: def.values.into_iter().map(|v| v.key).collect(),
                takes_effect_on_load: def.takes_effect_on_load,
            })
            .collect()
    }

    fn cut(&self) -> Time {
        self.game.runtime.status().cut
    }

    fn device(&self, path: DevicePath) -> Option<(&'static DeviceControls, DeviceInput)> {
        let reply = self.game.runtime.device(path).ok()?;
        reply.recv_timeout(TIMEOUT).ok()?
    }

    fn xg1_window(&self, port: u32) -> Option<[u16; 2]> {
        let status = self.game.runtime.status();
        let device = match port {
            0 => status.port_one_device,
            1 => status.port_two_device,
            _ => None,
        };
        matches!(
            device,
            Some(top_session::A2600_LIGHT_GUN | top_runtime::input::A7800_LIGHT_GUN)
        )
        .then_some(status.xg1_window)
        .flatten()
    }

    fn a7800_difficulty(&self) -> Option<[bool; 2]> {
        Some(self.game.runtime.status().a7800_console?.difficulty_a)
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let (_, stop) = self.command(Command::RunField)?;
        if self.cabinet != 0 {
            self.cabinet_input(0)?;
        }
        Ok(stop)
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        if matches!(event.kind, HostEventKind::Reset(_)) {
            return self.discontinuity(Command::Input(event));
        }
        self.command(Command::Input(event)).map(drop)
    }

    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        let gone = "The core thread stopped. Open the game again.";
        self.game
            .runtime
            .with_probe(operation)
            .map_err(|_| ToolError::new(gone))?
            .recv()
            .map_err(|_| ToolError::new(gone))?
            .map_err(refusal)
    }

    fn picture(&mut self) -> Result<Picture> {
        // The composed picture has no reset of its own, so the frame decides.
        if self.composite && self.presenter.picture.is_some() {
            let composed = match self.command(Command::NativeCapture)?.0 {
                Reply::NativeCapture(frame) => frame,
                _ => None,
            };
            if let Some(frame) = composed {
                let ([width, height], rgb) = Presenter::<Reference>::native_rgb(
                    &frame,
                    self.presenter.gg_view,
                    Rotation::R0,
                )
                .map_err(|error| ToolError(error.to_string()))?;
                let pic = Picture { width, height, rgb };
                self.last_composed = Some(pic.clone());
                return Ok(pic);
            }
            if let Some(cached) = &self.last_composed {
                return Ok(cached.clone());
            }
        }
        let rotation = self.game.runtime.status().video_rotation;
        let frame = self.presenter.picture.as_ref().ok_or_else(|| {
            ToolError::new("No picture yet. Run at least one frame with run.step_frames.")
        })?;
        let ([width, height], rgb) =
            Presenter::<Reference>::native_rgb(frame, self.presenter.gg_view, rotation)
                .map_err(|error| ToolError(error.to_string()))?;
        Ok(Picture { width, height, rgb })
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        match self
            .command(Command::Save {
                label: "mcp".into(),
            })?
            .0
        {
            Reply::State(state) => Ok(state),
            _ => Err(ToolError::new("The session saved no state.")),
        }
    }

    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.discontinuity(Command::Load(state))
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::Ym2610VgmWrite;

    use super::*;

    #[test]
    fn systems_are_named_by_key_label_or_common_name() {
        assert_eq!(system("auto").unwrap(), None);
        assert_eq!(system("Arcade").unwrap(), Some(System::Arcade));
        assert_eq!(system("cps_changer").unwrap(), Some(System::CpsChanger));
        assert_eq!(system("md").unwrap(), Some(System::Cartridge("md")));
        assert_eq!(system("Mega Drive").unwrap(), Some(System::Cartridge("md")));
        assert_eq!(
            system("Game Boy Advance").unwrap(),
            Some(System::Cartridge("gba"))
        );
        assert_eq!(system("Mega CD 32X").unwrap(), Some(System::MarsCd));
        assert!(system("toaster").unwrap_err().0.contains("gba"));
    }

    #[test]
    fn native_open_bypasses_rom_staging() {
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"session.open","arguments":{"system":"native","path":"missing-port","timeout_ms":0}}}"#;
        let mut reply = Vec::new();
        top_mcp::serve(&mut server(&[]).unwrap(), &request[..], &mut reply).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert!(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("timeout_ms")
        );
    }

    fn capture() -> Ym2610VgmCapture {
        let write = |tick, bank, reg, value| Ym2610VgmWrite {
            tick,
            bank,
            reg,
            value,
        };
        Ym2610VgmCapture {
            board_name: "Synthetic board",
            board_name_ja: "",
            tick_hz: 60,
            chip_hz: 8_000_000,
            duration_ticks: 2,
            writes: vec![write(0, 0, 8, 15), write(1, 1, 1, 0x3f)],
            adpcm_a: vec![0x12; 4],
            adpcm_b: Vec::new(),
            dropped: 0,
        }
    }

    #[test]
    fn ym2610_export_writes_vgm_and_vgz() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.vgm");
        let written = export_ym2610_vgm(&capture(), &path).unwrap();
        let image = std::fs::read(&path).unwrap();
        assert_eq!(written.bytes, image.len());
        assert_eq!(written.samples, 1470);
        assert!(image.starts_with(b"Vgm "));
        assert_eq!(image[0x18..0x1c], 1470_u32.to_le_bytes());
        // The sample block, then both writes one 60 Hz wait apart.
        assert_eq!(image[0x50..0x53], [0x67, 0x66, 0x82]);
        assert_eq!(
            image[0x63..0x6c],
            [0x58, 8, 15, 0x62, 0x59, 1, 0x3f, 0x62, 0x66]
        );

        let path = folder.path().join("a.VGZ");
        let written = export_ym2610_vgm(&capture(), &path).unwrap();
        let image = std::fs::read(&path).unwrap();
        assert_eq!(written.bytes, image.len());
        assert_eq!(written.samples, 1470);
        assert!(image.starts_with(&[0x1f, 0x8b]));
    }

    #[test]
    fn a_failed_ym2610_export_keeps_the_previous_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.vgm");
        std::fs::write(&path, b"previous").unwrap();
        let mut late = capture();
        late.duration_ticks = 0;
        let mut clockless = capture();
        clockless.tick_hz = 0;
        for bad in [late, clockless] {
            assert!(
                export_ym2610_vgm(&bad, &path)
                    .unwrap_err()
                    .0
                    .contains("VGM export failed")
            );
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"previous");
        assert!(export_ym2610_vgm(&capture(), &folder.path().join("no/a.vgm")).is_err());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_desktop_server_registers_the_ym2610_exporter() {
        let folder = tempfile::tempdir().unwrap();
        let request = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "ym2610.vgm", "arguments": {
                "action": "export", "path": folder.path().join("a.vgm"),
            }},
        })
        .to_string();
        let mut reply = Vec::new();
        top_mcp::serve(&mut server(&[]).unwrap(), request.as_bytes(), &mut reply).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        // Past the encoder check, so only the game is missing.
        assert!(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("No game is open")
        );
    }

    #[test]
    fn options_come_in_known_pairs() {
        let parse =
            |options: &[&str]| Host::parse(&options.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(
            parse(&["--bios-dir", "firmware"]).unwrap().bios_dir,
            Some("firmware".into())
        );
        assert!(parse(&["--bios-dir"]).is_err());
        assert!(parse(&["--config", "/nonexistent/settings.toml"]).is_err());
        assert!(parse(&["--gdb", "127.0.0.1:0"]).is_err());
    }
}
