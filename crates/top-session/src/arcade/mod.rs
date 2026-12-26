// SPDX-License-Identifier: MPL-2.0
//! Arcade cabinet host (ADR-0075). `TestBoard` publishes one sample per tick,
//! one full raster per frame. DIP selections are part of the boot identity.
use crate::{
    HostedRewindPicture, PauseHandle,
    md::NoMemory,
    save_set::{Lineage, SaveSet},
    system::stopped,
};
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    Slot, System,
    arcade::{
        Arcade, ArcadeExt, ArcadeMachine, GameDef, LoadedRegions, PlayerInput, Sink,
        test_board::{FRAME_TICKS, HEIGHT, RATE, WIDTH},
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceControls, DeviceInput, DevicePath,
    EnhancementClass, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionCategory, OptionDef,
    OptionSet, OptionValue, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SaveId, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken,
    StopReason, Time, VideoOut, controls::admit_device,
};
mod debug;
pub mod devices;
mod state;
#[cfg(test)]
mod tests;

pub const NVRAM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const JOYSTICK: u32 = 1;
pub const TEST_MODE: &str = "arcade_test_mode";
pub const COINAGE: &str = "arcade_coinage";
const PCM_RATE: Ratio = ratio(RATE, 1);
const ASPECT: Ratio = ratio(10, 7);
const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

struct Output {
    pixels: Box<[u8]>,
    samples: Vec<[i16; 2]>,
}
impl Sink for Output {
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        for (out, pixel) in self.pixels.chunks_exact_mut(4).zip(pixels) {
            out.copy_from_slice(&pixel.to_ne_bytes());
        }
    }
    fn audio(&mut self, _: u64, sample: [i16; 2]) {
        self.samples.push(sample);
    }
}
impl Output {
    fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: WIDTH.into(),
            height: HEIGHT.into(),
            pitch: u32::from(WIDTH) * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: None,
        }
    }
    fn store(&self) -> HostedRewindPicture {
        let frame = self.frame();
        HostedRewindPicture {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            pixels: self.pixels.clone(),
        }
    }
    fn restore(&mut self, picture: Option<&HostedRewindPicture>) {
        if let Some(p) = picture.filter(|p| p.pixels.len() == self.pixels.len()) {
            self.pixels.copy_from_slice(&p.pixels);
        } else {
            self.pixels.fill(0);
        }
    }
}

pub struct ArcadeSession {
    system: System<Arcade>,
    recovery: Slot<ArcadeMachine>,
    video: Output,
    info: CoreInfo,
    options: Vec<OptionDef>,
    ports: [PortDevice; 1],
    pause: PauseHandle,
    saves: SaveSet,
    history: Option<state::Timeline>,
    dips: Vec<u8>,
}
impl ArcadeSession {
    /// Start a cabinet with verified media and a bank byte per DIP declaration.
    ///
    /// # Errors
    /// The machine rejected a bank, save image or state layout.
    pub fn boot(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_game(game, regions, dips, kept, instance)?;
        let mut saves = SaveSet::new();
        saves.add(NVRAM, system.machine().nvram());
        Ok(Self {
            recovery: system.slot(),
            system,
            video: Output {
                pixels: vec![0; usize::from(WIDTH) * usize::from(HEIGHT) * 4].into(),
                samples: Vec::new(),
            },
            info: CoreInfo {
                name: "TopEmu Arcade".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Arcade".into()],
                content_types: vec!["arc".into(), "zip".into(), "7z".into()],
            },
            options: option_schema(),
            ports: [PortDevice {
                id: JOYSTICK,
                label: "JAMMA".into(),
            }],
            pause: PauseHandle::default(),
            saves,
            history: None,
            dips: dips.to_vec(),
        })
    }
    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }
    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        const { NonZeroU64::new(RATE).unwrap() }
    }
    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }
    #[must_use]
    pub fn retained_picture(&self) -> FrameRef<'_> {
        self.video.frame()
    }
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }
    fn restored_nvram(&mut self, lineage: Lineage) {
        self.saves
            .restored(NVRAM, self.system.machine().nvram(), lineage);
    }

    fn advance(&mut self) -> Result<(), StopReason> {
        let from = self.cut();
        let next = from
            .edge
            .checked_add(FRAME_TICKS - from.edge % FRAME_TICKS)
            .ok_or_else(|| stopped(from, from))?;
        let target = Time::arcade(next);
        self.video.samples.clear();
        match self.system.run_arcade_with_output(
            &mut top_core::Play,
            target,
            &mut self.recovery,
            &mut self.video,
        ) {
            top_core::RunOutcome::Reached(_) => Ok(()),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}
impl CoreSession for ArcadeSession {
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
            width: WIDTH.into(),
            height: HEIGHT.into(),
            max_width: WIDTH.into(),
            max_height: HEIGHT.into(),
            aspect: ASPECT,
            fps: ratio(60, 1),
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
        let mut held = self.system.machine().inputs();
        match event.kind {
            HostEventKind::Pad {
                port: port @ 0..=1,
                buttons,
            } => held.players[port as usize].bits = devices::pad(buttons),
            HostEventKind::Device { path, input } => {
                admit_device(&*self, cut, event.at, path, &input)?;
                let actions = input.actions;
                if path == DevicePath::CONSOLE {
                    held.switches.bits = actions.to_le_bytes()[0];
                    for (i, p) in held.players[..2].iter_mut().enumerate() {
                        p.bits &= !PlayerInput::START;
                        if actions & (1 << (8 + i)) != 0 {
                            p.bits |= PlayerInput::START;
                        }
                    }
                } else {
                    let p = &mut held.players[path.port as usize];
                    p.bits = (p.bits & PlayerInput::START)
                        | u16::try_from(actions).map_err(|_| EventError::Unsupported)?;
                }
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                return self.system.arcade_reset().map_err(|_| EventError::Refused);
            }
            _ => return Err(EventError::Unsupported),
        }
        self.system
            .arcade_set_inputs(held)
            .map_err(|_| EventError::Refused)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let cut = self.cut();
        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained && self.pause.take_debug_pause() {
            return RunOutcome::Stopped(stopped(cut, cut));
        }
        let result = self.advance();
        let pcm = &self.video.samples;
        if ctl.audio && !pcm.is_empty() {
            out.audio.push(PcmBatch {
                first: cut.edge,
                rate: PCM_RATE,
                frames: pcm,
            });
        }
        if ctl.phase != ExecutionPhase::Speculative {
            self.saves.confirm(NVRAM, self.system.machine().nvram());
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
            options: [TEST_MODE, COINAGE]
                .into_iter()
                .filter_map(|key| Some((key.into(), self.value(key)?.into())))
                .collect(),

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

/// The options of this console, with labels in English.
#[must_use]
pub fn option_schema() -> Vec<OptionDef> {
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
            TEST_MODE,
            "Test mode",
            &[("off", "Off"), ("on", "On")],
            true,
            EnhancementClass::Configuration,
        ),
        option(
            COINAGE,
            "Coinage",
            &[("one", "1 credit per coin"), ("two", "2 credits per coin")],
            true,
            EnhancementClass::Configuration,
        ),
    ]
}

impl OptionSet for ArcadeSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        let switch_key = match key {
            TEST_MODE => "test_mode",
            COINAGE => "coinage",
            _ => return None,
        };
        self.system
            .machine()
            .game()
            .driver
            .dips
            .iter()
            .zip(&self.dips)
            .find_map(|(bank, bits)| {
                let switch = bank.switches.iter().find(|s| s.key == switch_key)?;
                Some(
                    switch
                        .settings
                        .iter()
                        .find(|v| v.bits == bits & switch.mask)?
                        .key,
                )
            })
    }
}

impl PortSet for ArcadeSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.ports } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(JOYSTICK)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port < 2 && device == JOYSTICK {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        devices::controls(path)
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let held = self.system.machine().inputs();
        let actions = if path == DevicePath::CONSOLE {
            let mut actions = u32::from(held.switches.bits);
            for (i, p) in held.players[..2].iter().enumerate() {
                if p.bits & PlayerInput::START != 0 {
                    actions |= 1 << (8 + i);
                }
            }
            actions
        } else {
            u32::from(held.players[path.port as usize].bits & !PlayerInput::START)
        };
        Some(DeviceInput {
            actions,
            ..DeviceInput::default()
        })
    }
}
