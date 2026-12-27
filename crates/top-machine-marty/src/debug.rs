// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free inspection and observed execution for the Marty debugger.
//!
//! Peek methods never advance time, modify the TLB, update page-table accessed
//! or dirty bits, or clear interrupt/status latches.
//!
//! [`Machine::run_observed`] runs the exact same step and board schedule as
//! [`Machine::run`], adding optional pre-step, bus-access, and post-step
//! callbacks without altering guest timing or savestate layout.
//!
//! System table reads use the same SX cycles as the processor. Each aligned
//! word fits in one page, even when the operand spans two pages. Page entries
//! themselves are aligned physical doublewords (official, Intel 80386
//! Programmer's Reference Manual, pp. 5-7–5-11). See the bus split and wave
//! memory lane in `crates/top-i386/src/bus.rs:105–131` (U-4721) and
//! `crates/top-marty/src/lib.rs:87–91` (single-source).

use top_i386::regs::ADDRESS_MASK;
use top_i386::translate::{PeekTranslation, peek_translate};
use top_i386::{Cpu, Event, Purpose};
pub use top_i386::{descriptor, paging};
use top_marty::cd::Cd;
use top_marty::dma::Dma;
pub use top_marty::dma::translate as dma_address;
pub use top_marty::floppy::{Floppy, Medium};
use top_marty::fm::Fm;
use top_marty::interrupt::Interrupts;
use top_marty::map::Region;
use top_marty::pcm::Pcm;
use top_marty::port::{self, Device};
use top_marty::sound;
use top_marty::sprite::Sprites;
use top_marty::timers;
pub use top_marty::video::layer::Format;
use top_marty::video::{access, crtc::Crtc, field::Beam, output::Output, planes::Planes};
use top_mb87078::{Channel, State as VolumeState};
use top_state::Stateful;

use crate::board::{Cycles, Sink};
use crate::machine::{Fault, Machine, Stopped};
use crate::processor::Access;
use crate::step::{Board as StepBoard, Progress};

/// Immutable video devices at the same tick used by [`Machine::peek_port`].
/// The beam follows the television field even before the first CRTC start.
pub struct VideoPeek<'a> {
    pub now: u64,
    pub beam: Beam,
    pub crtc: &'a Crtc,
    pub output: &'a Output,
    pub mask: &'a access::WriteMask,
    pub planes: &'a Planes,
    pub sprites: &'a Sprites,
    pub sprite_limit_off: bool,
}

/// Sound devices at the last board tick, including channels hidden by
/// write-only registers and the current volume selectors.
pub struct SoundPeek<'a> {
    pub now: u64,
    pub fm: &'a Fm,
    pub pcm: &'a Pcm,
    pub volumes: [VolumePeek; 2],
}

/// All four latches and effective gains of one electronic volume.
pub struct VolumePeek {
    pub state: VolumeState,
    pub gains: [u16; 4],
}

/// Devices on the two drive paths and the lines they share with the board.
pub struct IoPeek<'a> {
    pub now: u64,
    pub cd: &'a Cd,
    pub floppy: Option<&'a Floppy>,
    pub channels: &'a timers::ChannelTimers,
    pub interval: &'a timers::IntervalTimer,
    pub dma: &'a Dma,
    pub next_dma_unit: Option<u64>,
    pub interrupts: &'a Interrupts,
}

/// One completed bus cycle reported to a [`DebugObserver`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessEvent {
    Read {
        address: u32,
        /// Exact linear address of the cycle when translated from one.
        linear: Option<u32>,
        word: bool,
        value: u16,
        purpose: Purpose,
        at: u64,
    },
    Write {
        address: u32,
        /// Exact linear address of the cycle when translated from one.
        linear: Option<u32>,
        word: bool,
        value: u16,
        purpose: Purpose,
        at: u64,
    },
    PortIn {
        port: u16,
        word: bool,
        value: u16,
        at: u64,
    },
    PortOut {
        port: u16,
        word: bool,
        value: u16,
        at: u64,
    },
}

/// Callback sink for [`Machine::run_observed`].
pub trait DebugObserver {
    /// Whether [`Self::before_step`] and [`Self::after_step`] need the
    /// side-effect-free physical address of `CS:EIP` (translated through the
    /// TLB and page tables when paging is enabled).
    fn wants_physical_pc(&self) -> bool {
        false
    }

    /// Called at each instruction boundary before the step executes. Return
    /// `true` to stop at `boundary` before executing the instruction.
    ///
    /// `reset_pending` is true when a board-requested processor reset will
    /// replace the processor state before executing at `boundary`.
    fn before_step(
        &mut self,
        _cpu: &Cpu,
        _boundary: u64,
        _physical_pc: Option<u32>,
        _reset_pending: bool,
    ) -> bool {
        false
    }

    /// Called after each new bus access reaches the board (never for replayed
    /// accesses of an open step). Return `true` to stop immediately at
    /// `at + 1` with the triggering call recorded (ADR-0055 §5).
    fn on_access(&mut self, _event: AccessEvent) -> bool {
        false
    }

    /// Called after a step completes. Return `true` to stop at `boundary`.
    fn after_step(
        &mut self,
        _cpu: &Cpu,
        _event: Event,
        _boundary: u64,
        _physical_pc: Option<u32>,
    ) -> bool {
        false
    }
}

/// Reason [`Machine::run_observed`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunDebugStop {
    /// Reached the exclusive target tick without an observer stop.
    Target,
    /// Stopped because the observer requested a break at [`Machine::time`].
    Observer,
}

struct ObservedCycles<'a, S, O> {
    inner: Cycles<'a, S>,
    observer: &'a mut O,
    last_call: Option<u64>,
    stop_target: Option<u64>,
}

impl<S: Sink, O: DebugObserver> StepBoard<Access> for ObservedCycles<'_, S, O> {
    fn grant(&mut self, access: Access, at: u64, target: u64) -> Option<u64> {
        self.inner.grant(access, at, target)
    }

    fn call(&mut self, access: Access, at: u64) -> crate::step::Answer {
        self.call_linear(access, None, at)
    }

    fn call_linear(&mut self, access: Access, linear: Option<u32>, at: u64) -> crate::step::Answer {
        self.last_call = Some(self.last_call.map_or(at, |prev| prev.max(at)));
        let answer = self.inner.call(access, at);
        let event = match access {
            Access::Read {
                address,
                word,
                purpose,
            } => Some(AccessEvent::Read {
                address,
                linear,
                word,
                value: answer.value,
                purpose,
                at,
            }),
            Access::Write {
                address,
                value,
                word,
                purpose,
            } => Some(AccessEvent::Write {
                address,
                linear,
                word,
                value,
                purpose,
                at,
            }),
            Access::PortIn { port, word } => Some(AccessEvent::PortIn {
                port: port as u16,
                word,
                value: answer.value,
                at,
            }),
            Access::PortOut { port, value, word } => Some(AccessEvent::PortOut {
                port: port as u16,
                word,
                value,
                at,
            }),
            Access::Hold { .. } | Access::Acknowledge { .. } => None,
        };
        if let Some(event) = event
            && self.observer.on_access(event)
        {
            self.stop_target = Some(at.saturating_add(1));
        }
        answer
    }

    fn stop_after(&mut self) -> bool {
        self.stop_target.is_some()
    }
}

impl Machine {
    /// Last grid tick seen by the board devices.
    const fn board_now(&self) -> u64 {
        self.reached.saturating_sub(1)
    }

    /// Whether the current cut falls inside an open (partially executed) step.
    #[must_use]
    pub const fn is_open_step(&self) -> bool {
        self.steps.is_open()
    }

    /// All fitted main RAM, including memory under the low windows.
    #[must_use]
    pub fn main_ram(&self) -> &[u8] {
        self.board.memory.volatile()[0].bytes()
    }

    /// Sprite RAM (128 KiB).
    #[must_use]
    pub fn sprite_ram(&self) -> &[u8] {
        self.board.memory.volatile()[1].bytes()
    }

    /// Battery-backed settings RAM (8 KiB).
    #[must_use]
    pub fn settings_ram(&self) -> &[u8] {
        self.board.memory.battery_backed()[0].bytes()
    }

    /// Battery-backed backup RAM (24 KiB).
    #[must_use]
    pub fn backup_ram(&self) -> &[u8] {
        self.board.memory.battery_backed()[1].bytes()
    }

    /// Video memory (512 KiB).
    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.board.video.vram.bytes()
    }

    /// Sample the beam and borrow the video devices without running them.
    #[must_use]
    pub const fn peek_video(&self) -> VideoPeek<'_> {
        let video = &self.board.video;
        let now = self.board_now();
        VideoPeek {
            now,
            beam: Beam::at(now),
            crtc: &video.crtc,
            output: &video.output,
            mask: &video.mask,
            planes: &video.planes,
            sprites: &video.sprites,
            sprite_limit_off: video.sprite_limit_off,
        }
    }

    /// Inspect sound without running a slot, reading a latch or selecting
    /// a different channel on either volume chip.
    #[must_use]
    pub fn peek_sound(&self) -> SoundPeek<'_> {
        SoundPeek {
            now: self.board_now(),
            fm: &self.board.fm,
            pcm: &self.board.pcm,
            volumes: self.board.mixer.volumes().each_ref().map(|chip| {
                let mut state = VolumeState::RESET;
                chip.save_scalars(&mut state);
                VolumePeek {
                    state,
                    gains: Channel::ALL.map(|channel| chip.gain(channel)),
                }
            }),
        }
    }

    /// Borrow the devices at the last board tick, including inside a step.
    #[must_use]
    pub fn peek_io(&self) -> IoPeek<'_> {
        let board = &self.board;
        IoPeek {
            now: self.board_now(),
            cd: &board.cd,
            floppy: board.floppy(),
            channels: &board.channels,
            interval: &board.interval,
            dma: &board.dma,
            next_dma_unit: board.bus.next_unit(),
            interrupts: &board.interrupts,
        }
    }

    /// PCM wave memory (64 KiB), independent of bank and playback.
    #[must_use]
    pub fn wave_ram(&self) -> &[u8] {
        self.board.pcm.wave().bytes()
    }

    /// Read the FM-R text/kanji/buzzer register at an offset from `CFF80h`
    /// without side effects.
    fn peek_text_register(&self, offset: u16) -> u8 {
        let board = &self.board;
        let readback = board.video.output.readback();
        match offset {
            0x14..=0x17 | 0x19 | 0x1c..=0x1e => board.memory.peek_font_register(offset, readback),
            0x18 => board.channels.peek(timers::BUZZER_SWITCH),
            // Quirk 91.
            0x20 => 0,
            _ => board
                .video
                .planes
                .read_register(offset, self.board_now(), readback),
        }
    }

    /// Side-effect-free read of a byte on the 24-bit physical address bus.
    #[must_use]
    pub fn peek_memory(&self, address: u32) -> u8 {
        let address = address & ADDRESS_MASK;
        let board = &self.board;
        board
            .memory
            .peek_byte(address, |location| match location.region {
                Region::VramPlanes => {
                    board
                        .video
                        .planes
                        .read(&board.video.vram, location.offset, false) as u8
                }
                Region::IcCard => board.card.read(location.offset, false, None) as u8,
                Region::WaveRam => board.pcm.read_wave(location.offset as u16),
                Region::TextRegisters => self.peek_text_register(location.offset as u16),
                _ => access::locate(location).map_or(0xff, |place| {
                    access::read(&board.video.vram, place, false) as u8
                }),
            })
    }

    /// Side-effect-free read of a 16-bit I/O port.
    #[must_use]
    pub fn peek_port(&self, port: u16) -> u8 {
        let board = &self.board;
        let now = self.board_now();
        match port::decode_for(board.model(), port) {
            Device::PicMaster | Device::PicSlave => board.interrupts.peek(port),
            Device::FreeRunCounter => timers::free_run(port, now),
            Device::Wait => timers::WAIT_READ,
            Device::Rtc => board.rtc.read(port),
            // Quirk 91.
            Device::Resolution => 0xfe,
            Device::Video | Device::Sprite | Device::Palette => board.video.peek_port(port, now),
            Device::IcCard => board.card.peek_port(port, None),
            Device::Pad => board.pads.read(port),
            Device::VideoInterrupt if port == 0x05c8 => board.memory.peek_text_written(),
            Device::VideoInterrupt => 0xff,
            Device::TextRegisters => self.peek_text_register(port::text_register(port)),
            Device::TimerLow | Device::TimerHigh | Device::TimerControl => {
                board.channels.peek(port)
            }
            Device::IntervalTimer => board.interval.peek(port),
            Device::Dma => board.dma.peek(port),
            Device::Floppy => board.floppy().map_or(0xff, |floppy| floppy.peek(port)),
            Device::Cd => board.cd.peek(port),
            Device::Sound => match port {
                0x04d8..=0x04de => board.fm.peek(port),
                0x04e9 => sound::cause(&board.fm, &board.pcm),
                0x04ea | 0x04eb | 0x04f0..=0x04f8 => board.pcm.peek(port),
                _ => board.mixer.peek(port),
            },
            Device::Keyboard => board.keyboard.peek(port),
            Device::Reset
            | Device::Capability
            | Device::MachineId
            | Device::SerialId
            | Device::Mapping
            | Device::Latch
            | Device::Expansion
            | Device::SettingsRam
            | Device::Open => board.system.peek(port, now, &board.memory).unwrap_or(0xff),
        }
    }

    /// Side-effect-free 16-bit bus word read matching `Memory::read` lane
    /// rules (wave RAM sits on the low byte lane, quirk 12).
    fn peek_bus_word(&self, address: u32) -> u16 {
        let address = address & ADDRESS_MASK;
        let low = self.peek_memory(address);
        let region = self.board.memory.decode(address).region;
        let high = if region == Region::WaveRam {
            0
        } else {
            self.peek_memory(address.wrapping_add(1))
        };
        u16::from_le_bytes([low, high])
    }

    /// Read the aligned physical page directory or table entry containing
    /// `address`, with the same word lanes as a processor page walk.
    #[must_use]
    pub fn peek_page_entry(&self, address: u32) -> u32 {
        let at = address & !3;
        u32::from(self.peek_bus_word(at)) | (u32::from(self.peek_bus_word(at + 2)) << 16)
    }

    /// Translate a 32-bit linear address without side effects, masking any
    /// resulting physical address to the 24-bit 80386SX bus.
    #[must_use]
    pub fn peek_translate(&self, linear: u32) -> PeekTranslation {
        let mut translated = peek_translate(
            &self.processor().registers,
            self.processor().tlb(),
            linear,
            |at| self.peek_page_entry(at),
        );
        translated.physical = translated.physical.map(|addr| addr & ADDRESS_MASK);
        translated
    }

    /// Side-effect-free read of a byte at a 32-bit linear address.
    #[must_use]
    pub fn peek_linear(&self, linear: u32) -> Option<u8> {
        let physical = self.peek_translate(linear).physical?;
        Some(self.peek_memory(physical))
    }

    /// Read a system table field through the current mapping. A narrow
    /// field is a zero-extended word, a wide field a doubleword. An absent
    /// page anywhere in the operand leaves the whole field unavailable.
    #[must_use]
    pub fn peek_system_field(&self, linear: u32, wide: bool) -> Option<u32> {
        let mut value = 0;
        for cycle in top_i386::cycles(linear, if wide { 4 } else { 2 }) {
            let physical = self.peek_translate(cycle.address).physical?;
            let part = if cycle.word {
                u32::from(self.peek_bus_word(physical))
            } else {
                u32::from(self.peek_memory(physical))
            };
            value |= part << (8 * cycle.address.wrapping_sub(linear));
        }
        Some(value)
    }

    /// Side-effect-free physical address of `CS:EIP`, if mapped.
    fn peek_pc_physical(&self) -> Option<u32> {
        let r = &self.steps.processor().registers;
        let linear = r.seg[top_i386::Seg::Cs as usize].base.wrapping_add(r.eip);
        self.peek_translate(linear).physical
    }

    /// Whether a closed cut at `boundary` satisfies `State::fits`
    /// (`boundary >= reached`), `Bus::validate` (`bus.allowed <= boundary - 1`),
    /// and exclusive-target parity with ordinary `Machine::run`
    /// (`last_call < boundary`).
    const fn can_stop_closed(&self, boundary: u64, last_call: Option<u64>) -> bool {
        let after_allowed =
            (self.reached == 0 && boundary == 0) || boundary > self.board.bus.allowed();
        let after_call = match last_call {
            Some(last) => boundary > last,
            None => true,
        };
        boundary >= self.reached && after_allowed && after_call
    }

    /// Earliest exclusive cut at or after `boundary` that is strictly past both
    /// `bus.allowed()` and `last_call`, clamped to `target`.
    fn next_valid_cut(&self, boundary: u64, last_call: Option<u64>, target: u64) -> u64 {
        let floor = self
            .board
            .bus
            .allowed()
            .max(last_call.unwrap_or(0))
            .max(boundary.saturating_sub(1));
        floor.saturating_add(1).max(self.reached).min(target)
    }

    /// Advance the board through `stop_at - 1` and publish `self.reached = stop_at`.
    fn finish_stop(&mut self, stop_at: u64, sink: &mut impl Sink) {
        if stop_at > self.reached {
            self.board.finish(stop_at - 1, sink);
            self.reached = stop_at;
        }
    }

    /// Stop at `boundary` if it is a valid closed cut; otherwise advance to the
    /// earliest valid exclusive cut (`next_valid_cut`) using `ObservedCycles`
    /// so watchpoints are never silently consumed. A zero-call prefetched
    /// instruction is parked open at `boundary` only when its own completion
    /// boundary is already at or past `park_at`, guaranteeing that resuming
    /// from `park_at` matches ordinary `Machine::run(park_at)` and can never
    /// issue an unrecorded call before `self.from` (`Defect::Backwards`).
    fn park_stop(
        &mut self,
        boundary: u64,
        mut last_call: Option<u64>,
        target: u64,
        sink: &mut impl Sink,
        observer: &mut impl DebugObserver,
    ) -> Result<u64, Stopped> {
        if self.can_stop_closed(boundary, last_call) {
            self.finish_stop(boundary, sink);
            return Ok(0);
        }
        let park_at = self.next_valid_cut(boundary, last_call, target);
        let mut extra = 0;
        while self.steps.boundary().is_none_or(|next| next < park_at) {
            let at = self.steps.boundary().unwrap_or(0).max(self.reached);
            let stopped = |fault| Stopped { at, fault };
            let level = self
                .steps
                .boundary()
                .is_some_and(|next| self.look(next, sink));
            let before_cpu = *self.steps.processor();
            let before_state = self.steps.state();
            let was_open = self.steps.is_open();
            let prev_call = last_call;
            let mut cycles = ObservedCycles {
                inner: Cycles {
                    board: &mut self.board,
                    sink,
                },
                observer,
                last_call,
                stop_target: None,
            };
            let progress = self.steps.run(level, self.reached, park_at, &mut cycles);
            last_call = cycles.last_call;
            let made_new_call = last_call != prev_call;
            let stop_target = cycles.stop_target;
            match progress.map_err(|defect| stopped(Fault::Defect(defect)))? {
                Progress::Open => {
                    if let Some(stop_at) = stop_target {
                        self.finish_stop(stop_at.min(park_at), sink);
                        return Ok(extra);
                    }
                    break;
                }
                Progress::Complete(event) => {
                    if !made_new_call && !was_open && self.steps.state().boundary() >= park_at {
                        self.steps.restore(before_cpu, before_state.opened(level));
                        break;
                    }
                    extra += 1;
                    match event {
                        Event::Instruction | Event::Interrupt(_) => {}
                        Event::Halted => self.steps.rest_until(self.board.wake().min(park_at)),
                        Event::Shutdown => self.board.shut_down(),
                        Event::Missing(feature) => return Err(stopped(Fault::Missing(feature))),
                    }
                }
            }
        }
        self.finish_stop(park_at, sink);
        Ok(extra)
    }

    /// Run until `target` or until `observer` requests a stop. Returns the
    /// reason the run ended.
    ///
    /// When a step completes with a posted write or hold release at or past
    /// its retirement tick, [`Self::park_stop`] advances to the earliest valid
    /// exclusive cut so savestates always satisfy `State::fits` and
    /// `Bus::validate` and match ordinary `Machine::run` parity. Access stops
    /// land at `access_tick + 1` (ADR-0055 §5) with the step open.
    ///
    /// # Errors
    /// The machine hit a missing processor feature or an emulator defect.
    pub fn run_observed(
        &mut self,
        target: u64,
        sink: &mut impl Sink,
        observer: &mut impl DebugObserver,
    ) -> Result<(RunDebugStop, u64), Stopped> {
        let mut completed = 0;
        let mut last_call: Option<u64> = None;
        if target <= self.reached {
            return Ok((RunDebugStop::Target, completed));
        }
        while self
            .steps
            .boundary()
            .is_none_or(|boundary| boundary < target)
        {
            if let Some(boundary) = self.steps.boundary() {
                let physical_pc = observer
                    .wants_physical_pc()
                    .then(|| self.peek_pc_physical())
                    .flatten();
                let reset_pending = self.board.system.reset_pending();
                if observer.before_step(
                    self.steps.processor(),
                    boundary,
                    physical_pc,
                    reset_pending,
                ) {
                    completed += self.park_stop(boundary, last_call, target, sink, observer)?;
                    return Ok((RunDebugStop::Observer, completed));
                }
            }
            let at = self.steps.boundary().unwrap_or(0).max(self.reached);
            let stopped = |fault| Stopped { at, fault };
            let level = self
                .steps
                .boundary()
                .is_some_and(|boundary| self.look(boundary, sink));
            let mut cycles = ObservedCycles {
                inner: Cycles {
                    board: &mut self.board,
                    sink,
                },
                observer,
                last_call,
                stop_target: None,
            };
            let progress = self.steps.run(level, self.reached, target, &mut cycles);
            last_call = cycles.last_call;
            let stop_target = cycles.stop_target;
            match progress.map_err(|defect| stopped(Fault::Defect(defect)))? {
                Progress::Open => {
                    if let Some(stop_at) = stop_target {
                        self.finish_stop(stop_at.min(target), sink);
                        return Ok((RunDebugStop::Observer, completed));
                    }
                    break;
                }
                Progress::Complete(event) => {
                    completed += 1;
                    match event {
                        Event::Instruction | Event::Interrupt(_) => {}
                        Event::Halted => self.steps.rest_until(self.board.wake().min(target)),
                        Event::Shutdown => self.board.shut_down(),
                        Event::Missing(feature) => return Err(stopped(Fault::Missing(feature))),
                    }
                    let end_boundary = self.steps.boundary().unwrap_or(target).min(target);
                    let end_phys_pc = (observer.wants_physical_pc()
                        && matches!(event, Event::Instruction | Event::Interrupt(_)))
                    .then(|| self.peek_pc_physical())
                    .flatten();
                    if observer.after_step(self.steps.processor(), event, end_boundary, end_phys_pc)
                    {
                        completed +=
                            self.park_stop(end_boundary, last_call, target, sink, observer)?;
                        return Ok((RunDebugStop::Observer, completed));
                    }
                }
            }
        }
        self.finish_stop(target, sink);
        Ok((RunDebugStop::Target, completed))
    }
}
