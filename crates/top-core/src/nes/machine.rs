// SPDX-License-Identifier: MPL-2.0
//! `NesMachine`: Ricoh 6502 (`RP2A03` / `RP2A07`), 2 KiB WRAM, PPU register
//! shell, native APU, shared OAM/DMC DMA arbiter, controller I/O,
//! NROM cartridge, and the half-master tick scheduler (ADR-0029 §4, `S-NES-SYS`
//! §§1–6).

mod play;

use alloc::boxed::Box;
use core::fmt;

use top_6502::{AccessKind, Direction, Lines, Proposal, Registers, Timing, Transfer};
use top_apu::{ApuStems, Resampler, mix_versioned};
use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Event, InputKind, ProbeEvent, Reservation, Size,
    SourceId,
    av::{self, AudioSink},
    guest::GuestAccess,
};
use top_cart::nes::{fme7::Sunsoft5bState, loader::LoadError};
use top_io::nes::NesPortDevice;
use top_nes::family_basic::{FamilyBasic, NesTapeImage};
use top_ppu::{ExtraSprites, Ppu, PpuRevision};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::{NesTimebase, Time};

use super::{
    AudioStrobe, CpuBusOp, NesBoard, NesBoardTrait, RicohCpu,
    apu_stub::{self, ApuFrameState},
    debug::{
        NesDebugEvent, NesDebugHook, NesDebugView, NesMemory, ppu_capture, ppu_register_effect,
        secondary_access,
    },
    dma::{
        DmaArbiter, DmaBusContext, DmaState, DmaStepOutcome, DmcRequestKind, NES_MASTER_DMC_DMA,
        NES_MASTER_OAM_DMA, ScriptedDmcRequester, contiguous_controller_oe,
        sample_joy_port_no_shift_at,
    },
    fault_probe::{BusAccess, NesFaultProbe},
    joy::JoyPortsState,
    nrom::{NromCart, NromLoadError},
    ppu_regs::PpuRegs,
    profile::{NesConfig, NesConsoleProfile},
    shutter::Shutter,
    state::{BootIdentity, HostInputs, NesHostEvent},
    sunsoft5b::{Sunsoft5bAudio, scale_sunsoft5b},
    three_d_block::ThreeDBlock,
    vrc7_audio::Vrc7Audio,
    ym2413_audio::Ym2413Audio,
};
use crate::{Exec, Execution, Resource, Storage, TableKind};

pub(crate) const BOARD_MEM_PATH: [u8; 4] = [0, 0, 0, 0];
pub(crate) const WRAM_KEY: u8 = 1;
pub(crate) const WRAM_LEN: usize = 2 * 1024;

const BOARD_FLAG_IS_PUT: u8 = 1 << 0;
const BOARD_FLAG_SAMPLE_TAKEN: u8 = 1 << 1;
const BOARD_FLAG_EFFECT_TAKEN: u8 = 1 << 2;
const BOARD_FLAG_HELD_CYCLE: u8 = 1 << 3;

/// Side-effect-free snapshot of the current PPU raster position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NesRasterPosition {
    /// Current scanline (`0..262` NTSC, `0..312` PAL / Dendy).
    pub line: u16,
    /// Current dot within the scanline (`0..341`).
    pub dot: u16,
    /// Monotonic frame count since cold boot or PPU reset.
    pub frame: u64,
    /// Current `VBlank` status flag.
    pub vblank: bool,
}

/// Errors returned when powering on `System<Nes>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NesPowerOnError {
    /// Invalid boot configuration (such as an out-of-range PPU alignment offset).
    InvalidConfig,
    /// Cartridge image failed NROM validation.
    Cart(NromLoadError),
    /// The staged loader could not resolve or mount the image.
    Load(LoadError),
    /// State container rejected the machine layout.
    State(StateError),
}

impl fmt::Display for NesPowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidConfig => f.write_str("invalid NES boot configuration"),
            Self::Cart(err) => err.fmt(f),
            Self::Load(ref err) => err.fmt(f),
            Self::State(err) => write!(f, "invalid NES state layout: {err:?}"),
        }
    }
}

impl core::error::Error for NesPowerOnError {}

/// Serializable board-level scheduling and bus-latch scalars.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesBoardScalars {
    #[id(1)]
    pub next_ppu_dot_at: u64,
    #[id(2)]
    pub next_cpu_cycle_at: u64,
    #[id(3)]
    pub m2_cycle: u64,
    #[id(4)]
    pub open_bus: u8,
    #[id(5)]
    pub flags: u8,
    #[id(6)]
    pub frame_cut_seq: u64,
}

impl NesBoardScalars {
    #[must_use]
    pub const fn cold(config: NesConfig) -> Self {
        Self {
            next_ppu_dot_at: config.initial_ppu_alignment as u64,
            next_cpu_cycle_at: 0,
            m2_cycle: 0,
            open_bus: 0,
            flags: if config.initial_put_phase {
                BOARD_FLAG_IS_PUT
            } else {
                0
            },
            frame_cut_seq: 0,
        }
    }

    #[must_use]
    pub const fn is_put(&self) -> bool {
        (self.flags & BOARD_FLAG_IS_PUT) != 0
    }

    #[must_use]
    pub const fn sample_taken(&self) -> bool {
        (self.flags & BOARD_FLAG_SAMPLE_TAKEN) != 0
    }

    #[must_use]
    pub const fn effect_taken(&self) -> bool {
        (self.flags & BOARD_FLAG_EFFECT_TAKEN) != 0
    }

    #[must_use]
    pub const fn held_cycle(&self) -> bool {
        (self.flags & BOARD_FLAG_HELD_CYCLE) != 0
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    /// Validate scheduling invariants against the exclusive `cut` tick.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if scheduled frontiers lie behind `cut`
    /// or reserved flag bits are set.
    pub fn validate(&self, cut: u64) -> Result<(), StateError> {
        if (self.flags & !0x0f) != 0 || self.next_ppu_dot_at < cut || self.next_cpu_cycle_at < cut {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Complete Core1 NES / Famicom / Dendy machine state.
pub struct NesMachine {
    pub(crate) config: NesConfig,
    pub(crate) cpu: RicohCpu,
    pub(crate) wram: MemBlock,
    pub(crate) ppu: PpuRegs,
    pub(crate) apu: ApuFrameState,
    pub(crate) mixer: Resampler,
    pub(crate) dma: DmaArbiter,
    pub(crate) joy: JoyPortsState,
    pub(super) shutter: Shutter,
    pub(super) family_basic: Option<FamilyBasic>,
    pub(crate) cart: NesBoard,
    pub(crate) cheats: top_cheats::Patches,
    /// Sprites past the eighth on a line, while the host shows them. Not saved.
    pub(super) extra_sprites: Option<Box<ExtraSprites>>,
    pub(crate) audio: ExpansionAudio,
    pub(crate) vrc7_audio: Option<Vrc7Audio>,
    pub(crate) ym2413_audio: Option<Ym2413Audio>,
    /// Address-watching microcontroller of mapper 355.
    pub(super) three_d_block: Option<Box<ThreeDBlock>>,
    pub(super) boot_identity: Option<BootIdentity>,
    pub(super) initial_battery_ram: Option<Box<[u8]>>,
    pub(super) host: HostInputs,
    #[cfg(test)]
    pub(super) mapper_irq_at_m2: Option<u64>,
    pub(crate) board: NesBoardScalars,
}

impl NesMachine {
    pub(super) fn debug_raster<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
    ) {
        if !X::OBSERVED {
            return;
        }
        let line = self.ppu.state.line;
        let dot = self.ppu.state.dot;
        if hook(
            exec.policy_mut(),
            NesDebugView(self),
            NesDebugEvent::Raster { line, dot },
            at,
        ) {
            exec.probe(&top_bus::ProbeEvent::Before {
                master: 0,
                addr: (u32::from(line) << 16) | u32::from(dot),
                kind: top_bus::CycleKind::Read,
                at,
            });
        }
    }

    pub(super) fn debug_after<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
        event: NesDebugEvent,
    ) {
        if !X::OBSERVED {
            return;
        }
        if hook(exec.policy_mut(), NesDebugView(self), event, at) {
            let (addr, value) = event.operand().unwrap_or_default();
            let kind = if matches!(
                event,
                NesDebugEvent::Cpu { write: true, .. }
                    | NesDebugEvent::Ppu { write: true, .. }
                    | NesDebugEvent::Storage { write: true, .. }
            ) {
                top_bus::CycleKind::Write
            } else {
                top_bus::CycleKind::Read
            };
            exec.probe(&top_bus::ProbeEvent::After {
                master: 0,
                addr,
                size: top_bus::Size::Byte,
                pc: Some(u32::from(self.registers().pc)),
                data: u32::from(value),
                kind,
                at,
            });
        }
    }
}

impl NesMachine {
    pub(super) fn debug_dot<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
        output: &mut impl top_bus::av::FrameSink,
        journal: &mut alloc::vec::Vec<NesDebugEvent>,
    ) -> super::ppu_regs::DotEvent {
        let revision = PpuRevision::from_timing(self.config.profile.timing());
        let secondary = secondary_access(&self.ppu.state, revision);
        let rendering_dot = (self.ppu.state.line < 240
            || self.ppu.state.line == revision.pre_render_line())
            && self.ppu.state.effective_rendering();
        let (state, mut bus) =
            ppu_capture(&mut self.ppu, &mut self.cart, self.board.m2_cycle, journal);
        bus.render = rendering_dot;
        let dot = Ppu::tick_dot(state, revision, at, &mut bus, output);
        for event in journal.drain(..) {
            self.debug_after(exec, hook, at, event);
        }
        if let Some((offset, count, write)) = secondary {
            for index in offset..offset + count {
                let value = self.ppu.state.secondary_oam[index];
                self.debug_after(
                    exec,
                    hook,
                    at,
                    NesDebugEvent::Storage {
                        space: NesMemory::SecondaryOam,
                        offset: index,
                        value,
                        write,
                    },
                );
            }
        }
        dot
    }
}

impl NesMachine {
    /// Construct a cold-powered machine with deterministic RAM fill (`S-NES-SYS` §6).
    ///
    /// # Errors
    /// Rejects invalid configurations (such as an out-of-range PPU dot offset).
    pub fn cold(config: NesConfig, cart: NromCart) -> Result<Self, NesPowerOnError> {
        Self::cold_with_board(config, NesBoard::Nrom(cart))
    }

    pub(super) fn cold_with_board(
        config: NesConfig,
        cart: NesBoard,
    ) -> Result<Self, NesPowerOnError> {
        Self::cold_with_board_media(config, cart, None)
    }

    pub(super) fn cold_with_board_media(
        config: NesConfig,
        cart: NesBoard,
        tape: Option<&NesTapeImage>,
    ) -> Result<Self, NesPowerOnError> {
        if !config.valid() || (tape.is_some() && !config.family_basic) {
            return Err(NesPowerOnError::InvalidConfig);
        }
        let mut wram = MemBlock::new(
            MemId {
                path: BOARD_MEM_PATH,
                key: WRAM_KEY,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut fill_buf = [0u8; WRAM_LEN];
        config.ram_pattern.fill(&mut fill_buf);
        let written = wram.write(0, &fill_buf);
        debug_assert!(written);

        let ppu = PpuRegs::cold(cart.mirroring());
        let audio = ExpansionAudio::for_board(&cart);
        let vrc7_audio = cart.has_vrc7_audio().then(Vrc7Audio::cold);
        let ym2413_audio = cart.has_ym2413_audio().then(Ym2413Audio::cold);
        let three_d_block = cart
            .mcu_rom()
            .map(|program| Box::new(ThreeDBlock::new(program)));
        Ok(Self {
            config,
            cpu: RicohCpu::cold(config.profile),
            wram,
            ppu,
            apu: ApuFrameState::new(apu_stub::revision(config.profile)),
            mixer: Resampler::cold(),
            dma: DmaArbiter::cold(),
            joy: JoyPortsState::cold(),
            shutter: Shutter::cold(),
            family_basic: config
                .family_basic
                .then(|| FamilyBasic::new(config.profile.timebase(), tape)),
            cart,
            cheats: top_cheats::Patches::new(),
            extra_sprites: None,
            audio,
            vrc7_audio,
            ym2413_audio,
            three_d_block,
            boot_identity: None,
            initial_battery_ram: None,
            host: HostInputs::cold(),
            #[cfg(test)]
            mapper_irq_at_m2: None,
            board: NesBoardScalars::cold(config),
        })
    }

    /// Apply a console warm reset (`S-NES-SYS` §6).
    ///
    /// Preserves 2 KiB WRAM, resets CPU, APU (preserving `$4017` mode bit 7),
    /// and DMA, and resets the PPU only on profiles whose reset button is wired
    /// to the PPU (`Nes001`, `PalNes`).
    pub fn warm_reset(&mut self) {
        self.warm_reset_at(self.mixer.at());
    }

    fn warm_reset_at(&mut self, at: u64) {
        self.cpu.reset(true);
        self.cpu.reset(false);
        self.apu.reset_warm();
        self.dma.reset_warm();
        self.commit_family_basic(at, 0);
        self.joy.reset_warm();
        self.shutter.reset();
        self.cart.reset_m2_only();
        if let Some(sample) = self
            .vrc7_audio
            .as_ref()
            .map(Vrc7Audio::held_sample)
            .or_else(|| self.ym2413_audio.as_ref().map(Ym2413Audio::held_sample))
            .or_else(|| self.cart.audio_sample())
        {
            self.audio.set_sample(sample);
        } else {
            self.audio.reset();
        }
        let level = self.mixed_audio_level(self.apu.stems());
        self.mixer.hold(level);
        if self.board.held_cycle() {
            self.board.set_flag(BOARD_FLAG_HELD_CYCLE, false);
            self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, false);
            self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, false);
        }
        if self.config.profile.reset_resets_ppu() {
            let was_rendering = self.ppu.state.rendering_enabled();
            self.ppu.reset();
            if was_rendering {
                self.cart
                    .observe_ppu_addr(self.ppu.state.v & 0x3fff, self.board.m2_cycle);
            }
        }
    }

    /// Side-effect-free view of the shared OAM/DMC DMA arbiter scalar state.
    #[must_use]
    pub const fn dma_state(&self) -> &DmaState {
        &self.dma.state
    }

    /// Attach a deterministic scripted DMC requester for `#591` DMA fixtures.
    pub fn attach_scripted_dmc(&mut self, requester: ScriptedDmcRequester) {
        self.dma.attach_scripted_dmc(requester);
    }

    /// Replace or detach the scripted DMC requester.
    pub fn set_scripted_dmc(&mut self, requester: Option<ScriptedDmcRequester>) {
        self.dma.set_scripted_dmc(requester);
    }

    /// Detach any scripted DMC requester.
    pub fn clear_scripted_dmc(&mut self) {
        self.dma.clear_scripted_dmc();
    }

    /// Submit a DMC DMA request directly to the shared arbiter (for APU integration).
    pub fn request_dmc(&mut self, kind: DmcRequestKind, address: u16) {
        self.dma.request_dmc(kind, address, self.board.is_put());
    }

    /// Deliver an immediate DMC abort signal directly to the shared arbiter.
    pub fn abort_dmc(&mut self) {
        self.dma.abort_dmc();
    }

    /// Active boot configuration.
    #[must_use]
    pub const fn config(&self) -> NesConfig {
        self.config
    }

    #[must_use]
    fn mixed_audio_level(&self, stems: ApuStems) -> i32 {
        mix_versioned(
            self.config.mixer_revision,
            self.config.expansion_routing,
            stems,
            self.expansion_sample(),
        )
    }

    /// Current held pre-routing expansion-audio stem (signed Q15).
    #[must_use]
    pub fn expansion_sample(&self) -> i16 {
        if let Some(vrc7) = &self.vrc7_audio {
            return vrc7.held_sample();
        }
        if let Some(ym2413) = &self.ym2413_audio {
            return ym2413.held_sample();
        }
        self.cart
            .audio_sample()
            .unwrap_or_else(|| self.audio.held_sample())
    }

    #[must_use]
    pub(super) fn expansion_audio_sample(&self) -> super::NesExpansionAudioSample {
        if let Some(unit) = self.audio.sunsoft5b() {
            return super::NesExpansionAudioSample::Sunsoft5b {
                channels: unit.output().channels(),
            };
        }
        if let Some(vrc7) = &self.vrc7_audio {
            return super::NesExpansionAudioSample::Vrc7 {
                channels: vrc7.channel_outputs(),
                disabled: vrc7.save_state().sound_disable,
            };
        }
        match &self.cart {
            NesBoard::N163(board) if board.config().expansion_audio => {
                let state = board.save_state();
                super::NesExpansionAudioSample::N163 {
                    channel: board.last_audio_channel(),
                    raw_dac: state.held_dac,
                    gain: board.audio_level().gain(),
                    disabled: state.sound_disable,
                }
            }
            NesBoard::Vrc6(board) if board.has_expansion_audio() => {
                let state = board.save_state();
                super::NesExpansionAudioSample::Vrc6 {
                    pulse1: state.pulses[0].output(),
                    pulse2: state.pulses[1].output(),
                    saw: state.saw.output(),
                }
            }
            NesBoard::Fds(board) => super::NesExpansionAudioSample::Fds {
                sample: board.save_state().expansion_sample(),
            },
            NesBoard::Mmc5(board) if board.has_expansion_audio() => {
                let state = board.save_state();
                super::NesExpansionAudioSample::Mmc5 {
                    pulse1: state.audio.pulses[0].output(),
                    pulse2: state.audio.pulses[1].output(),
                    pcm: state.audio.pcm_dac,
                }
            }
            _ => {
                let sample = self.expansion_sample();
                if sample == 0 {
                    super::NesExpansionAudioSample::None
                } else {
                    super::NesExpansionAudioSample::Raw(sample)
                }
            }
        }
    }

    /// Side-effect-free view of the sibling Sunsoft `5B` PSG unit, when mounted.
    #[must_use]
    pub const fn sunsoft5b(&self) -> Option<&Sunsoft5bAudio> {
        self.audio.sunsoft5b()
    }

    /// Update the held expansion-audio stem routed through the active console
    /// routing profile and versioned mixer (ADR-0029 §5.2, `S-NES-EXP` §7).
    pub fn set_expansion_sample(&mut self, sample: i16) {
        self.audio.set_sample(sample);
        let level = self.mixed_audio_level(self.apu.stems());
        self.mixer.hold(level);
    }

    /// Active CPU registers.
    #[must_use]
    pub fn registers(&self) -> Registers {
        self.cpu.registers()
    }

    /// Total CPU `M2` cycles completed since cold boot.
    #[must_use]
    pub const fn m2_cycle(&self) -> u64 {
        self.board.m2_cycle
    }

    /// Side-effect-free PPU raster position.
    #[must_use]
    pub fn raster_position(&self) -> NesRasterPosition {
        NesRasterPosition {
            line: self.ppu.state.line,
            dot: self.ppu.state.dot,
            frame: self.ppu.state.frame_count,
            vblank: self.ppu.state.vblank(),
        }
    }

    /// Canonical `NESV` v1 video metadata for the active/just-completed field.
    #[must_use]
    pub const fn video_metadata(&self) -> top_ppu::NesVideoMetadata {
        self.ppu.video_metadata(self.config.profile.timing())
    }

    /// Side-effect-free read of the 16-bit CPU address space (`$0000–$FFFF`).
    ///
    /// Never clears `$2002` `VBlank`/`w`, never refills `$2007` or increments `v`,
    /// never acknowledges `$4015` Frame IRQ, never clocks `$4016/$4017` shifters,
    /// and never updates CPU open bus (`ADR-0029` §8).
    #[must_use]
    pub fn peek_cpu(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1fff => self.wram.get(usize::from(addr & 0x07ff)).unwrap_or(0),
            0x2000..=0x3fff => self.ppu.peek_reg(addr),
            0x4015 => self.apu.peek_status(self.board.open_bus),
            0x4016 | 0x4017 => {
                let port = usize::from(addr == 0x4017);
                self.joy.peek_port_at(
                    port,
                    self.config.profile,
                    self.board.open_bus,
                    self.mixer.at(),
                    self.ppu.state.frame_count,
                ) | self.family_basic_port(port, self.mixer.at())
            }
            0x4000..=0x401f => self.board.open_bus,
            0x4020..=0xffff => self
                .cart
                .peek_cpu(addr, self.board.open_bus)
                .resolve(self.board.open_bus),
        }
    }

    /// Side-effect-free read of the 14-bit PPU address space (`$0000–$3FFF`).
    #[must_use]
    pub fn peek_ppu(&self, addr14: u16) -> u8 {
        self.ppu.peek_ppu(addr14, &self.cart)
    }

    /// Side-effect-free read of primary OAM (`0..=255`).
    #[must_use]
    pub fn peek_oam(&self, index: u8) -> u8 {
        self.ppu.peek_oam(index)
    }

    /// Side-effect-free read of palette RAM (`0..=31`).
    #[must_use]
    pub fn peek_palette(&self, index: u8) -> u8 {
        self.ppu.peek_palette(index)
    }

    /// Active interrupt lines sampled at the CPU φ2 edge (`S-NES-SYS` §6).
    #[must_use]
    pub(crate) fn sample_lines(&self) -> Lines {
        let mapper_irq = self.cart.irq_asserted()
            || self
                .three_d_block
                .as_ref()
                .is_some_and(|unit| unit.irq_asserted());
        #[cfg(test)]
        let mapper_irq = mapper_irq
            || self
                .mapper_irq_at_m2
                .is_some_and(|m2| self.board.m2_cycle >= m2);
        Lines {
            irq_low: self.apu.irq_asserted() || mapper_irq,
            nmi_low: self.ppu.state.nmi_low(),
            so_low: false,
        }
    }

    /// Predict the exclusive half-master tick of the next `VBlank` frame cut
    /// (`(241, 1)` on NTSC / PAL, `(291, 1)` on Dendy; `ADR-0029` §4.2 row 12).
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        let timing = self.config.profile.timing();
        let tb = self.config.profile.timebase();
        let dots = self.ppu.dots_until_next_frame_cut(timing);
        let edge = self
            .board
            .next_ppu_dot_at
            .saturating_add(dots.saturating_mul(tb.ppu_dot_ticks()));
        Time::nes(edge)
    }

    /// Whether `cut` stands at the unexecuted `VBlank` frame cut.
    pub(super) fn at_vblank_frame_cut(&self, cut: Time) -> bool {
        let tb = self.config.profile.timebase();
        self.board.next_ppu_dot_at == cut.edge
            && self.ppu.state.line == tb.vblank_start_line()
            && self.ppu.state.dot == 1
    }

    /// Whether `cut` stands at the unexecuted first dot of line `raster`.
    pub(super) fn at_line_start(&self, cut: Time, raster: u16) -> bool {
        self.board.next_ppu_dot_at == cut.edge
            && self.ppu.state.line == raster
            && self.ppu.state.dot == 0
    }

    pub(crate) fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        stop_on_frame_cut: bool,
        stop_on_line: Option<u16>,
        output: &mut impl av::FrameSink,
    ) {
        self.advance_debug(
            exec,
            from,
            stop_on_frame_cut,
            stop_on_line,
            output,
            (None, None),
        );
    }

    /// Advance the machine along `DomainId::Nes` following ADR-0029 §4's tie order.
    ///
    /// Stops strictly before `exec.stop_at`, or at the exclusive start of a
    /// `VBlank` frame cut / requested `LineStart` raster line when armed.
    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "The loop keeps the ordered CPU, PPU, DMA and audio edges together."
    )]
    pub(super) fn advance_debug<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        stop_on_frame_cut: bool,
        stop_on_line: Option<u16>,
        output: &mut impl av::FrameSink,
        (hook, mut faults): (Option<NesDebugHook<X>>, Option<&mut NesFaultProbe>),
    ) {
        let timing = self.config.profile.timing();
        let tb = self.config.profile.timebase();
        let cpu_ticks = tb.cpu_ticks();
        let ppu_dot_ticks = tb.ppu_dot_ticks();
        let phi2_edge = tb.phi2_edge();
        let vbl_line = tb.vblank_start_line();
        if let Some(sample) = self
            .vrc7_audio
            .as_ref()
            .map(Vrc7Audio::held_sample)
            .or_else(|| self.ym2413_audio.as_ref().map(Ym2413Audio::held_sample))
            .or_else(|| self.cart.audio_sample())
        {
            self.audio.set_sample(sample);
        }
        let mut stems = self.apu.stems();
        let mut expansion = self.expansion_sample();
        let level = self.mixed_audio_level(stems);
        self.mixer.hold(level);
        let mut exp_sample = hook.map(|_| self.expansion_audio_sample());
        if let (Some(hook), Some(expansion_sample)) = (hook, exp_sample) {
            hook(
                exec.policy_mut(),
                NesDebugView(self),
                NesDebugEvent::Audio {
                    stems,
                    expansion: expansion_sample,
                },
                from,
            );
        }

        let mut debug_ppu_accesses = alloc::vec::Vec::new();
        let mut batch = (!X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && exec.policy().table_kind() == TableKind::Fast
            && hook.is_none()
            && faults.is_none()
            && stop_on_line.is_none()
            && self.extra_sprites.is_none())
        .then(play::Batch::new);
        loop {
            let ppu_at = self.board.next_ppu_dot_at;
            let cpu_at = self.board.next_cpu_cycle_at;
            let (sample_at, effect_at) = self.pending_receipt_edges(cpu_ticks, phi2_edge);
            let vrc7_at = self
                .vrc7_audio
                .as_ref()
                .map_or(u64::MAX, Vrc7Audio::due_tick);
            let ym2413_at = self
                .ym2413_audio
                .as_ref()
                .map_or(u64::MAX, Ym2413Audio::due_tick);

            let host_at = self.host.next_edge();
            let at = ppu_at
                .min(cpu_at)
                .min(sample_at)
                .min(effect_at)
                .min(host_at)
                .min(vrc7_at)
                .min(ym2413_at);
            // Phase 0: exclusive cut check before any mutation at `at`.
            if at >= exec.stop_at() {
                break;
            }
            // Exclusive frame cut at start of VBlank (line 241/291, dot 1),
            // strictly before /NMI becomes pending (ADR-0029 §4.2 row 12).
            if stop_on_frame_cut
                && at == ppu_at
                && at > from
                && self.ppu.state.line == vbl_line
                && self.ppu.state.dot == 1
            {
                exec.limit_stop(at);
                break;
            }
            // Exclusive LineStart cut at start of the requested scanline (`dot == 0`).
            if stop_on_line == Some(self.ppu.state.line)
                && at == ppu_at
                && at > from
                && self.ppu.state.dot == 0
            {
                exec.limit_stop(at);
                break;
            }

            exec.verify_cut(at);
            self.joy.expire_zappers(at);

            let signals = hook.map_or(0, |_| NesDebugView(self).state().signals);
            if at == ppu_at
                && let Some(hook) = hook
            {
                self.debug_raster(exec, hook, at);
            }

            // Close samples on the old DAC levels before any APU or expansion mutation at this edge.
            let apu_edge = at == effect_at
                || at == cpu_at
                || at == host_at
                || at == vrc7_at
                || at == ym2413_at;
            if apu_edge {
                self.mixer.advance(at, timing, &mut PcmOutput(output));
            }
            if at == host_at {
                self.apply_host_events(at, faults.as_deref_mut());
                stems = self.apu.stems();
                expansion = self.expansion_sample();
                let level = self.mixed_audio_level(stems);
                self.mixer.hold(level);
                if let Some(hook) = hook {
                    let next_exp = self.expansion_audio_sample();
                    exp_sample = Some(next_exp);
                    hook(
                        exec.policy_mut(),
                        NesDebugView(self),
                        NesDebugEvent::Audio {
                            stems,
                            expansion: next_exp,
                        },
                        at,
                    );
                }
            }

            // Phase 2: PPU dot edge.
            if at == ppu_at {
                if self.ppu.state.dot == 0 && self.ppu.state.line == 0 {
                    self.shutter.picture_eye = self.shutter.live_eye(self.joy.out_latched);
                }
                if let Some(probe) = faults.as_deref_mut()
                    && self.ppu.state.dot == 0
                {
                    probe.raster(self, at);
                }
                self.cart.tick_ppu_dot();
                let dot_line = self.ppu.state.line;
                let dot_x = self.ppu.state.dot;
                let overlay = self
                    .extra_sprites
                    .as_deref_mut()
                    .and_then(|extra| self.ppu.extra_sprite_pixel(extra, timing));
                let mut tap = ZapperBeamTap {
                    inner: output,
                    pixel: None,
                    overlay,
                };
                let ev = if let Some(hook) = hook {
                    self.debug_dot(exec, hook, at, &mut tap, &mut debug_ppu_accesses)
                } else {
                    self.ppu.tick_dot_with_sink(
                        timing,
                        at,
                        &mut self.cart,
                        self.board.m2_cycle,
                        &mut tap,
                    )
                };
                let beam = tap.pixel;
                if let Some(extra) = self.extra_sprites.as_deref_mut() {
                    self.ppu.follow_extra_sprites(extra, &self.cart);
                }
                if let Some(code) = beam
                    && let (Some(x), Some(y)) = (
                        dot_x.checked_sub(1).and_then(|v| u8::try_from(v).ok()),
                        u8::try_from(dot_line).ok(),
                    )
                    && y < 240
                {
                    self.joy.observe_zapper_dot(x, y, code, at, timing);
                }
                self.board.next_ppu_dot_at = ppu_at.saturating_add(ppu_dot_ticks);
                if ev.frame_cut {
                    self.board.frame_cut_seq = self.board.frame_cut_seq.wrapping_add(1);
                }
            }

            // Phase 3b: VRC7 / YM2413 independent resonator step due at `at`, strictly
            // before any Phase 4 CPU audio register write at `at`.
            if at == vrc7_at
                && let Some(vrc7) = &mut self.vrc7_audio
            {
                if hook.is_some() {
                    vrc7.step_observed(timing);
                } else {
                    vrc7.step(timing);
                }
                self.audio.set_sample(vrc7.held_sample());
            }
            if at == ym2413_at
                && let Some(ym2413) = &mut self.ym2413_audio
            {
                ym2413.step(timing);
                self.audio.set_sample(ym2413.held_sample());
            }

            // Phase 4a: CPU φ2 line sample edge (active CPU cycle or DMA-held cycle).
            if at == sample_at {
                if let Some((req, _, _)) = self.cpu.in_flight() {
                    let lines = self.sample_lines();
                    self.cpu
                        .sample(req.id, at, lines)
                        .expect("scheduled CPU sample");
                    self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, true);
                } else if self.board.held_cycle() {
                    let proposal = self.cpu.proposal().expect("held CPU proposal");
                    // Capture pin_address BEFORE hold() so SHX/SHY/SHA/TAS drives the
                    // initial dummy address on the first hold and the refreshed store
                    // destination on subsequent holds and release (S-NES-SYS §6).
                    self.dma.capture_held_addr(proposal.pin_address);
                    let lines = self.sample_lines();
                    self.cpu
                        .hold(proposal.id, lines)
                        .expect("verified read-eligible hold");
                    self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, true);
                }
            }

            // Phase 4b: CPU or DMA bus effect edge.
            if at == effect_at {
                if let Some((req, grant, _)) = self.cpu.in_flight() {
                    self.step_cpu_effect(
                        exec,
                        req,
                        grant,
                        at,
                        (hook, faults.as_deref_mut()),
                        &mut debug_ppu_accesses,
                    );
                } else if self.board.held_cycle() {
                    self.step_dma_effect(exec, at, cpu_ticks, hook, faults.as_deref_mut());
                }
            }

            // Phase 3 & Phase 4c: CPU cycle completion, APU/DMA/OUT tick, and next arbitration.
            let mut granted = None;
            if at == cpu_at {
                let previous = self.cpu.in_flight().map(|(req, _, _)| req);
                granted = self.step_cpu_boundary(exec, at, tb, hook, previous);
                if let Some(probe) = faults.as_deref_mut() {
                    probe.cpu_boundary(self);
                }
            }
            if let Some(hook) = hook {
                let raised = NesDebugView(self).state().signals & !signals;
                if raised != 0 {
                    self.debug_after(exec, hook, at, NesDebugEvent::Signals(raised));
                }
            }
            if apu_edge {
                let next = self.apu.stems();
                let next_expansion = self.expansion_sample();
                let stems_changed = next != stems;
                if stems_changed || next_expansion != expansion {
                    let level = self.mixed_audio_level(next);
                    self.mixer.hold(level);
                    stems = next;
                    expansion = next_expansion;
                }
                if let Some(hook) = hook {
                    let next_exp_sample = self.expansion_audio_sample();
                    if stems_changed || exp_sample != Some(next_exp_sample) {
                        exp_sample = Some(next_exp_sample);
                        hook(
                            exec.policy_mut(),
                            NesDebugView(self),
                            NesDebugEvent::Audio {
                                stems,
                                expansion: next_exp_sample,
                            },
                            at,
                        );
                    }
                }
            }
            // Host events at this very edge may have changed the port topology.
            if let (Some(proposal), Some(batch)) = (granted, &mut batch)
                && !self.joy.has_zapper()
            {
                (stems, expansion) = batch.run(
                    self,
                    exec,
                    proposal,
                    stop_on_frame_cut,
                    (stems, expansion),
                    output,
                );
            }
        }
        // A cut can fall anywhere inside a held DAC span or at a sample boundary.
        self.mixer
            .advance(exec.stop_at(), timing, &mut PcmOutput(output));
        self.joy.expire_zappers(exec.stop_at());
        if let Some(device) = &mut self.family_basic {
            device.flush(exec.stop_at());
        }
    }

    fn apply_host_events(&mut self, edge: u64, mut faults: Option<&mut NesFaultProbe>) {
        let profile = self.config.profile;
        let frame_ordinal = self.ppu.state.frame_count;
        while let Some(event) = self.host.pop(edge, profile) {
            match event {
                NesHostEvent::Reset => {
                    self.warm_reset_at(edge);
                    if let Some(probe) = faults.as_deref_mut() {
                        probe.reset_pending();
                    }
                }
                NesHostEvent::FamilyBasicAttach(connected) => {
                    if let Some(device) = &mut self.family_basic {
                        device.connect(edge, self.joy.out_latched, connected);
                    }
                }
                NesHostEvent::FamilyBasicKey { contact, pressed } => {
                    if let Some(device) = &mut self.family_basic {
                        device.key(contact, pressed);
                    }
                }
                NesHostEvent::FamilyBasicTape(key) => {
                    if let Some(device) = &mut self.family_basic {
                        device.transport(edge, key);
                    }
                }
                NesHostEvent::Disk(event) => {
                    if let Some(board) = self.cart.fds_mut() {
                        let applied = board.disk_event(event);
                        debug_assert!(applied);
                    }
                }
                other => self.apply_joy_host_event(other, edge, frame_ordinal),
            }
        }
    }

    fn apply_joy_host_event(&mut self, event: NesHostEvent, edge: u64, frame_ordinal: u64) {
        let profile = self.config.profile;
        let timing = profile.timing();
        match event {
            NesHostEvent::Pad { port, buttons } => self.joy.set_pad(usize::from(port), buttons),
            NesHostEvent::Microphone(active) => self.joy.set_mic_ptt(profile, active),
            NesHostEvent::MicrophoneLevel(active) => self.joy.set_mic_level(profile, active),
            NesHostEvent::Attach { port, connected } => {
                let device = if connected {
                    NesPortDevice::StandardPad
                } else {
                    NesPortDevice::Unplugged
                };
                self.joy.attach_port_at(
                    usize::from(port),
                    device,
                    self.dma.state.oe_active,
                    profile,
                    edge,
                    frame_ordinal,
                );
            }
            NesHostEvent::AttachPort { port, device } => {
                self.joy.attach_port_at(
                    usize::from(port),
                    device,
                    self.dma.state.oe_active,
                    profile,
                    edge,
                    frame_ordinal,
                );
            }
            NesHostEvent::AttachExpansion(device) => {
                self.joy.attach_expansion_at(
                    device,
                    self.dma.state.oe_active,
                    profile,
                    edge,
                    frame_ordinal,
                );
            }
            NesHostEvent::Zapper {
                port,
                x,
                y,
                offscreen,
                trigger,
            } => self
                .joy
                .set_zapper(usize::from(port), x, y, offscreen, trigger, edge, timing),
            NesHostEvent::FourScorePad { socket, buttons } => {
                self.joy.set_four_score_pad(usize::from(socket), buttons);
            }
            NesHostEvent::FourScoreConfig {
                mode,
                turbo_a,
                turbo_b,
            } => self.joy.configure_four_score(mode, turbo_a, turbo_b),
            NesHostEvent::HoriPad { socket, buttons } => {
                self.joy.set_hori_pad(usize::from(socket), buttons);
            }
            NesHostEvent::HoriMode(mode) => self.joy.set_hori_mode(mode),
            NesHostEvent::Vaus {
                port,
                position,
                fire,
            } => self.joy.set_vaus(usize::from(port), position, fire),
            NesHostEvent::PowerPad { port, contacts } => {
                self.joy.set_power_pad(usize::from(port), contacts);
            }
            NesHostEvent::FamilyTrainer { contacts } => self.joy.set_family_trainer(contacts),
            NesHostEvent::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => self.joy.set_mouse(usize::from(port), dx, dy, buttons),
            NesHostEvent::Reset
            | NesHostEvent::FamilyBasicAttach(_)
            | NesHostEvent::FamilyBasicKey { .. }
            | NesHostEvent::FamilyBasicTape(_)
            | NesHostEvent::Disk(_) => {}
        }
    }

    fn pending_receipt_edges(&self, cpu_ticks: u64, phi2_edge: u64) -> (u64, u64) {
        if let Some((_, _, t)) = self.cpu.in_flight() {
            (
                if self.board.sample_taken() {
                    u64::MAX
                } else {
                    t.sample.unwrap_or(u64::MAX)
                },
                if self.board.effect_taken() {
                    u64::MAX
                } else {
                    t.effect.unwrap_or(u64::MAX)
                },
            )
        } else if self.board.held_cycle() {
            let cycle_start = self.board.next_cpu_cycle_at.saturating_sub(cpu_ticks);
            (
                if self.board.sample_taken() {
                    u64::MAX
                } else {
                    cycle_start.saturating_add(phi2_edge)
                },
                if self.board.effect_taken() {
                    u64::MAX
                } else {
                    self.board.next_cpu_cycle_at.saturating_sub(1)
                },
            )
        } else {
            (u64::MAX, u64::MAX)
        }
    }

    fn step_cpu_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: Proposal,
        grant: u64,
        at: u64,
        (hook, mut faults): (Option<NesDebugHook<X>>, Option<&mut NesFaultProbe>),
        journal: &mut alloc::vec::Vec<NesDebugEvent>,
    ) {
        if let Some(probe) = faults.as_deref_mut()
            && let Direction::Write(value) = req.direction
        {
            let bus = probe.access(req.pin_address, value, GuestAccess::Write, at);
            probe.cpu_write_before(self, bus);
        }
        let transfer = self.execute_cpu_effect(req, at, hook.is_some().then_some(&mut *journal));
        self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, true);
        if let Some(probe) = faults {
            probe.cpu_effect_after(self, req, transfer.data, at);
        }
        if let Some(hook) = hook {
            self.debug_after(
                exec,
                hook,
                at,
                NesDebugEvent::Cpu {
                    address: req.pin_address,
                    value: transfer.data,
                    write: matches!(req.direction, Direction::Write(_)),
                    access: Some(req.kind),
                },
            );
            for event in journal.drain(..) {
                self.debug_after(exec, hook, at, event);
            }
        }
        if X::OBSERVED {
            let addr = u32::from(req.logical_address);
            let kind = cycle_kind(req);
            let data = u32::from(transfer.data);
            let (class, written, sampled) = match req.direction {
                Direction::Write(val) => (Class::Change, u32::from(val), 0),
                Direction::Read => (Class::Sample, 0, data),
            };
            exec.apply(
                cpu_storage(req.pin_address) as u16,
                &Apply {
                    source: SourceId::Master(0),
                    class,
                    at: Time::nes(at),
                    order: 0,
                    addr,
                    written,
                    sampled,
                    status: CycleStatus::Ok,
                },
            );
            exec.event(
                0,
                &Event::Cycle {
                    seq: observe_id(req.id),
                    target: cpu_target(req.pin_address),
                    kind,
                    addr,
                    data,
                    status: CycleStatus::Ok,
                    request: grant,
                    grant,
                    effect: at,
                    end: self.board.next_cpu_cycle_at,
                },
            );
            exec.probe(&ProbeEvent::After {
                master: 0,
                addr,
                size: Size::Byte,
                pc: None,
                data,
                kind,
                at,
            });
        }
    }

    fn step_cpu_boundary<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        tb: NesTimebase,
        hook: Option<NesDebugHook<X>>,
        previous: Option<Proposal>,
    ) -> Option<Proposal> {
        let mut completed_at = None;
        if let Some(req) = previous {
            let prev_kind = req.kind;
            self.cpu
                .complete(req.id, at)
                .expect("scheduled CPU complete");
            self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, false);
            self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, false);
            completed_at = Some(at);
            self.tick_phase3_cpu_cycle(at);

            if X::OBSERVED && self.cpu.at_instruction_boundary() {
                if prev_kind == AccessKind::Vector {
                    exec.probe_committed(
                        &ProbeEvent::HandlerEntry {
                            master: 0,
                            pc: u32::from(self.cpu.registers().pc),
                            at,
                        },
                        Some(at),
                    );
                } else {
                    exec.probe_committed(&ProbeEvent::InsnEnd { master: 0, at }, Some(at));
                }
            }
        } else if self.board.held_cycle() {
            self.board.set_flag(BOARD_FLAG_HELD_CYCLE, false);
            self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, false);
            self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, false);
            self.tick_phase3_cpu_cycle(at);
        }

        // Deliver any scripted DMC events due on this M2 cycle before arbitration.
        self.dma
            .dispatch_scripted_events(self.board.m2_cycle, self.board.is_put());

        // Arbitrate the next CPU cycle `[at, at + cpu_ticks)`.
        let next_end = at.saturating_add(tb.cpu_ticks());
        self.board.next_cpu_cycle_at = next_end;

        let proposal = self.cpu.proposal()?;
        if self
            .dma
            .will_claim_cycle(proposal, self.config.profile.is_pal_cpu())
        {
            self.claim_dma_cycle(exec, at, next_end);
            return None;
        }
        self.grant_cpu_cycle(
            exec,
            proposal,
            at,
            tb.cpu_ticks(),
            tb.phi2_edge(),
            next_end,
            completed_at,
            hook,
        );
        Some(proposal)
    }

    fn claim_dma_cycle<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, next_end: u64) {
        self.board.set_flag(BOARD_FLAG_HELD_CYCLE, true);
        self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, false);
        self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, false);
        if X::OBSERVED {
            let dma_master = self.dma.preview_bus_master(self.board.is_put());
            exec.reserve(
                Resource::Global as u16,
                &Reservation {
                    master: dma_master,
                    seq: observe_id(self.board.m2_cycle),
                    grant: Time::nes(at),
                    end: Some(Time::nes(next_end)),
                },
            );
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "hot-path CPU cycle grant helper sharing precomputed cycle edges"
    )]
    fn grant_cpu_cycle<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        proposal: Proposal,
        at: u64,
        cpu_ticks: u64,
        phi2_edge: u64,
        next_end: u64,
        completed_at: Option<u64>,
        hook: Option<NesDebugHook<X>>,
    ) {
        let cycle_timing = Timing::timed(
            at.saturating_add(cpu_ticks - 1),
            at.saturating_add(phi2_edge),
            next_end,
        );
        self.cpu
            .grant(proposal.id, at, cycle_timing)
            .expect("free Ricoh CPU bus");

        if X::OBSERVED {
            let addr = u32::from(proposal.logical_address);
            if proposal.kind == AccessKind::DiscardedOpcode {
                let kind = if self.board.m2_cycle == 0 {
                    InputKind::Reset
                } else {
                    InputKind::Interrupt
                };
                exec.probe(&ProbeEvent::Accept {
                    master: 0,
                    kind,
                    at,
                });
            }
            if proposal.kind == AccessKind::Opcode {
                if let Some(hook) = hook {
                    hook(
                        exec.policy_mut(),
                        NesDebugView(self),
                        NesDebugEvent::Instruction(proposal.logical_address),
                        at,
                    );
                }
                exec.probe_committed(
                    &ProbeEvent::Insn {
                        master: 0,
                        pc: addr,
                        at,
                    },
                    completed_at,
                );
            }
            exec.probe(&ProbeEvent::Before {
                master: 0,
                addr,
                kind: cycle_kind(proposal),
                at,
            });
            exec.reserve(
                Resource::Global as u16,
                &Reservation {
                    master: 0,
                    seq: observe_id(proposal.id),
                    grant: Time::nes(at),
                    end: Some(Time::nes(next_end)),
                },
            );
        }
        exec.count(|c| c.masters[0].cycles += 1);
    }

    fn tick_phase3_cpu_cycle(&mut self, at: u64) {
        self.dma.tick_phase3();
        apu_stub::clock(&mut self.apu, &mut self.dma, self.board.is_put());
        self.board.m2_cycle = self.board.m2_cycle.wrapping_add(1);
        self.cart.tick_m2(self.board.m2_cycle);
        let strobe = self.cart.audio_strobe();
        self.audio.forward(strobe, self.cart.audio_sample());
        let next_put = !self.board.is_put();
        self.board.set_flag(BOARD_FLAG_IS_PUT, next_put);
        if next_put {
            self.commit_family_basic(at, self.joy.out_pending);
            self.joy.commit_out_on_put(self.config.profile);
            self.shutter.commit();
        }
    }

    fn commit_family_basic(&mut self, at: u64, pins: u8) {
        if let Some(device) = &mut self.family_basic {
            device.commit(at, self.joy.out_latched, pins);
        }
    }

    fn family_basic_port(&self, port: usize, at: u64) -> u8 {
        self.family_basic
            .as_ref()
            .map_or(0, |device| device.read(port, self.joy.out_latched, at))
    }

    fn execute_cpu_effect<'a>(
        &'a mut self,
        req: Proposal,
        at: u64,
        journal: Option<&'a mut alloc::vec::Vec<NesDebugEvent>>,
    ) -> Transfer {
        let (cpu, mut bus) = self.cpu_bus();
        bus.journal = journal;
        bus.at = at;
        cpu.effect(req.id, at, |proposal| bus.transfer(proposal))
            .expect("scheduled CPU effect")
    }

    pub(super) fn cpu_bus(&mut self) -> (&mut RicohCpu, NesCpuBus<'_>) {
        let is_put = self.board.is_put();
        (
            &mut self.cpu,
            NesCpuBus {
                wram: &mut self.wram,
                ppu: &mut self.ppu,
                apu: &mut self.apu,
                dma: &mut self.dma,
                joy: &mut self.joy,
                shutter: &mut self.shutter,
                family_basic: self.family_basic.as_ref(),
                at: self.mixer.at(),
                cart: &mut self.cart,
                cheats: &self.cheats,
                audio: &mut self.audio,
                vrc7_audio: self.vrc7_audio.as_mut(),
                ym2413_audio: self.ym2413_audio.as_mut(),
                three_d_block: self.three_d_block.as_deref_mut(),
                open_bus: &mut self.board.open_bus,
                m2_cycle: self.board.m2_cycle,
                profile: self.config.profile,
                is_put,
                journal: None,
            },
        )
    }

    #[cfg(test)]
    #[must_use]
    pub(super) fn last_audio_strobe(&self) -> Option<AudioStrobe> {
        self.audio.last
    }

    #[allow(
        clippy::too_many_lines,
        reason = "The DMA transaction and its observer events share the driven byte."
    )]
    fn step_dma_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        cpu_ticks: u64,
        hook: Option<NesDebugHook<X>>,
        faults: Option<&mut NesFaultProbe>,
    ) {
        let ppu_before = hook.map(|_| {
            let state = &self.ppu.state;
            (
                state.v & 0x3fff,
                state.oam_addr,
                state.ppudata_read_cooldown,
            )
        });
        let profile = self.config.profile;
        let mut ctx = DmaBusContext {
            expansion: [self.family_basic_port(0, at), self.family_basic_port(1, at)],
            profile,
            is_put: self.board.is_put(),
            at,
            m2_cycle: self.board.m2_cycle,
            wram: &self.wram,
            ppu: &mut self.ppu,
            apu: &mut self.apu,
            joy: &mut self.joy,
            cart: &mut self.cart,
            open_bus: &mut self.board.open_bus,
            last_audio_strobe: None,
        };
        let (outcome, bus_byte, cycle_oe) = self.dma.step_effect(&mut ctx);
        if let Some(unit) = &mut self.three_d_block
            && let Some(addr) = outcome.bus_address()
        {
            unit.tick(addr);
        }
        self.audio
            .forward(ctx.last_audio_strobe, self.cart.audio_sample());
        if let DmaStepOutcome::DmcRead(transfer) = outcome
            && transfer.address == self.apu.read_address()
        {
            self.apu.deliver_dma_byte(transfer.byte);
        }
        self.dma.finish_cycle_oe(&mut self.joy, profile, cycle_oe);
        self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, true);
        if let Some(probe) = faults {
            match outcome {
                DmaStepOutcome::OamRead { src_addr, byte } if src_addr < 0x2000 => {
                    let bus = BusAccess::new(None, src_addr, byte, GuestAccess::Read, at);
                    probe.wram_read(self, bus);
                }
                DmaStepOutcome::RepeatedRead {
                    held_addr,
                    dmc_active: true,
                    ..
                } => {
                    probe.dmc_hold(held_addr);
                }
                _ => {}
            }
        }

        if X::OBSERVED {
            let (master, addr, kind, class, written, sampled) = match outcome {
                DmaStepOutcome::RepeatedRead {
                    held_addr,
                    dmc_active,
                    ..
                } => {
                    let m = if dmc_active {
                        NES_MASTER_DMC_DMA
                    } else {
                        NES_MASTER_OAM_DMA
                    };
                    (
                        m,
                        held_addr,
                        CycleKind::Read,
                        Class::Sample,
                        0,
                        u32::from(bus_byte),
                    )
                }
                DmaStepOutcome::OamRead { src_addr, byte } => (
                    NES_MASTER_OAM_DMA,
                    src_addr,
                    CycleKind::Read,
                    Class::Sample,
                    0,
                    u32::from(byte),
                ),
                DmaStepOutcome::OamWrite { byte, .. } => (
                    NES_MASTER_OAM_DMA,
                    0x2004,
                    CycleKind::Write,
                    Class::Change,
                    u32::from(byte),
                    0,
                ),
                DmaStepOutcome::DmcRead(transfer) => (
                    NES_MASTER_DMC_DMA,
                    transfer.address,
                    CycleKind::Read,
                    Class::Sample,
                    0,
                    u32::from(transfer.byte),
                ),
                DmaStepOutcome::CpuGranted => return,
            };
            if let Some(hook) = hook {
                let event = if let DmaStepOutcome::DmcRead(transfer) = outcome {
                    NesDebugEvent::Dmc {
                        address: transfer.address,
                        value: transfer.byte,
                    }
                } else {
                    NesDebugEvent::Cpu {
                        address: addr,
                        value: bus_byte,
                        write: kind.is_write(),
                        access: None,
                    }
                };
                self.debug_after(exec, hook, at, event);
                if let Some(before) = ppu_before {
                    for event in self
                        .dma_ppu_accesses(before, addr, bus_byte, kind.is_write())
                        .into_iter()
                        .flatten()
                    {
                        self.debug_after(exec, hook, at, event);
                    }
                }
            }
            let addr32 = u32::from(addr);
            let grant = self.board.next_cpu_cycle_at.saturating_sub(cpu_ticks);
            exec.apply(
                cpu_storage(addr) as u16,
                &Apply {
                    source: SourceId::Master(master),
                    class,
                    at: Time::nes(at),
                    order: 0,
                    addr: addr32,
                    written,
                    sampled,
                    status: CycleStatus::Ok,
                },
            );
            exec.event(
                master,
                &Event::Cycle {
                    seq: observe_id(self.board.m2_cycle),
                    target: cpu_target(addr),
                    kind,
                    addr: addr32,
                    data: if kind.is_write() { written } else { sampled },
                    status: CycleStatus::Ok,
                    request: grant,
                    grant,
                    effect: at,
                    end: self.board.next_cpu_cycle_at,
                },
            );
        }
    }
}

pub(crate) struct ExpansionAudio {
    held_sample: i16,
    sunsoft5b: Option<Sunsoft5bAudio>,
    #[cfg(test)]
    last: Option<AudioStrobe>,
}

impl ExpansionAudio {
    fn for_board(cart: &NesBoard) -> Self {
        let sunsoft5b = matches!(cart, NesBoard::Fme7(board) if board.has_expansion_audio())
            .then(Sunsoft5bAudio::cold);
        Self {
            held_sample: cart.audio_sample().unwrap_or(0),
            sunsoft5b,
            #[cfg(test)]
            last: None,
        }
    }

    pub(crate) const fn held_sample(&self) -> i16 {
        self.held_sample
    }

    pub(crate) const fn sunsoft5b(&self) -> Option<&Sunsoft5bAudio> {
        self.sunsoft5b.as_ref()
    }

    pub(crate) fn set_sample(&mut self, sample: i16) {
        self.held_sample = sample;
    }

    fn reset(&mut self) {
        if let Some(unit) = &mut self.sunsoft5b {
            unit.on_console_soft_reset();
            self.held_sample = unit.audio_sample();
        } else {
            self.held_sample = 0;
        }
    }

    pub(super) fn save_sunsoft5b(&self) -> Option<Sunsoft5bState> {
        self.sunsoft5b.as_ref().map(Sunsoft5bAudio::save_state)
    }

    pub(super) fn validate_sunsoft5b(
        &self,
        state: &Sunsoft5bState,
        expansion_sample: i16,
    ) -> Result<(), StateError> {
        if self.sunsoft5b.is_some() {
            Sunsoft5bAudio::validate_state(state)?;
            let expected = scale_sunsoft5b(top_ay::AyOutput::from_channels(state.held));
            if expansion_sample != expected {
                return Err(StateError::InvalidScalar);
            }
            Ok(())
        } else if *state == Sunsoft5bState::cold() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    pub(super) fn restore(&mut self, expansion_sample: i16, state: &Sunsoft5bState) {
        if let Some(unit) = &mut self.sunsoft5b {
            unit.load_state(state)
                .expect("validated Sunsoft 5B snapshot");
            self.held_sample = unit.audio_sample();
        } else {
            self.held_sample = expansion_sample;
        }
    }

    fn forward(&mut self, strobe: Option<AudioStrobe>, sample: Option<i16>) {
        if let Some(sample) = sample {
            self.held_sample = sample;
        }
        #[cfg(test)]
        if strobe.is_some() {
            self.last = strobe;
        }
        let Some(strobe) = strobe else {
            return;
        };
        if let Some(unit) = &mut self.sunsoft5b {
            match strobe {
                AudioStrobe::WriteReg { addr, value } => {
                    unit.write_reg(addr, value);
                    self.held_sample = unit.audio_sample();
                }
                AudioStrobe::TickM2 { .. } => {
                    unit.tick_m2();
                    self.held_sample = unit.audio_sample();
                }
                AudioStrobe::Mmc5PcmRead { .. } => {}
            }
        }
    }
}

pub(super) struct NesCpuBus<'a> {
    wram: &'a mut MemBlock,
    ppu: &'a mut PpuRegs,
    apu: &'a mut ApuFrameState,
    dma: &'a mut DmaArbiter,
    joy: &'a mut JoyPortsState,
    shutter: &'a mut Shutter,
    family_basic: Option<&'a FamilyBasic>,
    at: u64,
    cart: &'a mut NesBoard,
    cheats: &'a top_cheats::Patches,
    audio: &'a mut ExpansionAudio,
    vrc7_audio: Option<&'a mut Vrc7Audio>,
    ym2413_audio: Option<&'a mut Ym2413Audio>,
    three_d_block: Option<&'a mut ThreeDBlock>,
    open_bus: &'a mut u8,
    m2_cycle: u64,
    profile: NesConsoleProfile,
    is_put: bool,
    journal: Option<&'a mut alloc::vec::Vec<NesDebugEvent>>,
}

impl NesCpuBus<'_> {
    fn transfer(&mut self, proposal: Proposal) -> u8 {
        let addr = proposal.pin_address;
        if let Some(unit) = self.three_d_block.as_deref_mut() {
            unit.tick(addr);
        }
        match proposal.direction {
            Direction::Read => self.read(addr, false),
            Direction::Write(value) => {
                self.write(addr, value);
                value
            }
        }
    }

    pub(super) fn read(&mut self, addr: u16, oam_dma: bool) -> u8 {
        if addr == 0x4015 && !oam_dma {
            // Internal APU read preserves the external data latch (S-NES-SYS §1).
            let status = self.apu.read_status(*self.open_bus, self.is_put);
            self.dma.finish_cycle_oe(self.joy, self.profile, 0);
            return status;
        }

        self.cart
            .observe_cpu(addr, CpuBusOp::Read, *self.open_bus, self.m2_cycle);
        let mut cycle_oe = 0u8;
        let value = match addr {
            0x0000..=0x1fff => self.wram.get(usize::from(addr & 0x07ff)).unwrap_or(0),
            0x2000..=0x3fff => self.ppu_port(addr, Direction::Read),
            0x4016 | 0x4017 if !oam_dma => {
                let port = usize::from(addr == 0x4017);
                let frame_ordinal = self.ppu.state.frame_count;
                let byte = if contiguous_controller_oe(self.profile) {
                    cycle_oe = 1u8 << port;
                    sample_joy_port_no_shift_at(
                        self.joy,
                        port,
                        self.profile,
                        *self.open_bus,
                        self.at,
                        frame_ordinal,
                    )
                } else {
                    self.joy.read_port_at(
                        port,
                        self.profile,
                        *self.open_bus,
                        self.at,
                        frame_ordinal,
                    )
                };
                byte | self
                    .family_basic
                    .map_or(0, |device| device.read(port, self.joy.out_latched, self.at))
            }
            0x4000..=0x401f => *self.open_bus,
            0x4020..=0xffff => {
                let read = self.cart.read_cpu(addr, *self.open_bus, self.m2_cycle);
                let strobe = self.cart.audio_strobe();
                self.audio.forward(strobe, self.cart.audio_sample());
                let rom_start = if self.cart.fds().is_some() {
                    0xe000
                } else {
                    0x8000
                };
                top_nes::game_genie::intercept_cpu_read(
                    rom_start,
                    self.cheats,
                    addr,
                    read,
                    *self.open_bus,
                )
            }
        };
        *self.open_bus = value;
        self.dma.finish_cycle_oe(self.joy, self.profile, cycle_oe);
        value
    }

    pub(super) fn write(&mut self, addr: u16, value: u8) {
        self.cart
            .observe_cpu(addr, CpuBusOp::Write, value, self.m2_cycle);
        *self.open_bus = value;
        match addr {
            0x0000..=0x1fff => {
                let written = self.wram.set(usize::from(addr & 0x07ff), value);
                debug_assert!(written);
            }
            0x2000..=0x3fff => {
                self.ppu_port(addr, Direction::Write(value));
            }
            0x4014 => self.dma.arm_oam(value),
            0x4015 => {
                self.apu.write_reg(addr, value, self.is_put);
                // Retain the arbiter-side disable path for scripted DMC requesters.
                if (value & 0x10) == 0 {
                    self.dma.schedule_dmc_disable(self.is_put);
                } else {
                    self.dma.cancel_dmc_disable();
                }
            }
            0x4016 => {
                self.joy.write_4016(value);
                self.shutter.write_pending = true;
            }
            0x4000..=0x4013 | 0x4017 => self.apu.write_reg(addr, value, self.is_put),
            0x4018..=0x401f => {}
            0x4020..=0xffff => {
                let strobe = self.cart.write_cpu(addr, value, self.m2_cycle);
                if let (Some(vrc7), Some(strobe)) = (self.vrc7_audio.as_deref_mut(), strobe) {
                    vrc7.write_strobe(strobe);
                }
                if let (Some(ym2413), Some(strobe)) = (self.ym2413_audio.as_deref_mut(), strobe) {
                    ym2413.write_strobe(strobe);
                }
                let sample = self
                    .vrc7_audio
                    .as_deref()
                    .map(Vrc7Audio::held_sample)
                    .or_else(|| self.ym2413_audio.as_deref().map(Ym2413Audio::held_sample))
                    .or_else(|| self.cart.audio_sample());
                self.audio.forward(strobe, sample);
            }
        }
        self.dma.finish_cycle_oe(self.joy, self.profile, 0);
    }
    fn ppu_port(&mut self, addr: u16, action: Direction) -> u8 {
        let timing = self.profile.timing();
        if let Some(journal) = self.journal.as_deref_mut() {
            return ppu_register_effect(
                self.ppu,
                self.cart,
                self.m2_cycle,
                timing,
                addr,
                action,
                journal,
            );
        }
        match action {
            Direction::Read => self
                .ppu
                .read_reg_on_bus(addr, timing, self.cart, self.m2_cycle),
            Direction::Write(value) => {
                self.ppu
                    .write_reg_on_bus(addr, value, timing, self.cart, self.m2_cycle);
                value
            }
        }
    }
}

const fn cycle_kind(proposal: Proposal) -> CycleKind {
    match (proposal.kind, proposal.direction) {
        (AccessKind::Opcode | AccessKind::DiscardedOpcode, _) => CycleKind::Fetch,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "wrapping 32-bit observer bus sequence token"
)]
const fn observe_id(id: u64) -> u32 {
    id as u32
}

const fn cpu_target(addr: u16) -> u16 {
    match addr {
        0x0000..=0x1fff => 0,
        0x2000..=0x3fff => 1,
        0x4000..=0x401f => 2,
        0x4020..=0xffff => 3,
    }
}

const fn cpu_storage(addr: u16) -> Storage {
    match addr {
        0x0000..=0x1fff => Storage::WorkRam,
        0x2000..=0x3fff => Storage::VdpPort,
        0x4000..=0x401f => Storage::BoardLatches,
        0x4020..=0xffff => Storage::Cartridge,
    }
}

struct ZapperBeamTap<'a, S> {
    inner: &'a mut S,
    /// Pixel the PPU drove, which is what a light gun sees.
    pixel: Option<av::PixelCode>,
    /// Pixel shown to the host in its place.
    overlay: Option<av::PixelCode>,
}

impl<S: av::FrameSink> av::FrameSink for ZapperBeamTap<'_, S> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.pixel = codes.first().copied().or(self.pixel);
        let codes = self.overlay.as_ref().map_or(codes, core::slice::from_ref);
        self.inner.span(span, codes);
    }

    // The light gun looks at the first view.
    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        let mut codes = codes;
        if view == av::ViewId::FIRST {
            self.pixel = codes.first().copied().or(self.pixel);
            codes = self.overlay.as_ref().map_or(codes, core::slice::from_ref);
        }
        self.inner.view_span(view, origin, span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        self.inner.pcm(batch);
    }
}

struct PcmOutput<'a, V>(&'a mut V);

impl<V: av::FrameSink> AudioSink for PcmOutput<'_, V> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        self.0.pcm(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::ZapperBeamTap;
    use crate::av::assert_forwards_views;

    #[test]
    fn the_beam_tap_forwards_views() {
        // An overlay replaces the first view's pixel on purpose.
        assert_forwards_views(|inner, produce| {
            produce(&mut ZapperBeamTap {
                inner,
                pixel: None,
                overlay: None,
            });
        });
    }
}
