// SPDX-License-Identifier: MPL-2.0
//! File-based XEGS launch and field scripts shared by the headless hosts.

use std::{
    ffi::OsString,
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};
use top_cheats::{Kind, Patches};
use top_content::firmware::{Folder, Slot};
use top_core::a8::{BoardProfile, Boot, ControllerKind, Model, VideoStandard};
use top_host_api::{
    AudioSink, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind,
    PcmBatch, ResetKind, RunControl, RunOutcome, StateContext, Time, VideoOut, a8,
};
use top_session::a8::{A8Boot, A8FirmwareOrigin, A8Seed, A8Session};

use super::{
    Cartridge, FirmwareHashes, Images, LaunchError, Role, boot_resolved, boot_session,
    boot_with_firmware, fresh_seed, read_firmware,
};

/// File names are relative to the calling script's directory, when applicable.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub cartridge: Option<PathBuf>,
    pub cart_type: Option<u32>,
    pub bios: Option<PathBuf>,
    pub bios_dir: Option<PathBuf>,
    pub basic: Option<PathBuf>,
    pub game: Option<PathBuf>,
    pub testboot: Option<PathBuf>,
    pub video: Option<String>,
    pub port1: Option<String>,
    pub port2: Option<String>,
    pub boot: Option<String>,
    pub boot_keys: Vec<String>,
    pub seed: Option<String>,
    pub input_script: Option<PathBuf>,
    pub state_in: Option<PathBuf>,
    pub state_out: Option<PathBuf>,
    pub ram_cheats: Vec<String>,
    pub rom_cheats: Vec<String>,
    pub frames: u32,
}

#[derive(Debug)]
pub enum ToolLaunchError {
    Launch(LaunchError),
    File {
        path: PathBuf,
        error: io::Error,
    },
    InvalidOption {
        option: &'static str,
        expected: &'static str,
    },
    InvalidPort {
        port: u8,
        value: String,
    },
    Seed(io::Error),
    Script(serde_json::Error),
    Input {
        frame: u32,
        error: top_session::a8::A8EventError,
    },
    Patches(top_cheats::DecodeError),
    PatchTarget(top_host_api::DebugError),
    State(top_host_api::StateError),
    Pace(top_session::a8::A8Refusal),
    Stopped {
        frame: u32,
        tick: u64,
    },
    MissingDigests {
        frame: u32,
    },
}

impl std::fmt::Display for ToolLaunchError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Launch(error) => write!(out, "Atari XEGS: {error}"),
            Self::File { path, error } => write!(out, "{}: {error}", path.display()),
            Self::InvalidOption { option, expected } => write!(out, "{option}: supply {expected}"),
            Self::InvalidPort { port, value } => write!(
                out,
                "Atari XEGS port {port} device {value:?}: supply empty, joystick, paddles or lightgun"
            ),
            Self::Seed(error) => write!(out, "Atari XEGS host seed: {error}"),
            Self::Script(error) => write!(out, "Atari XEGS input script: {error}"),
            Self::Input { frame, error } => {
                write!(out, "Atari XEGS input at frame {frame}: {error:?}")
            }
            Self::Patches(error) => write!(out, "Atari XEGS cheat: {error}"),
            Self::PatchTarget(error) => write!(out, "Atari XEGS cheat target: {error:?}"),
            Self::State(error) => write!(out, "Atari XEGS state: {error:?}"),
            Self::Pace(refusal) => write!(out, "Atari XEGS unpaced execution refused: {refusal:?}"),
            Self::Stopped { frame, tick } => {
                write!(out, "Atari XEGS stopped at tick {tick} (frame {frame})")
            }
            Self::MissingDigests { frame } => write!(
                out,
                "Atari XEGS frame {frame} did not produce native audio and video digests"
            ),
        }
    }
}

impl std::error::Error for ToolLaunchError {}

fn invalid(option: &'static str, expected: &'static str) -> ToolLaunchError {
    ToolLaunchError::InvalidOption { option, expected }
}

fn file(base: &Path, path: &Path) -> Result<Vec<u8>, ToolLaunchError> {
    let path = base.join(path);
    fs::read(&path).map_err(|error| ToolLaunchError::File { path, error })
}

fn read_cartridge(base: &Path, path: &Path) -> Result<Vec<u8>, ToolLaunchError> {
    use top_content::{Family, FamilyChoice, FamilyProvenance, identify_family};
    let path = base.join(path);
    let (bytes, source) = top_content::Source::file(&path)
        .read_xegs_cartridge()
        .map_err(|error| ToolLaunchError::File { path, error })?;
    let path = source.game_path();
    let identified = identify_family(Some(path), &bytes, bytes.len() as u64, None)
        .and_then(|candidate| candidate.resolve(FamilyChoice::Auto));
    if identified.is_ok_and(|identity| {
        identity.family != Family::Atari8Bit
            && matches!(
                identity.provenance,
                FamilyProvenance::Header
                    | FamilyProvenance::Catalogue
                    | FamilyProvenance::BoardProfile
            )
    }) || path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("a52"))
    {
        return Err(ToolLaunchError::Launch(LaunchError::WrongCartridgeFamily));
    }
    Ok(bytes)
}

fn port(
    value: Option<&str>,
    number: u8,
    default: ControllerKind,
) -> Result<ControllerKind, ToolLaunchError> {
    match value {
        None => Ok(default),
        Some("empty") => Ok(ControllerKind::Empty),
        Some("joystick") => Ok(ControllerKind::Joystick),
        Some("paddles") => Ok(ControllerKind::Paddles),
        Some("lightgun") => Ok(ControllerKind::LightGun),
        Some(value) => Err(ToolLaunchError::InvalidPort {
            port: number,
            value: value.into(),
        }),
    }
}

impl Options {
    fn boot(&self) -> Result<A8Boot, ToolLaunchError> {
        let video = match self.video.as_deref() {
            None | Some("ntsc") => VideoStandard::Ntsc,
            Some("pal") => VideoStandard::Pal,
            _ => return Err(invalid("video", "ntsc or pal")),
        };
        let mut boot = A8Boot::default();
        boot.config.profile = BoardProfile::new(Model::Xegs, video, None).map_err(|error| {
            ToolLaunchError::Launch(LaunchError::Machine(top_core::a8::PowerOnError::Launch(
                error,
            )))
        })?;
        boot.config.boot = match self.boot.as_deref() {
            None | Some("normal") => Boot::BasicOff,
            Some("basic") => Boot::Basic,
            Some("game") => Boot::Game,
            _ => return Err(invalid("boot", "normal, basic or game")),
        };
        boot.ports = [
            port(self.port1.as_deref(), 1, ControllerKind::Joystick)?,
            port(self.port2.as_deref(), 2, ControllerKind::Empty)?,
        ];
        boot.seed = match self.seed.as_deref() {
            None | Some("default") => A8Seed::Default,
            Some("host") if self.state_in.is_some() => {
                return Err(invalid(
                    "seed",
                    "the recorded decimal seed when loading a state",
                ));
            }
            Some("host") => fresh_seed().map_err(ToolLaunchError::Seed)?,
            Some(seed) => A8Seed::User(
                seed.parse()
                    .map_err(|_| invalid("seed", "default, host or a decimal u64"))?,
            ),
        };
        Ok(boot)
    }

    /// Boot with the selected firmware, cartridge, ports and initial state.
    ///
    /// # Errors
    /// Invalid launch options, images, state or cheats abort the launch.
    pub fn start(&self, base: &Path) -> Result<A8Session, ToolLaunchError> {
        let boot = self.boot()?;
        if self.state_in.is_some() && !self.boot_keys.is_empty() {
            return Err(invalid("boot-keys", "a cold boot without a state"));
        }
        if self.cartridge.is_none() && self.cart_type.is_some() {
            return Err(invalid("cart-type", "a cartridge with this option"));
        }
        let bytes = self
            .cartridge
            .as_deref()
            .map(|path| read_cartridge(base, path))
            .transpose()?;
        let cartridge = bytes.as_deref().map(|image| Cartridge {
            image,
            type_id: self.cart_type,
            catalog: &[],
        });
        let mut session = self.firmware(boot, cartridge, base)?;
        if let Some(path) = self.state_in.as_deref() {
            session
                .load_bytes(StateContext::File, &file(base, path)?)
                .map_err(ToolLaunchError::State)?;
        } else {
            let keys = self
                .boot_keys
                .iter()
                .map(|key| {
                    let key = Console::parse(key)
                        .ok_or_else(|| invalid("boot-keys", "start, select or option"))?;
                    Ok(crate::input::a8::event(
                        None,
                        a8::Input::Console {
                            key: key.into(),
                            pressed: true,
                        },
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?;
            session
                .push_events(&keys)
                .map_err(|error| ToolLaunchError::Input { frame: 0, error })?;
        }
        let patches = self
            .ram_cheats
            .iter()
            .map(|code| (Kind::Ram, code))
            .chain(self.rom_cheats.iter().map(|code| (Kind::Rom, code)))
            .map(|(kind, code)| top_cheats::decode(top_cheats::System::AtariXegs, kind, code))
            .collect::<Result<Vec<_>, _>>()
            .map_err(ToolLaunchError::Patches)?;
        if !patches.is_empty() {
            session
                .set_patches(Patches::from_patches(patches))
                .map_err(ToolLaunchError::PatchTarget)?;
        }
        if let Some(path) = self.cartridge.as_deref() {
            super::Sidecars::discover(&base.join(path)).install(&mut session);
        }
        Ok(session)
    }

    fn firmware(
        &self,
        boot: A8Boot,
        cartridge: Option<Cartridge<'_>>,
        base: &Path,
    ) -> Result<A8Session, ToolLaunchError> {
        let instance = NonZeroU64::MIN;
        let launch = ToolLaunchError::Launch;
        let folder = self
            .bios_dir
            .as_ref()
            .map(|path| {
                let path = base.join(path);
                let slots = [
                    Slot::A8XegsCombined,
                    Slot::A8XegsOs,
                    Slot::A8Basic,
                    Slot::A8XegsGame,
                ];
                Folder::scan_for(&path, &slots)
                    .map_err(|error| ToolLaunchError::File { path, error })
            })
            .transpose()?
            .unwrap_or_default();
        if let Some(path) = self.testboot.as_deref() {
            if self.bios.is_some() || self.bios_dir.is_some() {
                return Err(invalid(
                    "testboot",
                    "a synthetic OS without bios or bios-dir",
                ));
            }
            let os = file(base, path)?;
            let basic = self
                .basic
                .as_deref()
                .map(|path| file(base, path))
                .transpose()?;
            let game = self
                .game
                .as_deref()
                .map(|path| file(base, path))
                .transpose()?;
            return boot_resolved(
                boot,
                top_content::firmware::a8::MappedFirmware {
                    os: &os,
                    basic: basic.as_deref(),
                    built_in_game: game.as_deref(),
                },
                A8FirmwareOrigin::Test,
                cartridge,
                instance,
            )
            .map_err(launch);
        }
        if self.bios.is_none() && self.basic.is_none() && self.game.is_none() {
            return boot_session(
                boot,
                &folder,
                FirmwareHashes::default(),
                cartridge,
                instance,
            )
            .map_err(launch);
        }
        let os = self.bios.as_deref().map_or_else(
            || {
                read_firmware(
                    &folder,
                    Role::Os,
                    &[Slot::A8XegsCombined, Slot::A8XegsOs],
                    None,
                )
                .map_err(launch)
            },
            |path| file(base, path).map(Some),
        )?;
        let combined = os
            .as_ref()
            .is_some_and(|image| image.len() as u64 == Slot::A8XegsCombined.size());
        let optional = |path: Option<&Path>, role, slot| {
            path.map_or_else(
                || {
                    if combined {
                        Ok(None)
                    } else {
                        read_firmware(&folder, role, &[slot], None).map_err(launch)
                    }
                },
                |path| file(base, path).map(Some),
            )
        };
        let basic = optional(self.basic.as_deref(), Role::Basic, Slot::A8Basic)?;
        let game = optional(self.game.as_deref(), Role::BuiltInGame, Slot::A8XegsGame)?;
        boot_with_firmware(
            boot,
            Images {
                os: os.as_deref(),
                basic: basic.as_deref(),
                built_in_game: game.as_deref(),
            },
            cartridge,
            instance,
        )
        .map_err(launch)
    }

    /// Run the requested initial fields and optionally write a state file.
    ///
    /// # Errors
    /// Reports invalid scripts, refused execution and state I/O failures.
    pub fn run(
        &self,
        session: &mut A8Session,
        base: &Path,
        emit: impl FnMut(FrameDigest),
    ) -> Result<(), ToolLaunchError> {
        let script = self
            .input_script
            .as_deref()
            .map(|path| file(base, path))
            .transpose()?;
        run_fields(session, self.frames, script.as_deref(), emit)?;
        if let Some(path) = self.state_out.as_deref() {
            let path = base.join(path);
            let bytes = session
                .save_bytes(StateContext::File)
                .map_err(ToolLaunchError::State)?;
            crate::atomic_replace(&path, &bytes)
                .map_err(|error| ToolLaunchError::File { path, error })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Console {
    Start,
    Select,
    Option,
}

impl Console {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(Self::Start),
            "select" => Some(Self::Select),
            "option" => Some(Self::Option),
            _ => None,
        }
    }
}

impl From<Console> for a8::ConsoleKey {
    fn from(value: Console) -> Self {
        match value {
            Console::Start => Self::Start,
            Console::Select => Self::Select,
            Console::Option => Self::Option,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Device {
    Empty,
    Joystick,
    Paddles,
    #[serde(rename = "lightgun")]
    LightGun,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Event {
    Attach {
        port: u8,
        device: Device,
    },
    Console {
        key: Console,
        pressed: bool,
    },
    Joystick {
        port: u8,
        #[serde(default)]
        up: bool,
        #[serde(default)]
        down: bool,
        #[serde(default)]
        left: bool,
        #[serde(default)]
        right: bool,
        #[serde(default)]
        trigger: bool,
    },
    Paddles {
        port: u8,
        positions: [u8; 2],
        buttons: [bool; 2],
    },
    /// Without an aim the gun points away from the screen.
    #[serde(rename = "lightgun")]
    LightGun {
        port: u8,
        #[serde(default)]
        aim: Option<[u8; 2]>,
        #[serde(default)]
        trigger: bool,
    },
    Reset,
    Power,
}

#[derive(Deserialize)]
struct Report {
    frame: u32,
    #[serde(default)]
    tick: u64,
    #[serde(flatten)]
    input: Event,
}

impl Report {
    fn event(self, cut: Time) -> Result<HostEvent, ToolLaunchError> {
        let edge = cut
            .edge
            .checked_add(self.tick)
            .ok_or_else(|| invalid("input tick", "an offset that fits the XEGS clock"))?;
        let at = Some(Time::md(edge));
        let input = match self.input {
            Event::Attach { port, device } => a8::Input::Attach {
                port,
                device: match device {
                    Device::Empty => a8::Controller::Empty,
                    Device::Joystick => a8::Controller::Joystick,
                    Device::Paddles => a8::Controller::Paddles,
                    Device::LightGun => a8::Controller::LightGun,
                },
            },
            Event::Console { key, pressed } => a8::Input::Console {
                key: key.into(),
                pressed,
            },
            Event::Joystick {
                port,
                up,
                down,
                left,
                right,
                trigger,
            } => a8::Input::Joystick(a8::JoystickInput {
                port,
                up,
                down,
                left,
                right,
                trigger,
            }),
            Event::Paddles {
                port,
                positions,
                buttons,
            } => a8::Input::Paddles(a8::PaddleInput {
                port,
                positions,
                buttons,
            }),
            Event::LightGun { port, aim, trigger } => {
                let [x, y] = aim.unwrap_or_default();
                a8::Input::LightGun(a8::LightGunInput {
                    port,
                    x,
                    y,
                    offscreen: aim.is_none(),
                    trigger,
                })
            }
            Event::Reset => {
                return Ok(HostEvent {
                    at,
                    kind: HostEventKind::Reset(ResetKind::Soft),
                });
            }
            Event::Power => {
                return Ok(HostEvent {
                    at,
                    kind: HostEventKind::Reset(ResetKind::PowerOn),
                });
            }
        };
        Ok(crate::input::a8::event(at, input))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameDigest {
    pub frame: u32,
    pub cut: u64,
    pub state: u64,
    pub vid2: u64,
    pub aud1: u64,
}

impl Serialize for FrameDigest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("FrameDigest", 5)?;
        fields.serialize_field("frame", &self.frame)?;
        fields.serialize_field("cut", &self.cut)?;
        fields.serialize_field("state", &format_args!("{:016x}", self.state))?;
        fields.serialize_field("vid2", &format_args!("{:016x}", self.vid2))?;
        fields.serialize_field("aud1", &format_args!("{:016x}", self.aud1))?;
        fields.end()
    }
}

impl std::fmt::Display for FrameDigest {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "a8 frame={} cut={} state={:016x} vid2={:016x} aud1={:016x}",
            self.frame, self.cut, self.state, self.vid2, self.aud1
        )
    }
}

/// Run fields with a JSON array of frame-relative input reports. Port indices
/// in reports are zero-based. Power is a standalone report at offset zero.
///
/// # Errors
/// Reports invalid scripts, refused input, early stops and missing digests.
pub fn run_fields(
    session: &mut A8Session,
    frames: u32,
    script: Option<&[u8]>,
    mut emit: impl FnMut(FrameDigest),
) -> Result<(), ToolLaunchError> {
    let mut reports: Vec<Report> = script
        .map(serde_json::from_slice)
        .transpose()
        .map_err(ToolLaunchError::Script)?
        .unwrap_or_default();
    if reports.iter().any(|report| report.frame >= frames) {
        return Err(invalid("input frame", "a zero-based frame within this run"));
    }
    reports.sort_by_key(|report| report.frame);
    let mut reports = reports.into_iter().peekable();
    for frame in 0..frames {
        let mut events = Vec::new();
        while reports.peek().is_some_and(|report| report.frame == frame) {
            if let Some(report) = reports.next() {
                events.push(report.event(session.cut())?);
            }
        }
        if !events.is_empty() {
            session
                .push_events(&events)
                .map_err(|error| ToolLaunchError::Input { frame, error })?;
        }
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        let control = RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        if let RunOutcome::Stopped(reason) = session
            .run_unpaced_frame(control, &mut output)
            .map_err(ToolLaunchError::Pace)?
        {
            return Err(ToolLaunchError::Stopped {
                frame,
                tick: reason.cut.edge,
            });
        }
        let digest = session
            .digests()
            .ok_or(ToolLaunchError::MissingDigests { frame })?;
        emit(FrameDigest {
            frame,
            cut: session.cut().edge,
            state: session.state_hash().map_err(ToolLaunchError::State)?,
            vid2: digest.vid2,
            aud1: digest.aud1,
        });
    }
    Ok(())
}

struct Sink;

impl AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}

/// Parse the common XEGS command line after the family selector.
///
/// # Errors
/// Reports missing positional arguments and invalid option values.
#[allow(clippy::too_many_lines)] // One dispatch table for the two CLI entry points.
pub fn parse_cli(mut args: impl Iterator<Item = OsString>) -> Result<Options, ToolLaunchError> {
    let cart = args
        .next()
        .ok_or_else(|| invalid("cartridge", "a file or -"))?;
    let frames = args
        .next()
        .and_then(|value| value.to_str()?.parse().ok())
        .filter(|&count| count > 0)
        .ok_or_else(|| invalid("frames", "a positive frame count"))?;
    let mut options = Options {
        cartridge: (cart != "-").then(|| PathBuf::from(cart)),
        frames,
        ..Options::default()
    };
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| invalid("option", "a value after each flag"))?;
        let word = || {
            value
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid("option", "a UTF-8 value"))
        };
        match flag.to_str() {
            Some("--cart-type") => {
                options.cart_type = Some(
                    word()?
                        .parse()
                        .map_err(|_| invalid("cart-type", "a decimal CART type ID"))?,
                );
            }
            Some("--bios") => options.bios = Some(value.into()),
            Some("--bios-dir") => options.bios_dir = Some(value.into()),
            Some("--basic") => options.basic = Some(value.into()),
            Some("--game") => options.game = Some(value.into()),
            Some("--testboot") => options.testboot = Some(value.into()),
            Some("--video") => options.video = Some(word()?),
            Some("--port1") => options.port1 = Some(word()?),
            Some("--port2") => options.port2 = Some(word()?),
            Some("--boot") => options.boot = Some(word()?),
            Some("--boot-key") => options.boot_keys.push(word()?),
            Some("--seed") => options.seed = Some(word()?),
            Some("--input-script") => options.input_script = Some(value.into()),
            Some("--state-in") => options.state_in = Some(value.into()),
            Some("--state-out") => options.state_out = Some(value.into()),
            Some("--ram-cheat") => options.ram_cheats.push(word()?),
            Some("--rom-cheat") => options.rom_cheats.push(word()?),
            _ => return Err(invalid("option", "a documented Atari XEGS flag")),
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::AtariResolveError;
    use top_core::cartridge::a8::{ResolveError, Scheme};

    #[test]
    fn xegs_boot_and_restore_fit_a_two_mib_test_thread() {
        // Pin the ordinary Rust worker stack even when the runner uses a
        // larger main thread. Exercise the unoptimized launch and load paths.
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                for scheme in [None, Some(Scheme::Standard8), Some(Scheme::Xegs32)] {
                    boot_and_restore(scheme);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    fn boot_and_restore(scheme: Option<Scheme>) {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut os = vec![0xea; 0x4000];
        let reset = [
            0x78, 0xad, 0x13, 0xd0, 0x85, 0x80, // SEI, remember TRIG3 (RD5).
            0xa9, 0x40, 0x8d, 0x01, 0xd3, // DDRB drives only PB6 low, mapping the game.
            0x4c, 0x00, 0xa0, // Execute whichever ROM answers.
        ];
        os[0x1800..][..reset.len()].copy_from_slice(&reset);
        os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
        fs::write(base.join("os.bin"), os).unwrap();
        let entry = |marker| {
            let mut rom = vec![0xea; 0x2000];
            rom[..7].copy_from_slice(&[0xa9, marker, 0x85, 0x81, 0x4c, 0x04, 0xa0]);
            rom
        };
        fs::write(base.join("game.bin"), entry(0x10)).unwrap();
        let mut options = Options {
            testboot: Some("os.bin".into()),
            game: Some("game.bin".into()),
            frames: 1,
            ..Options::default()
        };
        let expected = if let Some(cart) = scheme {
            let (image, marker) = if cart == Scheme::Xegs32 {
                let mut rom = vec![0; 0x8000];
                rom[0x4000] = 0x32;
                let code = [
                    0xa9, 0x02, 0x8d, 0x00, 0xd5, // Select bank 2 from the fixed bank.
                    0xad, 0x00, 0x80, 0x85, 0x81, // Copy its first byte to RAM.
                    0x4c, 0x0a, 0xa0,
                ];
                rom[0x6000..][..code.len()].copy_from_slice(&code);
                (rom, 0x32)
            } else {
                (entry(0x20), 0x20)
            };
            fs::write(base.join("cart.rom"), image).unwrap();
            options.cartridge = Some("cart.rom".into());
            options.cart_type = Some(cart.cart_type());
            [1, marker]
        } else {
            options.boot = Some("game".into());
            [0, 0x10]
        };

        let mut session = options.start(base).unwrap();
        options.run(&mut session, base, |_| {}).unwrap();
        let board = session.machine().machine();
        let read = |address| board.peek(session.cut().edge, address).value;
        assert_eq!([read(0x80), read(0x81)], expected, "{scheme:?}");
        let state = session.save_bytes(StateContext::File).unwrap();
        fs::write(base.join("field.state"), state).unwrap();
        options.state_in = Some("field.state".into());
        let mut restored = options.start(base).unwrap();
        let next = |machine: &mut A8Session| {
            let mut field = None;
            options
                .run(machine, base, |digest| field = Some(digest))
                .unwrap();
            field.unwrap()
        };
        assert_eq!(next(&mut session), next(&mut restored), "{scheme:?}");
    }

    #[test]
    fn file_launch_refuses_invalid_ports_and_firmware_with_typed_reasons() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut options = Options {
            port2: Some("trackball".into()),
            ..Options::default()
        };
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::InvalidPort { port: 2, .. })
        ));
        options.port2 = Some("paddles".into());
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::Launch(LaunchError::Firmware(
                super::super::FirmwareError::MissingFirmware { role: Role::Os }
            )))
        ));
        fs::write(base.join("os.bin"), [0; 31]).unwrap();
        options.bios = Some("os.bin".into());
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::Launch(LaunchError::Firmware(
                super::super::FirmwareError::WrongFirmwareSize {
                    role: Role::Os,
                    bytes: 31,
                    ..
                }
            )))
        ));
    }

    #[test]
    fn file_launch_delivers_boot_keys_and_fits_both_ports() {
        use top_host_api::PortSet;

        const ENTRY: u16 = 0xd800;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let [lo, hi] = ENTRY.to_le_bytes();
        let code = [0x78, 0xad, 0x1f, 0xd0, 0x85, 0x80, 0x4c, lo, hi];
        let mut os = vec![0xea; 0x4000];
        os[0x1800..][..code.len()].copy_from_slice(&code);
        os[0x3ffc..0x3ffe].copy_from_slice(&ENTRY.to_le_bytes());
        fs::write(base.join("os.bin"), os).unwrap();
        let mut options = Options {
            testboot: Some("os.bin".into()),
            port1: Some("paddles".into()),
            port2: Some("joystick".into()),
            video: Some("pal".into()),
            seed: Some("15".into()),
            frames: 1,
            ..Options::default()
        };
        let mut released = options.start(base).unwrap();
        options.boot_keys.push("start".into());
        let mut pressed = options.start(base).unwrap();
        assert_eq!(pressed.device(0), Some(2));
        assert_eq!(pressed.device(1), Some(1));
        assert_eq!(pressed.boot_identity().video, VideoStandard::Pal);
        assert_eq!(pressed.boot_identity().seed, A8Seed::User(15));
        options.run(&mut released, base, |_| {}).unwrap();
        options.run(&mut pressed, base, |_| {}).unwrap();
        let start = |session: &A8Session| {
            session
                .machine()
                .machine()
                .peek(session.cut().edge, 0x80)
                .value
                & 1
        };
        assert_eq!(start(&released), 1);
        assert_eq!(start(&pressed), 0);

        // A state is not a cold boot, so held keys are refused, not dropped.
        fs::write(
            base.join("field.state"),
            pressed.save_bytes(StateContext::File).unwrap(),
        )
        .unwrap();
        options.state_in = Some("field.state".into());
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::InvalidOption {
                option: "boot-keys",
                ..
            })
        ));
        options.boot_keys.clear();
        assert_eq!(start(&options.start(base).unwrap()), 0);
    }

    #[test]
    fn xegs_zip_passes_the_member_to_the_same_cartridge_resolver() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut options = Options {
            cartridge: Some("game.zip".into()),
            cart_type: Some(1),
            testboot: Some("os.bin".into()),
            ..Options::default()
        };
        fs::write(base.join("os.bin"), [0xea; 0x4000]).unwrap();
        let image = vec![0x5a; 8192];
        let zip =
            top_content::jag_host::encode(&[("folder/game.rom".into(), image.clone())]).unwrap();
        fs::write(base.join("game.zip"), zip).unwrap();
        let zipped = options.start(base).unwrap().boot_identity().cartridge;
        fs::write(base.join("game.rom"), image).unwrap();
        options.cartridge = Some("game.rom".into());
        assert!(zipped.is_some());
        assert_eq!(
            zipped,
            options.start(base).unwrap().boot_identity().cartridge
        );
    }

    #[test]
    fn file_launch_distinguishes_unknown_ambiguous_and_foreign_cartridges() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut options = Options {
            cartridge: Some("test.car".into()),
            testboot: Some("os.bin".into()),
            ..Options::default()
        };
        fs::write(base.join("os.bin"), [0xea; 0x4000]).unwrap();
        let cart = base.join("test.car");
        fs::write(&cart, [0; 73]).unwrap();
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::Launch(LaunchError::Cartridge(
                AtariResolveError::Xegs(ResolveError::InvalidPayloadSize {
                    payload_len: 73,
                    ..
                })
            )))
        ));
        fs::write(&cart, [0; 0x4000]).unwrap();
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::Launch(LaunchError::Cartridge(
                AtariResolveError::Xegs(
                    ResolveError::AmbiguousScheme { .. } | ResolveError::AmbiguousFamily { .. }
                )
            )))
        ));
        options.cart_type = Some(2);
        assert!(options.start(base).is_ok());

        let mut foreign = [0; 16 + 0x2000];
        foreign[..4].copy_from_slice(b"CART");
        foreign[4..8].copy_from_slice(&19_u32.to_be_bytes());
        fs::write(&cart, foreign).unwrap();
        options.cart_type = Some(1);
        assert!(matches!(
            options.start(base),
            Err(ToolLaunchError::Launch(LaunchError::WrongCartridgeFamily))
        ));
    }
}
