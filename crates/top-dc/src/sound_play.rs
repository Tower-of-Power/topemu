// SPDX-License-Identifier: MPL-2.0
//! # Dreamcast AICA ARM7DI Play adapter (`AICA-18`)
//!
//! ## Overview
//!
//! Bridges [`top_aica::AicaArmPlayEngine`] to the real Dreamcast AICA
//! [`top_aica::Chip`] and [`top_arm::armv3::Arm60`] (`top_arm::arm7di::aica`)
//! over 2 MiB wave RAM without adding any chip-to-chip dependency or touching
//! the Exact [`crate::sound::Sound`] path or any `Pod` savestate layout.
//!
//! ## Fast-path derivation and guard (`docs/process/FAST-PATHS.md`)
//!
//! - **Replaced Exact model:** [`crate::sound::Sound`] ARM7DI bus loop in
//!   `crates/top-dc/src/sound.rs:208-340`.
//! - **Guards:** All guards enforced by [`top_aica::AicaArmBlockExecutor`] and
//!   [`top_block::BlockDriver`]; any non-boundary state, `ARM_RESET`, pending
//!   unmasked FIQ/IRQ, MMIO fetch, active-block SMC store, unsupported opcode,
//!   or forced test fallback delegates cleanly to [`Arm60::step_bus_observed`].
//! - **Class:** **Proved** (verified by `crates/top-dc/tests/aica_play_lockstep.rs`).
//!
//! ## References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–4, §6
//! - `crates/top-aica/src/arm_play.rs`
//! - `crates/top-dc/src/sound.rs:1-376`
//! - `crates/top-arm/src/armv3/core.rs:455-595,1255-1410`

use alloc::vec::Vec;

use top_aica::arm_play::{AicaArmDecodedOp, AicaArmHost, AicaArmStepResult, pack_arm_mode};
use top_aica::{ArmTarget, Chip, Effect, Side, SoundMemory, WaveRamGeometry};
use top_arm::armv3::{Arm60, Arm60Mode, Arm60Observer};
use top_arm::{Bus, Cycle, Dir, Kind, Lines, Size};
use top_block::{ArchStateSnapshot, BusEvent, BusEventKind, ExceptionEvent};
use top_time::Time;

/// Optional observable event trace collected during lockstep verification.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AicaArmTraceLog {
    pub bus_events: Vec<BusEvent>,
    pub exceptions: Vec<ExceptionEvent>,
}

impl AicaArmTraceLog {
    /// Drains recorded bus events and exceptions.
    pub fn take(&mut self) -> (Vec<BusEvent>, Vec<ExceptionEvent>) {
        (
            core::mem::take(&mut self.bus_events),
            core::mem::take(&mut self.exceptions),
        )
    }
}

/// [`AicaArmHost`] binding a real [`Arm60`] (`arm7di::aica`), [`Chip`], and wave
/// RAM buffer to [`top_aica::AicaArmPlayEngine`].
pub struct DcAicaArmHost<'a, M: SoundMemory + ?Sized> {
    pub arm: &'a mut Arm60,
    pub chip: &'a mut Chip,
    pub memory: &'a mut M,
    pub geometry: WaveRamGeometry,
    /// Cumulative ARM7DI bus cycle counter (for lockstep event timestamps).
    pub cycles: u64,
    /// External IRQ line override (AICA connects its interrupt output to FIQ;
    /// exposed so lockstep tests can also exercise IRQ entry/return).
    pub irq_line: bool,
    /// Optional event trace log for lockstep verification (`None` in normal Play).
    pub trace: Option<&'a mut AicaArmTraceLog>,
}

impl<'a, M: SoundMemory + ?Sized> DcAicaArmHost<'a, M> {
    /// Creates a Dreamcast 2 MiB wave RAM host adapter.
    pub fn new(arm: &'a mut Arm60, chip: &'a mut Chip, memory: &'a mut M) -> Self {
        Self {
            arm,
            chip,
            memory,
            geometry: WaveRamGeometry::DREAMCAST,
            cycles: 0,
            irq_line: false,
            trace: None,
        }
    }

    /// Attaches an optional trace log for lockstep verification.
    #[must_use]
    pub fn with_trace(mut self, trace: &'a mut AicaArmTraceLog) -> Self {
        self.trace = Some(trace);
        self
    }

    /// Sets the starting cycle counter for timestamped trace events.
    #[must_use]
    pub const fn with_cycles(mut self, cycles: u64) -> Self {
        self.cycles = cycles;
        self
    }

    /// Executes one Exact instruction/exception step on [`Arm60`] and returns
    /// its [`AicaArmStepResult`].
    pub fn step_arm_once(&mut self) -> AicaArmStepResult {
        if self.chip.common.arm_reset {
            return AicaArmStepResult::default();
        }
        let pc_before = self.arm.synchronous_pc();
        let lines = Lines {
            irq: self.irq_line,
            fiq: self.chip.common.arm_interrupt(),
        };
        let mut bus = DcPlayBus {
            chip: self.chip,
            memory: self.memory,
            geometry: self.geometry,
            base_cycle: self.cycles,
            clocks: 0,
            arm_write_lo: None,
            arm_write_hi: 0,
            dma_ram_write: None,
            mmio_address: None,
            trace: self.trace.as_deref_mut(),
        };
        let mut obs = StepObserver::default();
        self.arm.step_bus_observed(&mut bus, lines, &mut obs);

        let clocks = u64::from(bus.clocks);
        let exception_vector = obs.exception_vector;
        let arm_ram_write = bus
            .arm_write_lo
            .map(|lo| (lo, bus.arm_write_hi.saturating_sub(lo)));
        let dma_ram_write = bus.dma_ram_write;
        let mmio_address = bus.mmio_address;

        if let (Some(vector), Some(trace)) = (exception_vector, self.trace.as_deref_mut()) {
            trace.exceptions.push(ExceptionEvent {
                cycle: self.cycles,
                vector,
                fault_address: pc_before.map(u64::from),
            });
        }
        self.cycles = self.cycles.saturating_add(clocks);

        let pc_after = self.arm.synchronous_pc();
        let nonsequential_pc = match (pc_before, pc_after) {
            (Some(before), Some(after)) => after != before.wrapping_add(4),
            _ => true,
        };

        AicaArmStepResult {
            cycles: clocks,
            retired: obs.retired,
            exception_vector,
            arm_ram_write,
            dma_ram_write,
            mmio_address,
            nonsequential_pc,
        }
    }
}

impl<M: SoundMemory + ?Sized> AicaArmHost for DcAicaArmHost<'_, M> {
    fn pc(&self) -> Option<u32> {
        if self.chip.common.arm_reset {
            return None;
        }
        self.arm.synchronous_pc()
    }

    fn cpsr(&self) -> u32 {
        self.arm.state().cpsr
    }

    fn reg(&self, index: usize) -> u32 {
        self.arm.state().r.get(index).copied().unwrap_or(0)
    }

    fn pipe(&self) -> [u32; 2] {
        self.arm.state().pipe
    }

    fn at_instruction_boundary(&self) -> bool {
        self.arm.is_at_boundary()
    }

    fn arm_reset(&self) -> bool {
        self.chip.common.arm_reset
    }

    fn irq_line(&self) -> bool {
        self.irq_line
    }

    fn fiq_line(&self) -> bool {
        self.chip.common.arm_interrupt()
    }

    fn memory_readable(&self) -> bool {
        self.chip.common.memory_readable(Side::Arm)
    }

    fn memory_writable(&self) -> bool {
        self.chip.common.memory_writable(Side::Arm)
    }

    fn geometry(&self) -> WaveRamGeometry {
        self.geometry
    }

    fn peek_sound_ram_word(&self, phys_offset: u32) -> u32 {
        let aligned = self.geometry.wrap(phys_offset & !3) as usize;
        let bytes = self.memory.bytes();
        let mut buf = [0_u8; 4];
        if let Some(slice) = bytes.get(aligned..aligned + 4) {
            buf.copy_from_slice(slice);
        }
        u32::from_le_bytes(buf)
    }

    fn peek_sound_ram_byte(&self, phys_offset: u32) -> u8 {
        let at = self.geometry.wrap(phys_offset) as usize;
        self.memory.bytes().get(at).copied().unwrap_or(0)
    }

    fn step_decoded_instruction(&mut self, op: &AicaArmDecodedOp) -> AicaArmStepResult {
        // If a stale cached block survived (for example under a mutant test that
        // skipped surgical invalidation), seed its cached word into `pipe[0]` so
        // the stale opcode actually executes and exposes the bug in lockstep.
        if self.arm.is_at_boundary() && self.arm.state().pipe[0] != op.word {
            let next_fetch = self.arm.state().r[15];
            let pipe1 = self.arm.state().pipe[1];
            let _ = self.arm.seed_pipeline(next_fetch, [op.word, pipe1]);
        }
        self.step_arm_once()
    }

    fn step_exact_instruction(&mut self) -> AicaArmStepResult {
        self.step_arm_once()
    }

    fn advance_idle(
        &mut self,
        cycles: u64,
        transfers: u32,
        last_insn_pc: u32,
        last_op: u32,
        target_pc: u32,
    ) {
        let ok =
            self.arm
                .advance_idle_bookkeeping(cycles, transfers, last_insn_pc, last_op, target_pc);
        debug_assert!(ok, "advance_idle called outside Arm60 instruction boundary");
        self.cycles = self.cycles.saturating_add(cycles);
    }
}

/// Captures a complete ARM7DI architectural state snapshot (all 37 registers:
/// `R0..R15`, all banked `R8_fiq..R12_fiq`, `R13`/`R14` banks, `CPSR`, and all
/// 5 `SPSR` registers) for [`top_block::LockstepHarness`].
#[must_use]
pub fn snapshot_arm7di(arm: &Arm60, chip: &Chip, cycles: u64, time: Time) -> ArchStateSnapshot {
    const REG_NAMES: [&str; 16] = [
        "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
        "R14", "R15",
    ];
    const BANK_MODES: [(Arm60Mode, &str, &str); 6] = [
        (Arm60Mode::Usr32, "R13_usr", "R14_usr"),
        (Arm60Mode::Fiq32, "R13_fiq", "R14_fiq"),
        (Arm60Mode::Irq32, "R13_irq", "R14_irq"),
        (Arm60Mode::Svc32, "R13_svc", "R14_svc"),
        (Arm60Mode::Abt32, "R13_abt", "R14_abt"),
        (Arm60Mode::Und32, "R13_und", "R14_und"),
    ];
    const FIQ_HI_NAMES: [&str; 5] = ["R8_fiq", "R9_fiq", "R10_fiq", "R11_fiq", "R12_fiq"];

    let s = arm.state();
    let pc = if chip.common.arm_reset {
        0
    } else {
        arm.synchronous_pc().unwrap_or(s.r[15])
    };
    let mode = pack_arm_mode(
        s.cpsr,
        chip.common.arm_reset,
        arm.is_at_boundary(),
        chip.common.memory_readable(Side::Arm),
        chip.common.memory_writable(Side::Arm),
    );
    let flags = u64::from(s.cpsr >> 28);

    let mut snap = ArchStateSnapshot::new(u64::from(pc), cycles, time)
        .with_mode(mode)
        .with_asid(0)
        .with_flags(flags)
        .with_reg("CPSR", u64::from(s.cpsr))
        .with_reg("SPSR_fiq", u64::from(s.spsr[0]))
        .with_reg("SPSR_svc", u64::from(s.spsr[1]))
        .with_reg("SPSR_abt", u64::from(s.spsr[2]))
        .with_reg("SPSR_irq", u64::from(s.spsr[3]))
        .with_reg("SPSR_und", u64::from(s.spsr[4]));

    for (idx, name) in REG_NAMES.into_iter().enumerate() {
        snap = snap.with_reg(name, u64::from(s.r[idx]));
    }

    for (m, r13_name, r14_name) in BANK_MODES {
        snap = snap
            .with_reg(r13_name, u64::from(arm.reg_in(m, 13).unwrap_or(0)))
            .with_reg(r14_name, u64::from(arm.reg_in(m, 14).unwrap_or(0)));
    }

    for (offset, name) in FIQ_HI_NAMES.into_iter().enumerate() {
        snap = snap.with_reg(
            name,
            u64::from(arm.reg_in(Arm60Mode::Fiq32, 8 + offset).unwrap_or(0)),
        );
    }

    snap
}

#[derive(Default)]
struct StepObserver {
    retired: bool,
    exception_vector: Option<u32>,
}

impl Arm60Observer for StepObserver {
    fn retire(&mut self, _at: u64) {
        self.retired = true;
    }

    fn exception(&mut self, vector: u32, _at: u64) {
        self.exception_vector = Some(vector);
    }
}

struct DcPlayBus<'a, M: SoundMemory + ?Sized> {
    chip: &'a mut Chip,
    memory: &'a mut M,
    geometry: WaveRamGeometry,
    base_cycle: u64,
    clocks: u32,
    arm_write_lo: Option<u32>,
    arm_write_hi: u32,
    dma_ram_write: Option<(u32, u32)>,
    mmio_address: Option<u32>,
    trace: Option<&'a mut AicaArmTraceLog>,
}

impl<M: SoundMemory + ?Sized> DcPlayBus<'_, M> {
    fn record_ram_write(&mut self, phys: u32, width: u32) {
        let end = phys.saturating_add(width);
        match self.arm_write_lo {
            None => {
                self.arm_write_lo = Some(phys);
                self.arm_write_hi = end;
            }
            Some(lo) => {
                self.arm_write_lo = Some(lo.min(phys));
                self.arm_write_hi = self.arm_write_hi.max(end);
            }
        }
    }

    fn read_bus(&mut self, address: u32, size: Size) -> u32 {
        let is_byte = size == Size::Byte;
        match ArmTarget::of_with(address, self.geometry) {
            ArmTarget::Memory(_) => {
                if is_byte {
                    u32::from(
                        self.chip
                            .read_arm_byte(address, self.geometry, self.memory.bytes()),
                    )
                } else {
                    self.chip
                        .read_arm_word(address, self.geometry, self.memory.bytes())
                }
            }
            ArmTarget::Register(_) => {
                let val = if is_byte {
                    u32::from(
                        self.chip
                            .read_arm_byte(address, self.geometry, self.memory.bytes()),
                    )
                } else {
                    self.chip
                        .read_arm_word(address, self.geometry, self.memory.bytes())
                };
                self.mmio_address.get_or_insert(address);
                if let Some(trace) = self.trace.as_deref_mut() {
                    trace.bus_events.push(BusEvent {
                        cycle: self.base_cycle + u64::from(self.clocks.saturating_sub(1)),
                        kind: BusEventKind::DeviceIo,
                        address: u64::from(address),
                        width: if is_byte { 1 } else { 4 },
                        value: u64::from(val),
                    });
                }
                val
            }
            ArmTarget::Open => 0,
        }
    }

    fn write_bus(&mut self, address: u32, size: Size, value: u32) {
        let is_byte = size == Size::Byte;
        let width_u8 = if is_byte { 1_u8 } else { 4_u8 };
        match ArmTarget::of_with(address, self.geometry) {
            ArmTarget::Memory(phys) => {
                if self.chip.common.memory_writable(Side::Arm) {
                    let aligned = if is_byte { phys } else { phys & !3 };
                    if is_byte {
                        let _ = self.chip.write_arm_bus_byte(
                            address,
                            value.to_le_bytes()[0],
                            self.geometry,
                            self.memory,
                        );
                    } else {
                        let _ = self.chip.write_arm_bus_word(
                            address,
                            value,
                            self.geometry,
                            self.memory,
                        );
                    }
                    self.record_ram_write(aligned, u32::from(width_u8));
                    if let Some(trace) = self.trace.as_deref_mut() {
                        trace.bus_events.push(BusEvent {
                            cycle: self.base_cycle + u64::from(self.clocks.saturating_sub(1)),
                            kind: BusEventKind::Write,
                            address: u64::from(aligned),
                            width: width_u8,
                            value: if is_byte {
                                u64::from(value & 0xFF)
                            } else {
                                u64::from(value)
                            },
                        });
                    }
                }
            }
            ArmTarget::Register(_) => {
                self.mmio_address.get_or_insert(address);
                if let Some(trace) = self.trace.as_deref_mut() {
                    trace.bus_events.push(BusEvent {
                        cycle: self.base_cycle + u64::from(self.clocks.saturating_sub(1)),
                        kind: BusEventKind::DeviceIo,
                        address: u64::from(address),
                        width: width_u8,
                        value: if is_byte {
                            u64::from(value & 0xFF)
                        } else {
                            u64::from(value)
                        },
                    });
                }
                let effect = if is_byte {
                    self.chip.write_arm_bus_byte(
                        address,
                        value.to_le_bytes()[0],
                        self.geometry,
                        self.memory,
                    )
                } else {
                    self.chip
                        .write_arm_bus_word(address, value, self.geometry, self.memory)
                };
                if effect == Effect::StartDma {
                    let req = self.chip.common.dma_request();
                    // Preserve exact Dreamcast `Sound::run_dma` unwrapped
                    // address semantics (`crates/top-dc/src/sound.rs:344-371`).
                    crate::sound::run_dma(self.chip, self.memory);
                    if req.to_memory && req.length > 0 {
                        let ram_len = u32::try_from(self.memory.bytes().len()).unwrap_or(u32::MAX);
                        if req.memory_address < ram_len {
                            let written_len = req.length.min(ram_len - req.memory_address);
                            self.dma_ram_write = Some((req.memory_address, written_len));
                        }
                    }
                }
            }
            ArmTarget::Open => {}
        }
    }
}

impl<M: SoundMemory + ?Sized> Bus for DcPlayBus<'_, M> {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.clocks = self.clocks.saturating_add(1);
        match (cycle.kind, cycle.dir) {
            (Kind::I, _) => 0,
            (_, Dir::Read) => self.read_bus(cycle.address, cycle.size),
            (_, Dir::Write) => {
                self.write_bus(cycle.address, cycle.size, value);
                0
            }
        }
    }
}
