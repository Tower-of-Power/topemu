// SPDX-License-Identifier: MPL-2.0
//! `NesMachine`: Ricoh 6502 (`RP2A03` / `RP2A07`), 2 KiB WRAM, PPU register
//! shell, APU frame-counter/OAM-DMA stub, controller I/O, NROM cartridge, and
//! the half-master tick scheduler (ADR-0029 §4, `S-NES-SYS` §§1–6).

use core::fmt;

use top_6502::{
    AccessKind, BusError, Cpu, DebugPokeError, DebugRegister, Direction, Lines, Proposal,
    Registers, Rp2a03, Rp2a07, Snapshot as CpuSnapshot, Timing, Transfer,
};
use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Event, InputKind, ProbeEvent, Reservation, Size, SourceId,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::Time;

use super::{
    AudioStrobe, CpuBusOp, NesBoard, NesBoardTrait,
    apu_stub::{
        ApuFrameState, OAM_DMA_ALIGN, OAM_DMA_IDLE, OAM_DMA_PENDING, OAM_DMA_READ, OAM_DMA_WRITE,
    },
    joy::JoyPortsState,
    nrom::{NromCart, NromLoadError},
    ppu_regs::PpuRegs,
    profile::{NesConfig, NesConsoleProfile},
};
use crate::exec::{Exec, Execution, Resource, Storage};

pub(crate) const BOARD_MEM_PATH: [u8; 4] = [0, 0, 0, 0];
pub(crate) const WRAM_KEY: u8 = 1;
pub(crate) const WRAM_LEN: usize = 2 * 1024;

const BOARD_FLAG_IS_PUT: u8 = 1 << 0;
const BOARD_FLAG_SAMPLE_TAKEN: u8 = 1 << 1;
const BOARD_FLAG_EFFECT_TAKEN: u8 = 1 << 2;
const BOARD_FLAG_HELD_CYCLE: u8 = 1 << 3;

/// Closed enum over the two Ricoh 6502 CPU silicon profiles (`ADR-0029` §1.1).
pub enum RicohCpu {
    /// NTSC `RP2A03` and Dendy `UA6527P` profile.
    Rp2a03(Cpu<Rp2a03>),
    /// PAL `RP2A07` profile.
    Rp2a07(Cpu<Rp2a07>),
}

impl RicohCpu {
    /// Construct a cold-boot Ricoh CPU with `S = $00`, `A = X = Y = 0`, and
    /// `RES` pulsed so the first seven CPU cycles execute the hardware reset
    /// sequence (`S = $FD`, `I = 1`, vector `$FFFC/$FFFD`; `S-NES-SYS` §6).
    #[must_use]
    pub fn cold(profile: NesConsoleProfile) -> Self {
        let mut cpu = if profile.is_pal_cpu() {
            Self::Rp2a07(Cpu::<Rp2a07>::new(Registers::ZERO))
        } else {
            Self::Rp2a03(Cpu::<Rp2a03>::new(Registers::ZERO))
        };
        cpu.reset(true);
        cpu.reset(false);
        cpu
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        match self {
            Self::Rp2a03(cpu) => cpu.registers(),
            Self::Rp2a07(cpu) => cpu.registers(),
        }
    }

    #[must_use]
    pub fn proposal(&self) -> Option<Proposal> {
        match self {
            Self::Rp2a03(cpu) => cpu.proposal(),
            Self::Rp2a07(cpu) => cpu.proposal(),
        }
    }

    #[must_use]
    pub fn in_flight(&self) -> Option<(Proposal, u64, Timing)> {
        match self {
            Self::Rp2a03(cpu) => cpu.in_flight(),
            Self::Rp2a07(cpu) => cpu.in_flight(),
        }
    }

    /// Record a denied pre-grant hold on an eligible read proposal.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the request is not pending or not hold-eligible.
    pub fn hold(&mut self, id: u64, lines: Lines) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.hold(id, lines),
            Self::Rp2a07(cpu) => cpu.hold(id, lines),
        }
    }

    /// Grant the pending proposal with board-resolved `sample`, `effect`, and `end` edges.
    ///
    /// # Errors
    /// Propagates [`BusError`] on mismatched request ID or invalid timing.
    pub fn grant(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.grant(id, at, timing),
            Self::Rp2a07(cpu) => cpu.grant(id, at, timing),
        }
    }

    /// Sample interrupt lines at the cycle's `sample` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the sample is not due or already taken.
    pub fn sample(&mut self, id: u64, at: u64, lines: Lines) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.sample(id, at, lines),
            Self::Rp2a07(cpu) => cpu.sample(id, at, lines),
        }
    }

    /// Execute the single bus transfer strobe at the cycle's `effect` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the effect is not due or already applied.
    pub fn effect(
        &mut self,
        id: u64,
        at: u64,
        apply: impl FnOnce(Proposal) -> u8,
    ) -> Result<Transfer, BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.effect(id, at, apply),
            Self::Rp2a07(cpu) => cpu.effect(id, at, apply),
        }
    }

    /// Complete the granted cycle at its exclusive `end` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if sample/effect are incomplete or `end` is not due.
    pub fn complete(&mut self, id: u64, at: u64) -> Result<u64, BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.complete(id, at),
            Self::Rp2a07(cpu) => cpu.complete(id, at),
        }
    }

    pub fn reset(&mut self, asserted: bool) {
        match self {
            Self::Rp2a03(cpu) => cpu.reset(asserted),
            Self::Rp2a07(cpu) => cpu.reset(asserted),
        }
    }

    #[must_use]
    pub fn jammed(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.jammed(),
            Self::Rp2a07(cpu) => cpu.jammed(),
        }
    }

    #[must_use]
    pub fn at_instruction_boundary(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.at_instruction_boundary(),
            Self::Rp2a07(cpu) => cpu.at_instruction_boundary(),
        }
    }

    #[must_use]
    pub fn debug_between_instructions(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.debug_between_instructions(),
            Self::Rp2a07(cpu) => cpu.debug_between_instructions(),
        }
    }

    /// Poke a CPU register between instructions (debugger / `nestest` `$C000` entry).
    ///
    /// # Errors
    /// Propagates [`DebugPokeError`] when not between instructions or out of range.
    pub fn debug_poke(
        &mut self,
        register: DebugRegister,
        value: u32,
    ) -> Result<(), DebugPokeError> {
        match self {
            Self::Rp2a03(cpu) => cpu.debug_poke(register, value),
            Self::Rp2a07(cpu) => cpu.debug_poke(register, value),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> CpuSnapshot {
        match self {
            Self::Rp2a03(cpu) => cpu.snapshot(),
            Self::Rp2a07(cpu) => cpu.snapshot(),
        }
    }

    /// Restore a validated CPU snapshot matching this Ricoh profile.
    ///
    /// # Errors
    /// Propagates [`StateError`] on profile mismatch or invalid continuation.
    pub fn restore(&mut self, snapshot: &CpuSnapshot) -> Result<(), StateError> {
        match self {
            Self::Rp2a03(cpu) => cpu.restore(snapshot),
            Self::Rp2a07(cpu) => cpu.restore(snapshot),
        }
    }
}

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NesPowerOnError {
    /// Invalid boot configuration (such as an out-of-range PPU alignment offset).
    InvalidConfig,
    /// Cartridge image failed NROM validation.
    Cart(NromLoadError),
    /// State container rejected the machine layout.
    State(StateError),
}

impl fmt::Display for NesPowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidConfig => f.write_str("invalid NES boot configuration"),
            Self::Cart(err) => err.fmt(f),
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
            next_ppu_dot_at: u64::from(config.initial_ppu_alignment),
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
    pub(crate) joy: JoyPortsState,
    pub(crate) cart: NesBoard,
    audio: ExpansionAudio,
    pub(crate) board: NesBoardScalars,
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
        if !config.valid() {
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
        Ok(Self {
            config,
            cpu: RicohCpu::cold(config.profile),
            wram,
            ppu,
            apu: ApuFrameState::cold(),
            joy: JoyPortsState::cold(),
            cart,
            audio: ExpansionAudio {
                #[cfg(test)]
                last: None,
            },
            board: NesBoardScalars::cold(config),
        })
    }

    /// Apply a console warm reset (`S-NES-SYS` §6).
    ///
    /// Preserves 2 KiB WRAM, resets CPU and APU (preserving `$4017` mode bit 7),
    /// and resets the PPU only on profiles whose reset button is wired to the PPU
    /// (`Nes001`, `PalNes`).
    pub fn warm_reset(&mut self) {
        self.cpu.reset(true);
        self.cpu.reset(false);
        self.apu.reset_warm();
        self.joy.reset_warm();
        self.cart.reset_m2_only();
        if self.config.profile.reset_resets_ppu() {
            let was_rendering = self.ppu.state.rendering_enabled();
            self.ppu.reset();
            if was_rendering {
                self.cart
                    .observe_ppu_addr(self.ppu.state.v & 0x3fff, self.board.m2_cycle);
            }
        }
    }

    /// Active boot configuration.
    #[must_use]
    pub const fn config(&self) -> NesConfig {
        self.config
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
            0x4016 => self
                .joy
                .peek_port(0, self.config.profile, self.board.open_bus),
            0x4017 => self
                .joy
                .peek_port(1, self.config.profile, self.board.open_bus),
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
        Lines {
            irq_low: self.apu.irq_asserted() || self.cart.irq_asserted(),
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

    /// Advance the machine along `DomainId::Nes` following ADR-0029 §4's tie order.
    ///
    /// Stops strictly before `exec.stop_at`, or at the exclusive start of a
    /// `VBlank` frame cut / requested `LineStart` raster line when armed.
    pub(crate) fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        stop_on_frame_cut: bool,
        stop_on_line: Option<u16>,
    ) {
        let timing = self.config.profile.timing();
        let tb = self.config.profile.timebase();
        let cpu_ticks = tb.cpu_ticks();
        let ppu_dot_ticks = tb.ppu_dot_ticks();
        let phi2_edge = tb.phi2_edge();
        let vbl_line = tb.vblank_start_line();

        loop {
            let ppu_at = self.board.next_ppu_dot_at;
            let cpu_at = self.board.next_cpu_cycle_at;
            let (sample_at, effect_at) = self.pending_receipt_edges();

            let at = ppu_at.min(cpu_at).min(sample_at).min(effect_at);
            // Phase 0: exclusive cut check before any mutation at `at`.
            if at >= exec.stop_at {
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
                exec.stop_at = exec.stop_at.min(at);
                break;
            }
            // Exclusive LineStart cut at start of the requested scanline (`dot == 0`).
            if stop_on_line == Some(self.ppu.state.line)
                && at == ppu_at
                && at > from
                && self.ppu.state.dot == 0
            {
                exec.stop_at = exec.stop_at.min(at);
                break;
            }

            exec.verify_cut(at);

            // Phase 2: PPU dot edge.
            if at == ppu_at {
                let ev = self
                    .ppu
                    .tick_dot_on_bus(timing, &mut self.cart, self.board.m2_cycle);
                self.board.next_ppu_dot_at = ppu_at.saturating_add(ppu_dot_ticks);
                if ev.frame_cut {
                    self.board.frame_cut_seq = self.board.frame_cut_seq.wrapping_add(1);
                }
            }

            // Phase 4a: CPU φ2 line sample edge.
            if let Some((req, _, _)) = self.cpu.in_flight().filter(|_| at == sample_at) {
                let lines = self.sample_lines();
                self.cpu
                    .sample(req.id, at, lines)
                    .expect("scheduled CPU sample");
                self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, true);
            }

            // Phase 4b: CPU bus effect edge.
            if let Some((req, grant, _)) = self.cpu.in_flight().filter(|_| at == effect_at) {
                self.step_cpu_effect(exec, req, grant, at);
            }

            // Phase 3 & Phase 4c: CPU cycle completion, APU/OUT tick, and next arbitration.
            if at == cpu_at {
                self.step_cpu_boundary(exec, at, cpu_ticks, phi2_edge);
            }
        }
    }

    fn pending_receipt_edges(&self) -> (u64, u64) {
        match self.cpu.in_flight() {
            Some((_, _, t)) => (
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
            ),
            None => (u64::MAX, u64::MAX),
        }
    }

    fn step_cpu_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: Proposal,
        grant: u64,
        at: u64,
    ) {
        let transfer = self.execute_cpu_effect(req, at);
        self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, true);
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
        cpu_ticks: u64,
        phi2_edge: u64,
    ) {
        let mut completed_at = None;
        if let Some((req, _, _)) = self.cpu.in_flight() {
            let prev_kind = req.kind;
            self.cpu
                .complete(req.id, at)
                .expect("scheduled CPU complete");
            self.board.set_flag(BOARD_FLAG_SAMPLE_TAKEN, false);
            self.board.set_flag(BOARD_FLAG_EFFECT_TAKEN, false);
            completed_at = Some(at);
            self.tick_phase3_cpu_cycle();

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
            self.tick_phase3_cpu_cycle();
        }

        // Arbitrate the next CPU cycle `[at, at + cpu_ticks)`.
        let next_end = at.saturating_add(cpu_ticks);
        self.board.next_cpu_cycle_at = next_end;

        if let Some(proposal) = self.cpu.proposal() {
            if self.try_step_oam_dma(proposal) {
                self.board.set_flag(BOARD_FLAG_HELD_CYCLE, true);
                return;
            }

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
    }

    fn tick_phase3_cpu_cycle(&mut self) {
        self.apu.tick_cpu_cycle(self.config.profile.is_pal_cpu());
        self.board.m2_cycle = self.board.m2_cycle.wrapping_add(1);
        self.cart.tick_m2(self.board.m2_cycle);
        self.audio.forward(self.cart.audio_strobe());
        let next_put = !self.board.is_put();
        self.board.set_flag(BOARD_FLAG_IS_PUT, next_put);
        if next_put {
            self.joy.commit_out_on_put(self.config.profile);
        }
    }

    fn execute_cpu_effect(&mut self, req: Proposal, at: u64) -> Transfer {
        let (cpu, mut bus) = self.cpu_bus();
        cpu.effect(req.id, at, |proposal| {
            let addr = proposal.pin_address;
            match proposal.direction {
                Direction::Read => bus.read(addr, false),
                Direction::Write(value) => {
                    bus.write(addr, value);
                    value
                }
            }
        })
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
                joy: &mut self.joy,
                cart: &mut self.cart,
                audio: &mut self.audio,
                open_bus: &mut self.board.open_bus,
                m2_cycle: self.board.m2_cycle,
                profile: self.config.profile,
                is_put,
            },
        )
    }

    #[cfg(test)]
    #[must_use]
    pub(super) fn last_audio_strobe(&self) -> Option<AudioStrobe> {
        self.audio.last
    }

    /// Step the Core1 `$4014` OAM DMA stub if active and `proposal` is hold-eligible.
    ///
    /// Always verifies `proposal.would_read_now()` before calling `Cpu::hold()`
    /// so writes never trigger `BusError::IneligibleHold`.
    fn try_step_oam_dma(&mut self, proposal: Proposal) -> bool {
        if !self.apu.oam_dma_active() {
            return false;
        }
        let eligible = if self.apu.oam_dma_phase == OAM_DMA_PENDING {
            proposal.would_read_now()
                && (!self.config.profile.is_pal_cpu() || proposal.logical_sync)
        } else {
            proposal.would_read_now()
        };
        if !eligible {
            return false;
        }

        let lines = self.sample_lines();
        self.cpu
            .hold(proposal.id, lines)
            .expect("verified read-eligible hold");

        let is_put = self.board.is_put();
        match self.apu.oam_dma_phase {
            OAM_DMA_PENDING => {
                // Halt on GET adds 1 PUT alignment idle (514 cycles total);
                // halt on PUT starts transferring immediately on next GET (513 cycles).
                self.apu.oam_dma_phase = if is_put { OAM_DMA_READ } else { OAM_DMA_ALIGN };
                self.apu.oam_dma_index = 0;
            }
            OAM_DMA_ALIGN => {
                self.apu.oam_dma_phase = OAM_DMA_READ;
            }
            OAM_DMA_READ => {
                let src =
                    (u16::from(self.apu.oam_dma_page) << 8) | u16::from(self.apu.oam_dma_index);
                let (_, mut bus) = self.cpu_bus();
                let byte = bus.read(src, true);
                self.apu.oam_dma_latch = byte;
                self.apu.oam_dma_phase = OAM_DMA_WRITE;
            }
            OAM_DMA_WRITE => {
                let byte = self.apu.oam_dma_latch;
                let (_, mut bus) = self.cpu_bus();
                bus.write(0x2004, byte);
                if self.apu.oam_dma_index == u8::MAX {
                    self.apu.oam_dma_phase = OAM_DMA_IDLE;
                } else {
                    self.apu.oam_dma_index = self.apu.oam_dma_index.wrapping_add(1);
                    self.apu.oam_dma_phase = OAM_DMA_READ;
                }
            }
            _ => {
                self.apu.oam_dma_phase = OAM_DMA_IDLE;
            }
        }
        true
    }
}

struct ExpansionAudio {
    #[cfg(test)]
    last: Option<AudioStrobe>,
}

impl ExpansionAudio {
    fn forward(&mut self, strobe: Option<AudioStrobe>) {
        // Core1 ships with NROM. Sibling expansion audio units land in I-NES-EXPMIX.
        #[cfg(not(test))]
        let _ = (self, strobe);
        #[cfg(test)]
        if strobe.is_some() {
            self.last = strobe;
        }
    }
}

pub(super) struct NesCpuBus<'a> {
    wram: &'a mut MemBlock,
    ppu: &'a mut PpuRegs,
    apu: &'a mut ApuFrameState,
    joy: &'a mut JoyPortsState,
    cart: &'a mut NesBoard,
    audio: &'a mut ExpansionAudio,
    open_bus: &'a mut u8,
    m2_cycle: u64,
    profile: NesConsoleProfile,
    is_put: bool,
}

impl NesCpuBus<'_> {
    pub(super) fn read(&mut self, addr: u16, oam_dma: bool) -> u8 {
        if addr == 0x4015 && !oam_dma {
            // Internal APU read preserves the external data latch (S-NES-SYS §1).
            return self.apu.read_status(*self.open_bus, self.is_put);
        }

        self.cart
            .observe_cpu(addr, CpuBusOp::Read, *self.open_bus, self.m2_cycle);
        let value = match addr {
            0x0000..=0x1fff => self.wram.get(usize::from(addr & 0x07ff)).unwrap_or(0),
            0x2000..=0x3fff => {
                self.ppu
                    .read_reg_on_bus(addr, self.profile.timing(), self.cart, self.m2_cycle)
            }
            0x4016 if !oam_dma => self.joy.read_port(0, self.profile, *self.open_bus),
            0x4017 if !oam_dma => self.joy.read_port(1, self.profile, *self.open_bus),
            0x4000..=0x401f => *self.open_bus,
            0x4020..=0xffff => {
                let read = self.cart.read_cpu(addr, *self.open_bus, self.m2_cycle);
                self.audio.forward(self.cart.audio_strobe());
                read.resolve(*self.open_bus)
            }
        };
        *self.open_bus = value;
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
            0x2000..=0x3fff => self.ppu.write_reg_on_bus(
                addr,
                value,
                self.profile.timing(),
                self.cart,
                self.m2_cycle,
            ),
            0x4014 => self.apu.arm_oam_dma(value),
            0x4016 => self.joy.write_4016(value),
            0x4000..=0x4013 | 0x4015 | 0x4017 => self.apu.write_reg(addr, value, self.is_put),
            0x4018..=0x401f => {}
            0x4020..=0xffff => self
                .audio
                .forward(self.cart.write_cpu(addr, value, self.m2_cycle)),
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
