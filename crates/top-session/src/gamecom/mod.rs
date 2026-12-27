// SPDX-License-Identifier: MPL-2.0
//! Host session of the Tiger Game.com and the Pocket Pro (ADR-0052).
//!
//! # Behaviour
//!
//! 1. **Frames.** The panel has no fixed rate: the program sets the LCD
//!    timing. The session cuts time every [`GAMECOM_FIELD_TICKS`] ticks from
//!    power-on, which is one picture at the values software is known to
//!    write (U-4430). A frame shows the last picture that was complete at
//!    its cut, so a picture is never torn and at most one frame late.
//! 2. **Panel without a drive.** In a frame in which no column was driven,
//!    as with the main oscillator off, the panel shows its lightest level.
//!    Columns that a short picture leaves out do too (`inferred`). The
//!    warm-up is not such a frame: the display is off then, and the machine
//!    drives the darkest level.
//! 3. **Sound.** Each 48 kHz sample is the mean of the output over its own
//!    interval. A first-order high-pass filter at about 7.5 Hz takes away
//!    the constant part, as the coupling of a speaker does (`inferred`). A
//!    frame has 575 samples. After a state load the filter starts again.
//! 4. **Input.** The host's pad drives the keys and its absolute pointer
//!    the stylus: an event of port 0 in picture pixels, where button bit 0
//!    is contact. The machine finds the touch zone. Input counts from the
//!    cut at which it arrives.
//! 5. **Unknown instruction.** The run stops with the evidence (U-4422),
//!    and stops again on every further run until a reset.
//! 6. **Firmware.** [`GamecomFirmware`] accepts the two images by length and
//!    SHA-1 and names the ones that are missing. There is no replacement.
//! 7. **Console memory.** The extended RAM is a declared save medium of the
//!    console (`saves.rs`, U-4451).
//!
//! # Not here yet
//!
//! A debugger, cheats, run-ahead and an integrity claim.

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{fmt, num::NonZeroU64};

use sha1::{Digest, Sha1};
pub use top_core::gamecom::{Cartridge, CartridgeError, EXTENDED_RAM_LEN, Firmware, Model};
use top_core::{
    Slot, System,
    gamecom::{
        FIRMWARE, FirmwareRole, Gamecom, GamecomExt, GamecomTimebase, Inputs, Machine, Media,
        NOMINAL_FIELD_TICKS, Pointer, PowerOnError, SCREEN_HEIGHT, SCREEN_WIDTH, TICKS_PER_SECOND,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceControls, DeviceFault, DeviceInput,
    DevicePath, Diagnostic, EnhancementClass, EventError, ExecutionPhase, FrameOutputs, FrameRef,
    GunGeometry, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue, PcmBatch, PortDevice, PortSet,
    Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, SourceId, StateContext,
    StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
    controls::admit_device,
};

use crate::{PauseHandle, md::NoMemory, save_set::SaveSet, system::stopped};

pub use saves::EXTENDED_RAM;

pub mod devices;
mod movie;
mod present;
mod saves;
mod state;
#[cfg(test)]
mod tests;

pub use movie::GamecomMovie;
pub use present::GamecomPalette;

/// Ticks between two frame cuts (note 1).
pub const GAMECOM_FIELD_TICKS: u64 = NOMINAL_FIELD_TICKS;
/// The console model. It takes effect at the next launch.
pub const GAMECOM_MODEL_KEY: &str = "gamecom_model";
/// The colours of the panel's levels.
pub const GAMECOM_PALETTE_KEY: &str = "gamecom_palette";

const HZ: NonZeroU64 = NonZeroU64::new(TICKS_PER_SECOND).unwrap();
const WIDTH: u32 = SCREEN_WIDTH as u32;
const HEIGHT: u32 = SCREEN_HEIGHT as u32;
const FPS: Ratio = ratio(TICKS_PER_SECOND, GAMECOM_FIELD_TICKS);
const PCM_RATE: Ratio = ratio(48_000, 1);
/// The one device of port 0.
pub const GAMECOM_CONSOLE: u32 = 1;

const CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    let (mut divisor, mut rest) = (numerator, denominator);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    Ratio {
        numerator: numerator / divisor,
        denominator: NonZeroU64::new(denominator / divisor).unwrap(),
    }
}

/// The two firmware images, checked against their digests (note 6).
#[derive(Clone, Debug)]
pub struct GamecomFirmware {
    internal: Box<[u8]>,
    system: Box<[u8]>,
}

impl GamecomFirmware {
    /// Finds both images among `images`, in any order. Other images are
    /// ignored.
    ///
    /// # Errors
    /// [`GamecomBootError::MissingFirmware`] lists the images that are not
    /// there.
    pub fn find(images: impl IntoIterator<Item = Box<[u8]>>) -> Result<Self, GamecomBootError> {
        let mut found = [None, None];
        for image in images {
            let sha1 = alloc::format!("{:x}", Sha1::digest(&image));
            match Firmware::identify(image.len(), &sha1).map(|known| known.role) {
                Some(FirmwareRole::Internal) => found[0] = Some(image),
                Some(FirmwareRole::External) => found[1] = Some(image),
                None => {}
            }
        }
        match found {
            [Some(internal), Some(system)] => Ok(Self { internal, system }),
            found => Err(GamecomBootError::MissingFirmware(
                FIRMWARE
                    .into_iter()
                    .filter(|image| match image.role {
                        FirmwareRole::Internal => found[0].is_none(),
                        FirmwareRole::External => found[1].is_none(),
                    })
                    .collect(),
            )),
        }
    }
}

impl GamecomFirmware {
    /// The firmware with the cartridge of each slot, for a start.
    ///
    /// # Errors
    /// Refuses a cartridge image that no slot takes.
    pub fn media(self, cartridges: [Option<Box<[u8]>>; 2]) -> Result<Media, GamecomBootError> {
        let insert = |image: Option<Box<[u8]>>| {
            image
                .map(Cartridge::new)
                .transpose()
                .map_err(GamecomBootError::Cartridge)
        };
        let [first, second] = cartridges;
        Ok(Media {
            internal_rom: self.internal,
            system_rom: self.system,
            cartridges: [insert(first)?, insert(second)?],
        })
    }
}

/// A launch refused before a session exists.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GamecomBootError {
    /// These images are needed and were not found.
    MissingFirmware(Vec<Firmware>),
    Cartridge(CartridgeError),
    Machine(PowerOnError),
}

impl fmt::Display for GamecomBootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware(images) => {
                f.write_str("The Game.com needs firmware that was not found:")?;
                for (index, image) in images.iter().enumerate() {
                    let name = match image.role {
                        FirmwareRole::Internal => "internal ROM",
                        FirmwareRole::External => "system ROM",
                    };
                    let separator = if index == 0 { "" } else { ";" };
                    write!(
                        f,
                        "{separator} {name}, {} bytes, SHA-1 {}",
                        image.len, image.sha1
                    )?;
                }
                f.write_str(".")
            }
            Self::Cartridge(CartridgeError::Empty) => f.write_str("The cartridge image is empty."),
            Self::Cartridge(CartridgeError::TooLarge(len)) => write!(
                f,
                "The cartridge image has {len} bytes. The slot addresses 2,097,152."
            ),
            Self::Cartridge(CartridgeError::NotPowerOfTwo(len)) => write!(
                f,
                "The cartridge image has {len} bytes, which is not the size of a known cartridge."
            ),
            Self::Machine(error) => write!(f, "The Game.com could not start: {error:?}."),
        }
    }
}

impl core::error::Error for GamecomBootError {}

/// One recorded change of input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Input {
    Keys(u16),
    Pointer(Pointer),
    Reset,
}

/// A running Game.com.
pub struct GamecomSession {
    system: System<Gamecom>,
    recovery: Slot<Machine>,
    video: present::Picture,
    audio: present::Audio,
    info: CoreInfo,
    options: Vec<OptionDef>,
    ports: [PortDevice; 1],
    pause: PauseHandle,
    saves: SaveSet,
    history: Option<state::Timeline>,
    recording: Option<GamecomMovie>,
    playback: Option<movie::Playback>,
}

impl GamecomSession {
    /// Switches a console on, with the cartridge of each slot. A slot may be
    /// empty.
    ///
    /// # Errors
    /// Refuses a cartridge image that no slot takes, and a second cartridge
    /// for a model with one slot.
    pub fn boot(
        model: Model,
        firmware: GamecomFirmware,
        cartridges: [Option<Box<[u8]>>; 2],
        palette: GamecomPalette,
        instance: NonZeroU64,
    ) -> Result<Self, GamecomBootError> {
        Self::boot_media(model, firmware.media(cartridges)?, palette, instance)
    }

    /// Switches a console on with images that the caller answers for, such
    /// as programs made for a test. No digest is checked.
    ///
    /// # Errors
    /// Refuses media the console cannot take.
    pub fn boot_media(
        model: Model,
        media: Media,
        palette: GamecomPalette,
        instance: NonZeroU64,
    ) -> Result<Self, GamecomBootError> {
        Self::boot_kept(model, media, None, palette, instance)
    }

    /// Switches on a console that has kept these contents of its extended RAM.
    ///
    /// # Errors
    /// Those of [`Self::boot_media`], and contents of a wrong length.
    pub fn boot_kept(
        model: Model,
        media: Media,
        extended_ram: Option<&[u8]>,
        palette: GamecomPalette,
        instance: NonZeroU64,
    ) -> Result<Self, GamecomBootError> {
        let system = Gamecom::power_on_kept(model, media, extended_ram, instance)
            .map_err(GamecomBootError::Machine)?;
        Ok(Self {
            saves: saves::set(system.machine()),
            recovery: system.slot(),
            system,
            video: present::Picture::new(palette),
            audio: present::Audio::new(),
            info: CoreInfo {
                name: "TopEmu Tiger Game.com".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Tiger Game.com".into()],
                content_types: vec!["tgc".into(), "bin".into()],
            },
            options: gamecom_option_schema(),
            ports: [PortDevice {
                id: GAMECOM_CONSOLE,
                label: "Game.com keys and touch screen".into(),
            }],
            pause: PauseHandle::default(),
            history: None,
            recording: None,
            playback: None,
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        HZ
    }

    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    #[must_use]
    pub fn model(&self) -> Model {
        self.system.machine().model()
    }

    /// The picture at the current cut, also after a rewind.
    #[must_use]
    pub fn retained_picture(&self) -> FrameRef<'_> {
        self.video.frame()
    }

    /// The panel fills the picture and its pixels are the pointer's.
    #[must_use]
    pub const fn gun_geometry() -> GunGeometry {
        GunGeometry {
            source: [WIDTH, HEIGHT],
            active: [0, 0, WIDTH, HEIGHT],
            beam: [SCREEN_WIDTH, SCREEN_HEIGHT],
        }
    }

    fn inputs(&self) -> Inputs {
        self.system.machine().board().memory.inputs
    }

    /// Applies an input at the cut and records it when it changes anything.
    fn apply(&mut self, input: Input) -> Result<(), EventError> {
        let held = self.inputs();
        let done = match input {
            Input::Keys(keys) if keys == held.keys => return Ok(()),
            Input::Pointer(pointer) if pointer == held.pointer => return Ok(()),
            Input::Keys(keys) => self.system.gamecom_set_inputs(Inputs { keys, ..held }),
            Input::Pointer(pointer) => self.system.gamecom_set_inputs(Inputs { pointer, ..held }),
            Input::Reset => self.system.gamecom_reset(),
        };
        done.map_err(|_| EventError::Refused)?;
        let cut = self.cut();
        if let Some(movie) = &mut self.recording {
            movie.events.push((cut, input));
        }
        Ok(())
    }

    /// Runs to the next cut of the grid (note 1).
    fn advance(&mut self) -> Result<(), StopReason> {
        let from = self.cut();
        let mut ticks = GAMECOM_FIELD_TICKS - from.edge % GAMECOM_FIELD_TICKS;
        if let Some(playback) = &mut self.playback {
            let due = playback.due(from);
            ticks = ticks.min(playback.movie.end().edge.saturating_sub(from.edge));
            for input in due {
                self.apply(input).map_err(|_| stopped(from, from))?;
            }
        }
        let target = GamecomTimebase
            .checked_deadline(from, ticks)
            .ok_or_else(|| stopped(from, from))?;
        if target == from {
            return Err(stopped(from, from));
        }
        self.video.begin();
        self.audio.begin(target.edge);
        let mut output = present::Output {
            video: &mut self.video,
            audio: &mut self.audio,
        };
        let outcome = self.system.run_gamecom_with_output(
            &mut top_core::Play,
            target,
            &mut self.recovery,
            &mut output,
        );
        let cut = self.cut();
        self.audio.finish(cut.edge);
        match outcome {
            top_core::RunOutcome::Reached(_) => {
                self.video.finish();
                Ok(())
            }
            top_core::RunOutcome::UnknownHardware { cut, evidence } => Err(StopReason {
                device_errors: vec![DeviceFault {
                    source: SourceId(0),
                    code: 0,
                    diagnostics: vec![Diagnostic::Evidence(evidence)],
                }],
                ..stopped(cut, target)
            }),
            _ => Err(stopped(cut, target)),
        }
    }
}

fn keys(buttons: u16) -> u16 {
    devices::KEYS
        .iter()
        .filter(|(bit, _)| buttons & (1 << bit) != 0)
        .fold(0, |keys, (_, key)| keys | key.mask())
}

/// The keys of the actions of a `Device` event, which have the bits of the pad.
fn action_keys(actions: u32) -> u16 {
    keys(u16::try_from(actions & 0xffff).unwrap_or_default())
}

impl CoreSession for GamecomSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &CAPS
    }
    fn av_info(&self) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect: present::ASPECT,
            fps: FPS,
            sample_rate: PCM_RATE,
        }
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain || at.edge > cut.edge => {
                return Err(EventError::Unsupported);
            }
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            _ => {}
        }
        let input = match event.kind {
            HostEventKind::Option { key, value } if key == GAMECOM_PALETTE_KEY => {
                let palette = GamecomPalette::from_key(&value).ok_or(EventError::Unsupported)?;
                self.video.set_palette(palette);
                return Ok(());
            }
            HostEventKind::Pad { port: 0, buttons } => Input::Keys(keys(buttons)),
            HostEventKind::Device { path, input } => {
                admit_device(&*self, cut, event.at, path, &input)?;
                Input::Keys(action_keys(input.actions))
            }
            HostEventKind::Gun {
                port: 0,
                secondary: false,
                input,
            } => Input::Pointer(Pointer {
                x: input.x,
                y: input.y,
                offscreen: input.offscreen,
                buttons: input.buttons,
            }),
            HostEventKind::Reset(ResetKind::Soft) => Input::Reset,
            _ => return Err(EventError::Unsupported),
        };
        if self.playback.is_some() {
            return Err(EventError::Refused);
        }
        self.apply(input)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let cut = self.cut();
        let retained = ctl.phase == ExecutionPhase::Retained;
        if (retained && self.pause.take_debug_pause()) || (!retained && self.recording.is_some()) {
            return RunOutcome::Stopped(stopped(cut, cut));
        }
        let result = self.advance();
        let pcm = &self.audio.frames;
        if ctl.audio && !pcm.is_empty() {
            out.audio.push(PcmBatch {
                first: self.audio.first,
                rate: PCM_RATE,
                frames: pcm,
            });
        }
        // Consume even a muted or partial batch. A retry at the horizon
        // or the end of a movie can stop before the next Audio::begin.
        self.audio.frames.clear();
        if ctl.phase != ExecutionPhase::Speculative {
            self.confirm_extended_ram();
        }
        if let Err(stop) = result {
            return RunOutcome::Stopped(stop);
        }
        let pause = retained && self.pause.take_field_pause();
        let cut = self.cut();
        if ctl.video {
            out.video = VideoOut::Software(self.video.frame());
        }
        if pause {
            // The player's pause keeps the frame it finished.
            return RunOutcome::Stopped(StopReason {
                field_finalized: true,
                ..stopped(cut, cut)
            });
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport {
            options: [GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY]
                .into_iter()
                .filter_map(|key| Some((key.into(), self.value(key)?.into())))
                .collect(),
            enhancements: vec![EnhancementClass::FinalPresentation],
            ..IntegrityReport::default()
        }
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

/// The options of this console, with labels in English.
#[must_use]
pub fn gamecom_option_schema() -> Vec<OptionDef> {
    let option = |key: &str, label: &str, values: &[(&str, &str)], on_load, class| OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: None,
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: on_load,
        enhancement: Some(class),
    };
    vec![
        option(
            GAMECOM_MODEL_KEY,
            "Console",
            &[
                ("original", "Game.com"),
                ("pocket_pro", "Game.com Pocket Pro"),
            ],
            true,
            EnhancementClass::Configuration,
        ),
        option(
            GAMECOM_PALETTE_KEY,
            "Screen colors",
            &[("lcd", "Like the real screen"), ("grey", "Gray")],
            false,
            EnhancementClass::FinalPresentation,
        ),
    ]
}

impl OptionSet for GamecomSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        match key {
            GAMECOM_MODEL_KEY => Some(match self.model() {
                Model::Original => "original",
                Model::PocketPro => "pocket_pro",
            }),
            GAMECOM_PALETTE_KEY => Some(self.video.palette().key()),
            _ => None,
        }
    }
}

impl PortSet for GamecomSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.ports } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(GAMECOM_CONSOLE)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port == 0 && device == GAMECOM_CONSOLE {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path == DevicePath::port(0)).then_some(&devices::CONSOLE)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let held = self.inputs();
        Some(DeviceInput {
            actions: devices::KEYS
                .iter()
                .filter(|(_, key)| held.held(*key))
                .fold(0, |actions, (bit, _)| actions | 1 << bit),
            ..DeviceInput::default()
        })
    }
}
