// SPDX-License-Identifier: MPL-2.0
//! Host session for the Bandai `WonderSwan` family (ADR-0051).
//!
//! 1. One frame step joins short fields on the guest grid (ADR-0063 §12).
//!    The last complete 224 by 144 scan wins. PCM stays on the machine grid.
//! 2. Device levels are admitted at the cut. Only a rising Sound button
//!    changes volume. Its previous level belongs to the session.
//! 3. Power cycling keeps the machine's battery media. Loading a foreign
//!    state with different save data detaches that medium (ADR-0070 T4).

use alloc::{boxed::Box, vec};
use core::{fmt, num::NonZeroU64};

pub use top_core::wswan::{Cartridge, Model};
use top_core::{
    Slot, System,
    av::ends_frame_step,
    wswan::{FIELD_TICKS, MASTER_HZ, Machine, PowerOnError, Wswan, WswanExt},
};
use top_host_api::{
    AudioSink, AvInfo, CoreInfo, CoreSession, DevicePath, EnhancementClass, EventError,
    ExecutionPhase, ExecutionReport, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionCategory, OptionDef,
    OptionSet, OptionValue, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, Time, VideoOut,
    clock::{ClockAct, ClockChoice},
    controls::{admit_device, admit_path},
    wswan::{Orientation, Panel},
};

use crate::{
    PauseHandle, md::NoMemory, save_set::SaveSet, state::positional_error, system::stopped,
};

mod debug;
#[cfg(test)]
mod debug_tests;
pub mod devices;
mod link;
mod panel;
mod present;
mod saves;
mod state;
#[cfg(test)]
mod tests;

pub use panel::{ORIENTATION_KEY, OUTPUT_KEY, orientation_option, output_option};
pub use saves::{CARTRIDGE, EEPROM, Images, SAVES, first_image};

pub const MODEL_KEY: &str = "wswan.model";
pub const CLOCK_KEY: &str = "wswan.rtc";

const WIDTH: u32 = 224;
const HEIGHT: u32 = 144;
const PCM_RATE: Ratio = ratio(48_000, 1);
const HZ: NonZeroU64 = NonZeroU64::new(MASTER_HZ as u64).unwrap();

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Stable names of the consoles, including in file names.
#[must_use]
pub const fn console(model: Model) -> &'static str {
    match model {
        Model::Aswan => "swan",
        Model::Sphinx => "color",
        Model::Sphinx2 => "crystal",
    }
}

#[must_use]
pub fn model_option() -> OptionDef {
    OptionDef {
        key: MODEL_KEY.into(),
        label: "Console".into(),
        description: "Automatic follows the cartridge color flag.".into(),
        category: None,
        values: [
            ("auto", "Automatic"),
            (console(Model::Aswan), "WonderSwan"),
            (console(Model::Sphinx), "WonderSwan Color"),
            (console(Model::Sphinx2), "SwanCrystal"),
        ]
        .map(|(key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        })
        .into(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    Cartridge,
    Save,
    Clock,
    Machine(PowerOnError),
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge => f.write_str("The cartridge needs at least one 64 KiB bank."),
            Self::Save => f.write_str("The cartridge save has the wrong size."),
            Self::Clock => f.write_str("The saved cartridge clock is invalid for this board."),
            Self::Machine(error) => write!(f, "The WonderSwan could not start ({error:?})."),
        }
    }
}

impl core::error::Error for BootError {}

pub struct WswanSession {
    system: System<Wswan>,
    recovery: Slot<Machine>,
    info: CoreInfo,
    options: [OptionDef; 3],
    orientation: Option<Orientation>,
    vertical_start: bool,
    ports: [PortDevice; 1],
    sound_down: bool,
    step_ticks: Option<u64>,
    pause: PauseHandle,
    video: present::Picture,
    saves: SaveSet,
    clock: Option<saves::Clock>,
}

impl WswanSession {
    /// Switch on at cut zero. The caller supplies one clock choice for the
    /// start. The machine receives only the resulting chip registers.
    ///
    /// # Errors
    /// Refuses incompatible images before running an instruction.
    pub fn boot(
        model: Model,
        mut cartridge: Cartridge,
        boot_rom: Option<Box<[u8]>>,
        images: Images<'_>,
        choice: ClockChoice,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        if let Some(bytes) = images.cartridge
            && !cartridge.load_battery(bytes)
        {
            return Err(BootError::Save);
        }
        let clock = match &mut cartridge.rtc.clock {
            Some(chip) => Some(saves::Clock::start(choice, images.clock, chip)?),
            None if images.clock.is_some() => return Err(BootError::Clock),
            None => None,
        };
        let mut saves = SaveSet::new();
        if clock.is_some() || !cartridge.battery().is_empty() {
            saves.add(CARTRIDGE, cartridge.battery());
        }
        let factory;
        let owner = if let Some(bytes) = images.eeprom {
            bytes
        } else {
            factory = first_image(model);
            &factory
        };
        saves.add(EEPROM, owner);
        let vertical_start = cartridge.footer().is_some_and(|footer| footer.vertical());
        let system = Wswan::power_on_kept(model, cartridge, boot_rom, Some(owner), instance)
            .map_err(BootError::Machine)?;
        saves.confirm(EEPROM, system.machine().board.eeprom.memory.bytes());
        Ok(Self {
            recovery: system.slot(),
            system,
            info: CoreInfo {
                name: "TopEmu Bandai WonderSwan".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Bandai WonderSwan".into()],
                content_types: vec!["ws".into(), "wsc".into()],
            },
            options: [model_option(), orientation_option(), output_option()],
            orientation: None,
            vertical_start,
            ports: [PortDevice {
                id: devices::KEYS_ID,
                label: "WonderSwan keys".into(),
            }],
            sound_down: false,
            step_ticks: None,
            pause: PauseHandle::default(),
            video: present::Picture::new(),
            saves,
            clock,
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
    pub fn model(&self) -> Model {
        self.system.machine().board.model
    }

    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    #[must_use]
    pub fn retained_picture(&self) -> FrameRef<'_> {
        self.video.frame()
    }

    /// Duration of the last retained frame step, including any joined fields.
    pub fn take_step_ticks(&mut self) -> Option<u64> {
        self.step_ticks.take()
    }

    /// Canonical state hash of the machine at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }

    fn advance(&mut self, audio: Option<&mut dyn AudioSink>) -> bool {
        let mut output = present::Output {
            video: &mut self.video,
            audio,
        };
        loop {
            let from = self.system.cut().edge;
            let limit = Time::ngp(from.saturating_add(2 * FIELD_TICKS));
            let outcome = self.system.run_wswan_field(
                &mut top_core::Play,
                limit,
                &mut self.recovery,
                &mut output,
            );
            let [start, end] = self.system.machine().field_ends();
            if !matches!(outcome, top_core::RunOutcome::Reached(cut) if cut == end && cut.edge > from)
            {
                return false;
            }
            if ends_frame_step(start.edge, end.edge, FIELD_TICKS) {
                return true;
            }
        }
    }
}

impl CoreSession for WswanSession {
    fn execution(&self) -> Option<ExecutionReport> {
        Some(ExecutionReport::EXACT)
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
            aspect: ratio(14, 9),
            fps: ratio(4000, 53),
            sample_rate: PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn wswan_panel(&self) -> Option<Panel> {
        Some(self.panel())
    }

    fn machine_status(&self) -> Option<top_host_api::MachineStatus> {
        Some(self.panel_status())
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
        match event.kind {
            HostEventKind::Option { key, value } => {
                admit_path(cut, event.at, DevicePath::CONSOLE)?;
                return self.set_option(&key, &value);
            }
            HostEventKind::Device { path, input } => {
                admit_device(&*self, cut, event.at, path, &input)?;
                if path == DevicePath::CONSOLE {
                    let down = input.actions != 0;
                    if down && !self.sound_down {
                        self.system
                            .wswan_sound_button()
                            .map_err(|_| EventError::Refused)?;
                    }
                    self.sound_down = down;
                    return Ok(());
                }
                self.system.wswan_set_keys(devices::held(input.actions))
            }
            HostEventKind::Clock { path, act }
                if path == DevicePath::CONSOLE && self.clock.is_some() =>
            {
                admit_path(cut, event.at, path)?;
                self.system
                    .wswan_clock(act)
                    .map_err(|_| EventError::Refused)?;
                self.adjusted(matches!(act, ClockAct::Set(_)));
                return Ok(());
            }
            HostEventKind::Reset(_) => {
                admit_path(cut, event.at, DevicePath::CONSOLE)?;
                self.system.wswan_reset().map_err(|_| EventError::Refused)?;
                self.video
                    .restore(self.system.machine().board.picture.bytes());
                self.step_ticks = None;
                return Ok(());
            }
            _ => return Err(EventError::Unsupported),
        }
        .map_err(|_| EventError::Refused)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let retained = ctl.phase == ExecutionPhase::Retained;
        let start = self.cut();
        if (retained && self.pause.take_debug_pause())
            || !self.advance(ctl.audio.then_some(&mut *out.audio))
        {
            return RunOutcome::Stopped(stopped(self.cut(), self.cut()));
        }
        if ctl.phase != ExecutionPhase::Speculative {
            self.confirm();
        }
        if retained {
            self.step_ticks = Some(self.cut().edge - start.edge);
        }
        if ctl.video {
            out.video = VideoOut::Software(self.video.frame());
        }
        if retained && self.pause.take_field_pause() {
            return RunOutcome::Stopped(top_host_api::StopReason {
                field_finalized: true,
                ..stopped(self.cut(), self.cut())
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
        let mut options = vec![
            (MODEL_KEY.into(), console(self.model()).into()),
            (OUTPUT_KEY.into(), self.output_key().into()),
        ];
        if let Some(clock) = &self.clock {
            options.push((CLOCK_KEY.into(), clock.source().into()));
        }
        IntegrityReport {
            options,
            ..IntegrityReport::default()
        }
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for WswanSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            MODEL_KEY => Some(console(self.model())),
            ORIENTATION_KEY => Some(match self.orientation {
                Some(Orientation::Horizontal) => "horizontal",
                Some(Orientation::Vertical) => "vertical",
                None => "auto",
            }),
            OUTPUT_KEY => Some(self.output_key()),
            _ => None,
        }
    }

    fn redraws_held_picture(&self, key: &str) -> bool {
        key == ORIENTATION_KEY
    }
}
