// SPDX-License-Identifier: MPL-2.0
//! `PERF-02`: Exact-vs-Play SH-4 lockstep acceptance suite (ADR-0095 §4).
//!
//! Drives the Exact `Sh7750` interpreter and the Play `Sh4PlayEngine` +
//! `BlockDriver` side-by-side through `top_block::LockstepHarness`, verifying
//! bit-identical architectural state, observable bus/MMIO/DMA/cache/TLB events,
//! and exception/IRQ sequences across:
//!
//! 1. Tight integer + branch + delay-slot loops & `BSR`/`RTS` calls (plus cache
//!    eviction policies, 0-capacity cache, off-switch, and mid-run savestate
//!    restore),
//! 2. `FPSCR.PR` / `SZ` / `FR` mode transitions & single/double FPU arithmetic,
//! 3. Pure idle-loop collapse (`BRA -2; NOP`, `BT -2`, `TST + BT`, and `SLEEP`
//!    with IRQ wakeup),
//! 4. Self-modifying code (same-block & cross-block stores, `OCBWB`, `CCR.ICI`,
//!    `ICBI`) and DMA code-page overwrite (on-chip DMAC + external DMA),
//! 5. MMU-translated `P0` execution, `PTEH.ASID` switching, same-ASID `LDTLB`
//!    and associative UTLB remaps, and `InstructionTlbMiss` fallback + `RTE`,
//! 6. Forced guard-failure injection (`FallbackReason::ForcedByTest`),
//!    cross-page delay slots, MMIO `DeviceSync`, and UBC breakpoint fallback,
//! 7. Deliberate Play mutant divergence tests proving the harness immediately
//!    pinpoints the exact PC, cycle, register, bus event, or exception mismatch.
//!
//! Each Play subject also drives a twin that runs its blocks through a native
//! backend (`support::FakeNative`), and compares with it after every step. So
//! each script here is a test of the contract in `top_sh7750::play::native` too.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod support;

use std::convert::Infallible;
use std::num::NonZeroU64;

use support::{FakeNative, Plan, SharedLedger};
use top_block::{
    ArchStateSnapshot, BlockBudget, BlockDriver, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    EvictionPolicy, ExceptionEvent, FallbackReason, LockstepError, LockstepHarness, LockstepStep,
    LockstepSubject, StateDiff, StepTrace,
};
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::cpu::Event;
use top_sh7750::decode::{self, Op};
use top_sh7750::peripherals::ccn::{CCR, CCR_ICI, MMUCR, MMUCR_AT, PTEH, PTEL, PTEL_D, PTEL_V};
use top_sh7750::peripherals::dmac::{CHCR0, DAR0, DMAOR, DMATCR0, SAR0};
use top_sh7750::peripherals::ubc::{BAMRA, BAMRB, BARA, BARB, BBRA, BBRB, BRCR};
use top_sh7750::play::{
    AllRamCodeMemory, CodeMemoryPolicy, DefaultCodeMemory, MAX_SINGLE_STEP_CYCLES, Sh4PlayConfig,
    Sh4PlayEngine, effective_asid, pack_mode, predict_exact_step_cost,
};
use top_sh7750::regs::{fpscr, sr};
use top_time::{DcTimebase, Time};

const CYCLE_TICKS: u64 = DcTimebase::CORE_CLOCK;
const VERSION: u32 = 0x0402_05C1;

/// Physical RAM window: `0x0C00_0000..0x0C04_0000` (256 KiB).
const RAM_BASE: u32 = 0x0C00_0000;
const RAM_SIZE: usize = 0x4_0000;

/// Non-executable observable MMIO window: `0x005F_0000..0x005F_0100`.
const MMIO_BASE: u32 = 0x005F_0000;
const MMIO_SIZE: usize = 0x100;

/// P1 cached mirror of `RAM_BASE`.
const P1_BASE: u32 = 0x8C00_0000;
/// P2 uncached mirror of `RAM_BASE`.
const P2_BASE: u32 = 0xAC00_0000;

// ---------------------------------------------------------------------------
// Hand-assembled SH-4 instruction encoders (verified against `decode::decode`)
// ---------------------------------------------------------------------------

const fn nop() -> u16 {
    0x0009
}
const fn rts() -> u16 {
    0x000B
}
const fn rte() -> u16 {
    0x002B
}
const fn sleep() -> u16 {
    0x001B
}
const fn ldtlb() -> u16 {
    0x0038
}
const fn sett() -> u16 {
    0x0018
}
const fn trapa(imm8: u8) -> u16 {
    0xC300 | (imm8 as u16)
}
const fn mov_imm(rn: u16, imm8: i8) -> u16 {
    0xE000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_imm(rn: u16, imm8: i8) -> u16 {
    0x7000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_reg(rm: u16, rn: u16) -> u16 {
    0x300C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dt(rn: u16) -> u16 {
    0x4010 | ((rn & 0xF) << 8)
}
const fn tst(rm: u16, rn: u16) -> u16 {
    0x2008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mul_l(rm: u16, rn: u16) -> u16 {
    0x0007 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn sts_macl(rn: u16) -> u16 {
    0x001A | ((rn & 0xF) << 8)
}
const fn mov_l_load(rm: u16, rn: u16) -> u16 {
    0x6002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_store(rm: u16, rn: u16) -> u16 {
    0x2002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_store(rm: u16, rn: u16) -> u16 {
    0x2001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_push(rm: u16, rn: u16) -> u16 {
    0x2006 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_pop(rm: u16, rn: u16) -> u16 {
    0x6006 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_pc(rn: u16, disp8: u8) -> u16 {
    0xD000 | ((rn & 0xF) << 8) | (disp8 as u16)
}
const fn ocbi(rn: u16) -> u16 {
    0x0093 | ((rn & 0xF) << 8)
}
const fn ocbwb(rn: u16) -> u16 {
    0x00B3 | ((rn & 0xF) << 8)
}
const fn mac_l(rm: u16, rn: u16) -> u16 {
    0x000F | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn tas_b(rn: u16) -> u16 {
    0x401B | ((rn & 0xF) << 8)
}
const fn bra(disp12: i16) -> u16 {
    0xA000 | ((disp12 as u16) & 0x0FFF)
}
const fn bsr(disp12: i16) -> u16 {
    0xB000 | ((disp12 as u16) & 0x0FFF)
}
const fn jsr(rn: u16) -> u16 {
    0x400B | ((rn & 0xF) << 8)
}
const fn bt(disp8: i8) -> u16 {
    0x8900 | ((disp8 as u8) as u16)
}
const fn bf(disp8: i8) -> u16 {
    0x8B00 | ((disp8 as u8) as u16)
}
const fn bfs(disp8: i8) -> u16 {
    0x8F00 | ((disp8 as u8) as u16)
}
const fn ldc_spc(rm: u16) -> u16 {
    0x404E | ((rm & 0xF) << 8)
}
const fn lds_fpscr(rm: u16) -> u16 {
    0x406A | ((rm & 0xF) << 8)
}
const fn lds_fpul(rm: u16) -> u16 {
    0x405A | ((rm & 0xF) << 8)
}
const fn sts_fpul(rn: u16) -> u16 {
    0x005A | ((rn & 0xF) << 8)
}
const fn frchg() -> u16 {
    0xFBFD
}
const fn fschg() -> u16 {
    0xF3FD
}
const fn fldi0(rn: u16) -> u16 {
    0xF08D | ((rn & 0xF) << 8)
}
const fn fldi1(rn: u16) -> u16 {
    0xF09D | ((rn & 0xF) << 8)
}
const fn fadd(rm: u16, rn: u16) -> u16 {
    0xF000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmul(rm: u16, rn: u16) -> u16 {
    0xF002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fcmp_gt(rm: u16, rn: u16) -> u16 {
    0xF005 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_reg(rm: u16, rn: u16) -> u16 {
    0xF00C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_store(rm: u16, rn: u16) -> u16 {
    0xF00A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_load(rm: u16, rn: u16) -> u16 {
    0xF008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn float_op(rn: u16) -> u16 {
    0xF02D | ((rn & 0xF) << 8)
}
const fn ftrc(rn: u16) -> u16 {
    0xF03D | ((rn & 0xF) << 8)
}

// ---------------------------------------------------------------------------
// Test External Bus & CodeMemoryPolicy
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Sh4TestBus {
    ram: Vec<u8>,
    mmio: [u8; MMIO_SIZE],
    current_cycle: u64,
    block_cycle_offset: u64,
    bus_log: Vec<BusEvent>,
}

impl Sh4TestBus {
    fn new() -> Self {
        Self {
            ram: vec![0; RAM_SIZE],
            mmio: [0; MMIO_SIZE],
            current_cycle: 0,
            block_cycle_offset: 0,
            bus_log: Vec::new(),
        }
    }

    fn write_words_phys(&mut self, phys_addr: u32, words: &[u16]) {
        let base = (phys_addr - RAM_BASE) as usize;
        for (i, &w) in words.iter().enumerate() {
            let off = base + i * 2;
            self.ram[off..off + 2].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn write_u32_phys(&mut self, phys_addr: u32, value: u32) {
        let off = (phys_addr - RAM_BASE) as usize;
        self.ram[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn is_mmio_addr(addr: u32) -> bool {
        addr >= MMIO_BASE && addr < MMIO_BASE + MMIO_SIZE as u32
    }

    fn is_ram_addr(addr: u32) -> bool {
        addr >= RAM_BASE && addr < RAM_BASE + RAM_SIZE as u32
    }

    fn read_raw(&self, addr: u32, len: usize) -> u64 {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            let mut buf = [0_u8; 8];
            buf[..len].copy_from_slice(&self.ram[off..off + len]);
            u64::from_le_bytes(buf)
        } else if Self::is_mmio_addr(addr) {
            let off = (addr - MMIO_BASE) as usize;
            let mut buf = [0_u8; 8];
            buf[..len].copy_from_slice(&self.mmio[off..off + len]);
            u64::from_le_bytes(buf)
        } else {
            0
        }
    }

    fn write_raw(&mut self, addr: u32, bytes: &[u8]) {
        if Self::is_ram_addr(addr) {
            let off = (addr - RAM_BASE) as usize;
            self.ram[off..off + bytes.len()].copy_from_slice(bytes);
        } else if Self::is_mmio_addr(addr) {
            let off = (addr - MMIO_BASE) as usize;
            self.mmio[off..off + bytes.len()].copy_from_slice(bytes);
        }
    }

    fn log_access(&mut self, addr: u32, width: u8, value: u64, is_write: bool) {
        let kind = if Self::is_mmio_addr(addr) {
            BusEventKind::DeviceIo
        } else if is_write {
            BusEventKind::Write
        } else {
            BusEventKind::Read
        };
        self.bus_log.push(BusEvent {
            cycle: self.current_cycle + self.block_cycle_offset,
            kind,
            address: u64::from(addr),
            width,
            value,
        });
    }
}

impl External for Sh4TestBus {
    fn read8(&mut self, address: u32) -> u8 {
        let v = self.read_raw(address, 1) as u8;
        self.log_access(address, 1, u64::from(v), false);
        v
    }

    fn read16(&mut self, address: u32) -> u16 {
        let v = self.read_raw(address, 2) as u16;
        self.log_access(address, 2, u64::from(v), false);
        v
    }

    /// Passive instruction fetch (never logged as a data read event).
    fn fetch16(&mut self, address: u32) -> u16 {
        self.read_raw(address, 2) as u16
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        if Self::is_ram_addr(address) {
            Some(self.read_raw(address, 2) as u16)
        } else {
            None
        }
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.block_cycle_offset = cycles;
    }

    fn read32(&mut self, address: u32) -> u32 {
        let v = self.read_raw(address, 4) as u32;
        self.log_access(address, 4, u64::from(v), false);
        v
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        let mut out = [0_u8; BURST];
        if Self::is_ram_addr(address) {
            let off = (address - RAM_BASE) as usize;
            out.copy_from_slice(&self.ram[off..off + BURST]);
        }
        let head = u64::from_le_bytes(out[..8].try_into().unwrap());
        self.log_access(address, BURST as u8, head, false);
        out
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.write_raw(address, &[value]);
        self.log_access(address, 1, u64::from(value), true);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.write_raw(address, &value.to_le_bytes());
        self.log_access(address, 2, u64::from(value), true);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.write_raw(address, &value.to_le_bytes());
        self.log_access(address, 4, u64::from(value), true);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.write_raw(address, data);
        let head = u64::from_le_bytes(data[..8].try_into().unwrap());
        self.log_access(address, BURST as u8, head, true);
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TestMemoryPolicy;

impl CodeMemoryPolicy for TestMemoryPolicy {
    fn is_executable(&self, phys_addr: u32) -> bool {
        Sh4TestBus::is_ram_addr(phys_addr)
    }

    fn is_mmio(&self, phys_addr: u32) -> bool {
        Sh4TestBus::is_mmio_addr(phys_addr)
    }
}

// ---------------------------------------------------------------------------
// Full SH-4 ArchStateSnapshot & Lockstep Subjects
// ---------------------------------------------------------------------------

const GPR_NAMES: [&str; 16] = [
    "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14",
    "R15",
];
const BANK_NAMES: [&str; 8] = [
    "R0_BANK", "R1_BANK", "R2_BANK", "R3_BANK", "R4_BANK", "R5_BANK", "R6_BANK", "R7_BANK",
];
const FR_NAMES: [&str; 16] = [
    "FR0", "FR1", "FR2", "FR3", "FR4", "FR5", "FR6", "FR7", "FR8", "FR9", "FR10", "FR11", "FR12",
    "FR13", "FR14", "FR15",
];
const XF_NAMES: [&str; 16] = [
    "XF0", "XF1", "XF2", "XF3", "XF4", "XF5", "XF6", "XF7", "XF8", "XF9", "XF10", "XF11", "XF12",
    "XF13", "XF14", "XF15",
];

fn snapshot_sh4(chip: &Sh7750, cycles: u64) -> ArchStateSnapshot {
    let regs = &chip.cpu.regs;
    let mmu = &chip.on_chip.mmu;
    let time = Time::dc(cycles * CYCLE_TICKS);
    let mut snap = ArchStateSnapshot::new(u64::from(regs.pc), cycles, time)
        .with_mode(pack_mode(regs, mmu))
        .with_asid(effective_asid(regs.pc, mmu))
        .with_flags(u64::from(regs.sr));

    for (name, &val) in GPR_NAMES.iter().zip(&regs.r) {
        snap = snap.with_reg(name, u64::from(val));
    }
    for (name, &val) in BANK_NAMES.iter().zip(&regs.r_bank) {
        snap = snap.with_reg(name, u64::from(val));
    }
    for (name, &val) in FR_NAMES.iter().zip(&regs.fr) {
        snap = snap.with_reg(name, u64::from(val));
    }
    for (name, &val) in XF_NAMES.iter().zip(&regs.xf) {
        snap = snap.with_reg(name, u64::from(val));
    }

    snap.with_reg("PR", u64::from(regs.pr))
        .with_reg("GBR", u64::from(regs.gbr))
        .with_reg("VBR", u64::from(regs.vbr))
        .with_reg("DBR", u64::from(regs.dbr))
        .with_reg("MACH", u64::from(regs.mach))
        .with_reg("MACL", u64::from(regs.macl))
        .with_reg("SR", u64::from(regs.sr))
        .with_reg("SSR", u64::from(regs.ssr))
        .with_reg("SPC", u64::from(regs.spc))
        .with_reg("SGR", u64::from(regs.sgr))
        .with_reg("FPSCR", u64::from(regs.fpscr))
        .with_reg("FPUL", u64::from(regs.fpul))
        .with_reg("TEA", u64::from(chip.cpu.tea))
        .with_reg("TRA", u64::from(chip.cpu.tra))
        .with_reg("EXPEVT", u64::from(chip.cpu.expevt))
        .with_reg("INTEVT", u64::from(chip.cpu.intevt))
        .with_reg("ASLEEP", u64::from(chip.cpu.asleep()))
        .with_reg("CLOCKS", u64::from(chip.cpu.clocks()))
        .with_reg("PTEH", u64::from(mmu.pteh()))
        .with_reg("PTEL", u64::from(mmu.ptel()))
        .with_reg("MMUCR", u64::from(mmu.mmucr()))
}

#[derive(Clone, Copy, Debug)]
enum Sh4Input {
    /// External DMA write of `count` (`1..=2`) 16-bit words into physical RAM.
    DmaWriteWords {
        phys_addr: u32,
        words: [u16; 2],
        count: u8,
    },
    /// Drive one on-chip DMAC transfer unit.
    StepOnChipDma,
    /// Set IRL interrupt pins (`0..=14` active request, `15` idle).
    SetIrl(u32),
    /// Explicit `ICBI` cache-line invalidation notification for `phys_addr`.
    Icbi(u32),
    /// Simulate savestate load (clears transient Play block cache & epochs).
    SimulateStateRestore,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PlayMutant {
    #[default]
    None,
    CorruptR0,
    OffByOneCycle,
    CorruptBusWrite,
    SkipDmaInvalidation,
    IgnoreForcedFallback,
    DropException,
}

#[derive(Clone, Debug)]
struct ExactSh4Subject {
    chip: Sh7750,
    bus: Sh4TestBus,
    cycles: u64,
}

impl ExactSh4Subject {
    fn new(chip: &Sh7750, bus: Sh4TestBus) -> Self {
        Self {
            chip: *chip,
            bus,
            cycles: 0,
        }
    }
}

impl LockstepSubject for ExactSh4Subject {
    type Input = Sh4Input;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        self.bus.current_cycle = self.cycles;
        match input {
            Sh4Input::DmaWriteWords {
                phys_addr,
                words,
                count,
            } => {
                let slice = &words[..usize::from(count)];
                self.bus.write_words_phys(phys_addr, slice);
                for (i, &w) in slice.iter().enumerate() {
                    self.bus.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::DmaWrite,
                        address: u64::from(phys_addr + (i as u32) * 2),
                        width: 2,
                        value: u64::from(w),
                    });
                }
            }
            Sh4Input::StepOnChipDma => {
                let _ = self.chip.dma_unit(&mut self.bus);
            }
            Sh4Input::SetIrl(pins) => {
                self.chip.on_chip.intc.set_irl(pins);
            }
            Sh4Input::Icbi(phys_addr) => {
                self.bus.bus_log.push(BusEvent {
                    cycle: self.cycles,
                    kind: BusEventKind::CacheInvalidate,
                    address: u64::from(phys_addr),
                    width: 32,
                    value: 0,
                });
            }
            Sh4Input::SimulateStateRestore => {}
        }
    }

    #[allow(clippy::too_many_lines)]
    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining_cycles = budget.max_cycles;
        let mut remaining_insns = budget.max_instructions;
        let mut exceptions = Vec::new();

        while remaining_cycles > 0 && remaining_insns > 0 {
            self.bus.current_cycle = self.cycles;
            self.bus.block_cycle_offset = 0;

            if self.chip.has_acceptable_interrupt() {
                if remaining_cycles < 7 {
                    break;
                }
                if let Some(code) = self.chip.interrupt() {
                    exceptions.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: code,
                        fault_address: None,
                    });
                    let used = u64::from(self.chip.cpu.clocks());
                    self.cycles += used;
                    remaining_cycles -= used;
                    continue;
                }
            }

            if self.chip.cpu.asleep() {
                // Match `Cpu::step` leaving `clocks == 0` while advancing 1 idle cycle.
                let _ = self.chip.step(&mut self.bus);
                self.cycles += 1;
                remaining_cycles -= 1;
                continue;
            }

            if remaining_cycles < MAX_SINGLE_STEP_CYCLES || remaining_insns < 2 {
                let (cost, insns) = predict_exact_step_cost(&self.chip, &self.bus);
                if cost > remaining_cycles || insns > remaining_insns {
                    break;
                }
            }

            let event = self.chip.step(&mut self.bus);
            let used = u64::from(self.chip.cpu.clocks());
            match event {
                Event::Executed | Event::Slept => {
                    remaining_insns -= 1;
                }
                Event::ExecutedPair => {
                    remaining_insns -= 2;
                }
                Event::Exception(exc) | Event::Blocked(exc) => {
                    let fault_address =
                        is_address_or_tlb_exception(exc).then_some(u64::from(self.chip.cpu.tea));
                    exceptions.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: exc.code(),
                        fault_address,
                    });
                    remaining_insns -= 1;
                }
                Event::Asleep | Event::Unimplemented(_) => break,
            }
            self.cycles += used;
            remaining_cycles -= used;
        }

        self.bus.current_cycle = self.cycles;
        Ok(StepTrace {
            snapshot: snapshot_sh4(&self.chip, self.cycles),
            bus_events: core::mem::take(&mut self.bus.bus_log),
            exceptions,
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        snapshot_sh4(&self.chip, self.cycles)
    }
}

#[derive(Debug)]
struct PlaySh4Subject {
    chip: Sh7750,
    bus: Sh4TestBus,
    engine: Sh4PlayEngine,
    driver: BlockDriver,
    cycles: u64,
    forced_fallback: Option<FallbackReason>,
    mutant: PlayMutant,
    twin: Option<NativeTwin>,
}

/// The same subject with a native backend.
#[derive(Debug)]
struct NativeTwin {
    subject: Box<PlaySh4Subject>,
    ledger: SharedLedger,
}

impl NativeTwin {
    fn new(chip: &Sh7750, bus: Sh4TestBus, config: Sh4PlayConfig) -> Self {
        let mut subject = PlaySh4Subject::alone(chip, bus, config.with_native(true));
        let (backend, ledger) = FakeNative::boxed(Plan::default());
        subject.engine.set_native_blocks(Some(backend));
        Self {
            subject: Box::new(subject),
            ledger,
        }
    }

    /// Runs the twin as far as `play` just ran, and compares.
    fn follow(&mut self, budget: BlockBudget, trace: &StepTrace) {
        let Ok(own) = self.subject.run_to_horizon(budget);
        assert_eq!(&own, trace, "a native backend changed the run");
        // Every block that ran is cached with a handle, or is gone with it.
        assert_eq!(
            self.ledger.borrow().live.len(),
            self.subject.engine.cache().len(),
            "handles and cached blocks differ"
        );
    }
}

impl PlaySh4Subject {
    fn new(chip: &Sh7750, bus: Sh4TestBus, config: Sh4PlayConfig) -> Self {
        let twin = NativeTwin::new(chip, bus.clone(), config);
        Self {
            twin: Some(twin),
            ..Self::alone(chip, bus, config)
        }
    }

    fn alone(chip: &Sh7750, bus: Sh4TestBus, config: Sh4PlayConfig) -> Self {
        Self {
            chip: *chip,
            bus,
            engine: Sh4PlayEngine::new(config),
            driver: BlockDriver::new(),
            cycles: 0,
            forced_fallback: None,
            mutant: PlayMutant::None,
            twin: None,
        }
    }

    /// Runs the next instruction in its exact parts, or returns `None` if the
    /// budget has no room for it.
    fn exact_parts(&mut self, cycles: u64, instructions: u32) -> Option<Event> {
        let (cost, count) = predict_exact_step_cost(&self.chip, &self.bus);
        if cost > cycles || count > instructions {
            return None;
        }
        self.bus.block_cycle_offset = 0;
        loop {
            let (event, _) =
                self.engine
                    .step_part_with_policy(&mut self.chip, &mut self.bus, &TestMemoryPolicy);
            if event.is_some() {
                return event;
            }
        }
    }

    fn with_mutant(mut self, mutant: PlayMutant) -> Self {
        self.mutant = mutant;
        if let Some(twin) = &mut self.twin {
            twin.subject.mutant = mutant;
        }
        self
    }
}

impl LockstepSubject for PlaySh4Subject {
    type Input = Sh4Input;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        if let Some(twin) = &mut self.twin {
            twin.subject.apply_input(input);
        }
        self.bus.current_cycle = self.cycles;
        match input {
            Sh4Input::DmaWriteWords {
                phys_addr,
                words,
                count,
            } => {
                let slice = &words[..usize::from(count)];
                self.bus.write_words_phys(phys_addr, slice);
                if self.mutant != PlayMutant::SkipDmaInvalidation {
                    let _ = self
                        .engine
                        .notify_dma_write(phys_addr, u32::from(count) * 2);
                }
                for (i, &w) in slice.iter().enumerate() {
                    self.bus.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::DmaWrite,
                        address: u64::from(phys_addr + (i as u32) * 2),
                        width: 2,
                        value: u64::from(w),
                    });
                }
            }
            Sh4Input::StepOnChipDma => {
                let _ = self.engine.dma_unit(&mut self.chip, &mut self.bus);
            }
            Sh4Input::SetIrl(pins) => {
                self.chip.on_chip.intc.set_irl(pins);
            }
            Sh4Input::Icbi(phys_addr) => {
                let _ = self.engine.invalidate_icbi(phys_addr);
                self.bus.bus_log.push(BusEvent {
                    cycle: self.cycles,
                    kind: BusEventKind::CacheInvalidate,
                    address: u64::from(phys_addr),
                    width: 32,
                    value: 0,
                });
            }
            Sh4Input::SimulateStateRestore => {
                self.engine.on_state_restore();
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining_cycles = budget.max_cycles;
        let mut remaining_insns = budget.max_instructions;
        let mut exceptions = Vec::new();
        let mut trace = StepTrace::from_snapshot(self.snapshot());

        // Arm one-shot forced fallback on the engine for the first block step
        // in this horizon (unless the IgnoreForcedFallback mutant is active).
        let mut pending_forced = if self.mutant == PlayMutant::IgnoreForcedFallback {
            None
        } else {
            self.forced_fallback
        };

        while remaining_cycles > 0 && remaining_insns > 0 {
            self.bus.current_cycle = self.cycles;
            self.bus.block_cycle_offset = 0;

            if self.chip.has_acceptable_interrupt() {
                if remaining_cycles < 7 {
                    break;
                }
                if let Some(code) = self.chip.interrupt() {
                    if self.mutant != PlayMutant::DropException {
                        exceptions.push(ExceptionEvent {
                            cycle: self.cycles,
                            vector: code,
                            fault_address: None,
                        });
                    }
                    let used = u64::from(self.chip.cpu.clocks());
                    self.cycles += used;
                    remaining_cycles -= used;
                    continue;
                }
            }

            self.engine.set_forced_fallback(pending_forced.take());
            let sub_budget = BlockBudget::new(
                Time::dc(self.cycles * CYCLE_TICKS),
                budget.cycle_ticks,
                remaining_cycles,
                remaining_insns,
            )
            .with_idle_collapse(budget.allow_idle_collapse);

            let step = {
                let mut exec =
                    self.engine
                        .bind_with_policy(&mut self.chip, &mut self.bus, TestMemoryPolicy);
                self.driver
                    .step(&mut exec, sub_budget)
                    .expect("SH-4 Play scheduler must satisfy BlockDriver invariants")
            };
            self.engine.set_forced_fallback(None);

            if step.fell_back_to_exact {
                if let Some(reason) = step.fallback_reason {
                    trace.record_fallback(reason);
                }
            }
            if let BlockExit::IdleWait { cycles_skipped } = step.outcome.exit {
                trace.idle_cycles_skipped =
                    trace.idle_cycles_skipped.saturating_add(cycles_skipped);
            }
            if let BlockExit::Exception { vector } = step.outcome.exit {
                if self.mutant != PlayMutant::DropException {
                    let fault_address =
                        is_address_or_tlb_code(vector).then_some(u64::from(self.chip.cpu.tea));
                    let exc_cycle = self
                        .cycles
                        .saturating_add(step.outcome.cycles_consumed)
                        .saturating_sub(u64::from(self.chip.cpu.clocks()));
                    exceptions.push(ExceptionEvent {
                        cycle: exc_cycle,
                        vector,
                        fault_address,
                    });
                }
            }

            if step.outcome.cycles_consumed == 0 {
                // As on a board, the exact parts run what a block leaves, if
                // it fits. Exact has the same rule.
                let Some(event) = self.exact_parts(remaining_cycles, remaining_insns) else {
                    break;
                };
                let used = u64::from(self.chip.cpu.clocks());
                match event {
                    Event::Executed | Event::Slept => remaining_insns -= 1,
                    Event::ExecutedPair => remaining_insns -= 2,
                    Event::Exception(exc) | Event::Blocked(exc) => {
                        if self.mutant != PlayMutant::DropException {
                            let fault_address = is_address_or_tlb_exception(exc)
                                .then_some(u64::from(self.chip.cpu.tea));
                            exceptions.push(ExceptionEvent {
                                cycle: self.cycles,
                                vector: exc.code(),
                                fault_address,
                            });
                        }
                        remaining_insns -= 1;
                    }
                    Event::Asleep | Event::Unimplemented(_) => break,
                }
                self.cycles += used;
                remaining_cycles -= used;
                continue;
            }
            self.cycles += step.outcome.cycles_consumed;
            remaining_cycles -= step.outcome.cycles_consumed;
            remaining_insns -= step.outcome.instructions_retired;
        }

        // Apply deliberate test mutants (only in mutant-divergence tests).
        match self.mutant {
            PlayMutant::None
            | PlayMutant::SkipDmaInvalidation
            | PlayMutant::IgnoreForcedFallback
            | PlayMutant::DropException => {}
            PlayMutant::CorruptR0 => {
                self.chip.cpu.regs.r[0] ^= 1;
            }
            PlayMutant::OffByOneCycle => {
                self.cycles += 1;
            }
            PlayMutant::CorruptBusWrite => {
                if let Some(ev) = self
                    .bus
                    .bus_log
                    .iter_mut()
                    .find(|e| e.kind == BusEventKind::Write)
                {
                    ev.value ^= 0xFF;
                }
            }
        }

        self.bus.current_cycle = self.cycles;
        trace.snapshot = snapshot_sh4(&self.chip, self.cycles);
        trace.bus_events = core::mem::take(&mut self.bus.bus_log);
        trace.exceptions = exceptions;
        if let Some(twin) = &mut self.twin {
            twin.follow(budget, &trace);
            assert_eq!(twin.subject.chip, self.chip);
            assert!(twin.subject.bus.ram == self.bus.ram, "RAM differs");
        }
        Ok(trace)
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        snapshot_sh4(&self.chip, self.cycles)
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.forced_fallback = reason;
        if let Some(twin) = &mut self.twin {
            twin.subject.forced_fallback = reason;
        }
    }
}

const fn is_address_or_tlb_exception(exc: top_sh7750::Exception) -> bool {
    use top_sh7750::Exception as E;
    matches!(
        exc,
        E::InstructionAddressError
            | E::DataAddressErrorRead
            | E::DataAddressErrorWrite
            | E::InstructionTlbMiss
            | E::InstructionTlbProtection
            | E::InstructionTlbMultipleHit
            | E::DataTlbMissRead
            | E::DataTlbMissWrite
            | E::DataTlbProtectionRead
            | E::DataTlbProtectionWrite
            | E::DataTlbMultipleHit
            | E::InitialPageWrite
    )
}

const fn is_address_or_tlb_code(code: u32) -> bool {
    matches!(
        code,
        0x040 | 0x060 | 0x080 | 0x0A0 | 0x0C0 | 0x0E0 | 0x100 | 0x140
    )
}

fn fresh_chip(start_pc: u32, vbr: u32) -> Sh7750 {
    let mut chip = Sh7750::power_on(0, VERSION);
    // Privileged mode, bank 0 visible, BL clear, IMASK = 0 so interrupts can be tested.
    chip.cpu.regs.set_sr(sr::MD);
    chip.cpu.regs.pc = start_pc;
    chip.cpu.regs.vbr = vbr;
    chip.cpu.regs.r[15] = P1_BASE + 0x0003_F000;
    chip
}

fn make_harness(
    chip: &Sh7750,
    bus: Sh4TestBus,
    config: Sh4PlayConfig,
) -> LockstepHarness<ExactSh4Subject, PlaySh4Subject> {
    let exact = ExactSh4Subject::new(chip, bus.clone());
    let play = PlaySh4Subject::new(chip, bus, config);
    LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap())
}

// ---------------------------------------------------------------------------
// 1. Tight integer + branch + delay-slot loops & BSR/RTS + cache configs
// ---------------------------------------------------------------------------

#[test]
fn lockstep_tight_integer_branch_delay_slot_and_bsr_rts() {
    // Sanity-check key instruction encodings against top-sh7750's decode table.
    assert_eq!(decode::decode(bra(-2)), Op::Bra);
    assert_eq!(decode::decode(bsr(0)), Op::Bsr);
    assert_eq!(decode::decode(rts()), Op::Rts);
    assert_eq!(decode::decode(dt(4)), Op::Dt);
    assert_eq!(decode::decode(bfs(-4)), Op::Bfs);

    let start_pc = P1_BASE + 0x1000;
    let data_addr = P1_BASE + 0x8000;

    let mut bus = Sh4TestBus::new();

    // Main loop at P1_BASE + 0x1000:
    //   0x1000: MOV #12, R4         (loop counter)
    //   0x1002: MOV #0, R0          (accumulator)
    //   0x1004: MOV #3, R5          (multiplier)
    //   0x1006: MOV.L @(disp,PC), R6 (data_addr pointer at 0x1020)
    // loop (0x1008):
    //   0x1008: BSR sub_pc          (pc+4 = 0x100C; disp = (0x1040 - 0x100C)/2 = 26)
    //   0x100A: ADD #1, R0          (delay slot: R0 += 1 before sub runs!)
    //   0x100C: MOV.L R0, @R6       (store intermediate result to RAM)
    //   0x100E: DT R4               (R4 -= 1; T = (R4 == 0))
    //   0x1010: BF/S loop           (pc+4 = 0x1014; disp = (0x1008 - 0x1014)/2 = -6)
    //   0x1012: ADD #2, R0          (delay slot: executes even on final fallthrough!)
    //   0x1014: MOV.L @R6, R7       (read back last stored value)
    //   0x1016: BRA -2              (halt spin)
    //   0x1018: NOP
    let main_words = [
        mov_imm(4, 12),
        mov_imm(0, 0),
        mov_imm(5, 3),
        mov_l_pc(6, 6), // (0x1006 & !3) + 4 + 6*4 = 0x1004 + 4 + 24 = 0x1020
        bsr(26),
        add_imm(0, 1),
        mov_l_store(0, 6),
        dt(4),
        bfs(-6),
        add_imm(0, 2),
        mov_l_load(6, 7),
        bra(-2),
        nop(),
    ];
    bus.write_words_phys(RAM_BASE + 0x1000, &main_words);
    bus.write_u32_phys(RAM_BASE + 0x1020, data_addr);

    // Subroutine at P1_BASE + 0x1040:
    //   PUSH R4 onto stack, compute R0 += R4 * R5, POP R4, RTS with ADD R1, R0 in slot.
    let sub_words = [
        mov_l_push(4, 15),
        mul_l(5, 4),
        sts_macl(1),
        add_reg(1, 0),
        mov_l_pop(15, 4),
        rts(),
        add_imm(2, 1), // delay slot increments call counter R2
    ];
    bus.write_words_phys(RAM_BASE + 0x1040, &sub_words);

    let chip = fresh_chip(start_pc, P1_BASE + 0x2000);

    // Test across multiple cache configurations: warm LRU, tiny FIFO (heavy eviction),
    // tiny LRU, 0-capacity (uncached), and Play off-switch (disabled).
    let configs = [
        Sh4PlayConfig::new(),
        Sh4PlayConfig::new()
            .with_cache_capacity(2)
            .with_eviction_policy(EvictionPolicy::Fifo),
        Sh4PlayConfig::new()
            .with_cache_capacity(2)
            .with_eviction_policy(EvictionPolicy::Lru),
        Sh4PlayConfig::new().with_cache_capacity(0),
        Sh4PlayConfig::disabled(),
    ];

    for (idx, cfg) in configs.into_iter().enumerate() {
        let mut harness = make_harness(&chip, bus.clone(), cfg);
        let script = [
            LockstepStep::new(15, 32),
            LockstepStep::new(37, 32),
            LockstepStep::new(41, 16).with_input(Sh4Input::SimulateStateRestore),
            LockstepStep::new(120, 64),
            LockstepStep::new(200, 64),
            LockstepStep::new(100, 64),
        ];
        let summary = harness
            .run_script(&script)
            .unwrap_or_else(|e| panic!("config #{idx} diverged: {e:?}"));

        assert_eq!(summary.steps_verified, script.len() as u64);
        assert_eq!(harness.exact().chip, harness.play().chip);
        assert_eq!(harness.exact().chip.cpu.regs.r[2], 12);
        assert_eq!(harness.exact().chip.cpu.regs.r[4], 0);
        // Verify pre-decoded block cache actually hit under default LRU config.
        if idx == 0 {
            let cstats = harness.play().engine.cache_stats();
            let pstats = harness.play().engine.stats();
            assert!(cstats.hits > 10, "expected warm cache hits, got {cstats:?}");
            assert!(
                pstats.blocks_executed > 10,
                "expected blocks executed, got {pstats:?}"
            );
            assert!(
                harness
                    .play()
                    .engine
                    .cache()
                    .verify_internal_consistency()
                    .is_ok()
            );
            let twin = harness.play().twin.as_ref().expect("native twin");
            let ledger = twin.ledger.borrow();
            assert!(
                ledger.own > 50 && ledger.stepped > 10,
                "expected work on both sides, got {} and {}",
                ledger.own,
                ledger.stepped
            );
        }
        // Verify disabled off-switch fell back on every step.
        if !cfg.enabled {
            assert!(harness.play().engine.stats().exact_fallbacks > 0);
            assert_eq!(harness.play().engine.stats().blocks_executed, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// 2. FPSCR.PR / SZ / FR mode transitions & FPU arithmetic
// ---------------------------------------------------------------------------

#[test]
fn lockstep_fpu_mode_transitions_pr_sz_fr() {
    let start_pc = P1_BASE + 0x1000;
    let buf_addr = P1_BASE + 0x9000;
    let mut bus = Sh4TestBus::new();

    // Program exercises:
    // 1. Single-precision arithmetic in FR bank 0 (PR=0, SZ=0, FR=0): FR0 = 1.0 + 1.0 = 2.0, FR1 = 2.0 * 2.0 = 4.0
    // 2. FRCHG (flips FPSCR.FR -> bank 1 visible): load 3 into FPUL, FLOAT -> FR0 = 3.0
    // 3. FSCHG (sets FPSCR.SZ = 1): 64-bit FMOV store of DR0 to RAM, FMOV register DR0 -> XD2, load back
    // 4. LDS FPSCR with PR=1 (double precision): FADD DR0, DR2; FMUL DR0, DR2; FCMP/GT (2-cycle issue in PR=1!)
    // 5. FTRC DR2 -> FPUL -> STS FPUL, R8, then restore PR=0 and loop twice so cached blocks coexist per mode!
    let words = [
        mov_l_pc(4, 15), // 0x1000: R4 = buf_addr (at 0x1040)
        mov_l_pc(5, 15), // 0x1002: R5 = FPSCR_PR_DN (at 0x1044)
        mov_l_pc(6, 15), // 0x1004: R6 = FPSCR_SINGLE_DN (at 0x1048)
        mov_imm(7, 2),   // 0x1006: loop count = 2
        // loop (0x1008):
        lds_fpscr(6),     // 0x1008: PR=0, SZ=0, FR=0, DN=1
        fldi1(0),         // 0x100A: FR0 = 1.0
        fldi1(1),         // 0x100C: FR1 = 1.0
        fadd(0, 1),       // 0x100E: FR1 = 2.0
        fmul(1, 1),       // 0x1010: FR1 = 4.0
        frchg(),          // 0x1012: flip FR bank (mode change!)
        mov_imm(0, 3),    // 0x1014: R0 = 3
        lds_fpul(0),      // 0x1016: FPUL = 3
        float_op(0),      // 0x1018: FR0 (bank1) = 3.0
        fldi0(1),         // 0x101A: FR1 (bank1) = 0.0
        fschg(),          // 0x101C: SZ=1 (mode change!)
        fmov_store(0, 4), // 0x101E: 64-bit store DR0 -> @R4
        fmov_reg(0, 3),   // 0x1020: 64-bit DR0 -> XD2 (odd n=3 selects XD1)
        fmov_load(4, 2),  // 0x1022: 64-bit load @R4 -> DR2 (n=2 -> DR1)
        lds_fpscr(5),     // 0x1024: PR=1, SZ=0, FR=0, DN=1 (double precision!)
        mov_imm(0, 5),    // 0x1026: R0 = 5
        lds_fpul(0),      // 0x1028: FPUL = 5
        float_op(0),      // 0x102A: DR0 = 5.0 (double)
        mov_imm(0, 7),    // 0x102C: R0 = 7
        lds_fpul(0),      // 0x102E: FPUL = 7
        float_op(2),      // 0x1030: DR2 = 7.0 (double)
        fadd(0, 2),       // 0x1032: DR2 = 12.0 (double)
        fmul(0, 2),       // 0x1034: DR2 = 60.0 (double)
        fcmp_gt(0, 2),    // 0x1036: 60.0 > 5.0 => T = 1 (2 cycles in PR=1!)
        ftrc(2),          // 0x1038: FPUL = 60
        sts_fpul(8),      // 0x103A: R8 = 60
        dt(7),            // 0x103C: R7 -= 1
        bf(-28), // 0x103E: (0x103E+4 - 56 = 0x100A? wait: 0x1042 - 58 = 0x1008 => disp = -29)
    ];
    let mut prog = words;
    prog[31] = bf(-29); // 0x103E + 4 + (-29)*2 = 0x1042 - 58 = 0x1008
    bus.write_words_phys(RAM_BASE + 0x1000, &prog);
    bus.write_u32_phys(RAM_BASE + 0x1040, buf_addr);
    bus.write_u32_phys(RAM_BASE + 0x1044, fpscr::PR | fpscr::DN);
    bus.write_u32_phys(RAM_BASE + 0x1048, fpscr::DN);

    // Halt loop after BF falls through at 0x104C? Wait: literal pool is at 0x1040..0x104B!
    // Let's put a BRA over the literal pool right after BF, or put literal pool at 0x1050.
    // Adjust displacements so literal pool sits cleanly at 0x1050..0x105B and 0x1040 is BRA -2; NOP!
    prog[0] = mov_l_pc(4, 19); // (0x1000 & !3) + 4 + 19*4 = 0x1004 + 76 = 0x1050
    prog[1] = mov_l_pc(5, 20); // (0x1002 & !3) + 4 + 20*4 = 0x1004 + 80 = 0x1054
    prog[2] = mov_l_pc(6, 21); // (0x1004 & !3) + 4 + 21*4 = 0x1008 + 84 = 0x105C? wait:
    // Let's compute PC-relative exact:
    // 0x1000: (0x1000 & !3) + 4 + d*4 = 0x1004 + 4*d. For 0x1050: 4*d = 0x4C = 76 => d = 19.
    // 0x1002: (0x1002 & !3) + 4 + d*4 = 0x1004 + 4*d. For 0x1054: 4*d = 0x50 = 80 => d = 20.
    // 0x1004: (0x1004 & !3) + 4 + d*4 = 0x1008 + 4*d. For 0x1058: 4*d = 0x50 = 80 => d = 20.
    prog[2] = mov_l_pc(6, 20);
    bus.write_words_phys(RAM_BASE + 0x1000, &prog);
    bus.write_words_phys(RAM_BASE + 0x1040, &[bra(-2), nop()]);
    bus.write_u32_phys(RAM_BASE + 0x1050, buf_addr);
    bus.write_u32_phys(RAM_BASE + 0x1054, fpscr::PR | fpscr::DN);
    bus.write_u32_phys(RAM_BASE + 0x1058, fpscr::DN);

    let chip = fresh_chip(start_pc, P1_BASE + 0x2000);
    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());

    let script = [
        LockstepStep::new(25, 32),
        LockstepStep::new(30, 32),
        LockstepStep::new(60, 64),
        LockstepStep::new(80, 64),
    ];
    harness
        .run_script(&script)
        .expect("FPU mode transitions must lockstep bit-identically");

    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.regs.r[8], 60);
    assert!(harness.play().engine.cache_stats().hits > 0);
}

// ---------------------------------------------------------------------------
// 3. Pure idle-loop collapse (BRA -2; NOP, BT -2, TST+BT, SLEEP + IRQ wake)
// ---------------------------------------------------------------------------

#[test]
fn lockstep_pure_idle_loops_and_sleep_irq_wake() {
    let vbr = P1_BASE + 0x2000;
    let isr_pc = vbr + 0x600;
    let exit_pc = P1_BASE + 0x1100;
    let start_pc = P1_BASE + 0x1000;

    let mut bus = Sh4TestBus::new();

    // Stage 1 (0x1000): BRA -2; NOP (woken by IRQ -> ISR redirects SPC to Stage 2 at 0x1100)
    bus.write_words_phys(RAM_BASE + 0x1000, &[bra(-2), nop()]);

    // Stage 2 (0x1100): SETT; BT -2 (woken by IRQ -> ISR redirects SPC to Stage 3 at 0x1200)
    bus.write_words_phys(RAM_BASE + 0x1100, &[sett(), bt(-2)]);

    // Stage 3 (0x1200): MOV #0, R0; TST R0, R0; BT -3 (woken by IRQ -> Stage 4 at 0x1300)
    bus.write_words_phys(RAM_BASE + 0x1200, &[mov_imm(0, 0), tst(0, 0), bt(-3)]);

    // Stage 4 (0x1300): SLEEP; MOV #42, R9; BRA -2; NOP (woken by IRQ -> runs MOV #42, R9!)
    bus.write_words_phys(
        RAM_BASE + 0x1300,
        &[sleep(), mov_imm(9, 42), bra(-2), nop()],
    );

    // Interrupt handler at VBR + 0x600 (0x8C00_2600):
    // Reads next-stage PC from table pointed to by R12 (incrementing R12 by 4),
    // writes it to SPC if non-zero (for SLEEP we leave SPC alone so it resumes at MOV #42, R9!),
    // increments R11 (IRQ counter), and executes RTE; NOP!
    let isr_words = [
        add_imm(11, 1),   // 0x2600: R11 += 1 (count IRQs handled)
        mov_l_pop(12, 0), // 0x2602: R0 = *R12++ (override SPC, or 0 to keep SPC)
        tst(0, 0),        // 0x2604: T = (R0 == 0)
        bt(0),            // 0x2606: if R0 == 0 skip LDC R0, SPC (target 0x260A)
        ldc_spc(0),       // 0x2608: SPC = R0
        rte(),            // 0x260A: return from interrupt
        nop(),            // 0x260C: delay slot
    ];
    bus.write_words_phys(RAM_BASE + 0x2600, &isr_words);

    // Stage table at RAM_BASE + 0x3000:
    let table_addr = P1_BASE + 0x3000;
    bus.write_u32_phys(RAM_BASE + 0x3000, exit_pc); // Stage 1 -> Stage 2 (0x1100)
    bus.write_u32_phys(RAM_BASE + 0x3004, P1_BASE + 0x1200); // Stage 2 -> Stage 3 (0x1200)
    bus.write_u32_phys(RAM_BASE + 0x3008, P1_BASE + 0x1300); // Stage 3 -> Stage 4 (0x1300)
    bus.write_u32_phys(RAM_BASE + 0x300C, 0); // Stage 4 (SLEEP): keep SPC (0x1302)

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[12] = table_addr;
    // Also place R12 into bank 1 since exception entry switches to RB = 1!
    chip.cpu.regs.r_bank[0] = 0;

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());

    let script = [
        // Stage 1: BRA -2; NOP — 1st step compiles & runs, 2nd step collapses!
        LockstepStep::new(20, 64),
        LockstepStep::new(101, 100), // odd horizon tests exact phase clamping
        // Fire IRL level 10 (pins = 5) for 18 cycles (1 IRQ entry + ISR + RTE), then clear!
        LockstepStep::new(18, 32).with_input(Sh4Input::SetIrl(5)),
        // Stage 2: SETT; BT -2
        LockstepStep::new(80, 80).with_input(Sh4Input::SetIrl(15)),
        LockstepStep::new(18, 32).with_input(Sh4Input::SetIrl(5)),
        // Stage 3: TST + BT -3
        LockstepStep::new(90, 90).with_input(Sh4Input::SetIrl(15)),
        LockstepStep::new(18, 32).with_input(Sh4Input::SetIrl(5)),
        // Stage 4: SLEEP — enters sleep then collapses sleep cycles cleanly!
        LockstepStep::new(20, 32).with_input(Sh4Input::SetIrl(15)),
        LockstepStep::new(150, 16), // asleep: 0 insns/iter, collapses all 150 cycles!
        // Wake from SLEEP with IRL! (17 cycles: 7 entry + 10 ISR + RTE)
        LockstepStep::new(17, 32).with_input(Sh4Input::SetIrl(5)),
        LockstepStep::new(30, 32).with_input(Sh4Input::SetIrl(15)),
    ];

    let summary = harness
        .run_script(&script)
        .expect("all pure idle loops & SLEEP wakeup must lockstep bit-identically");

    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.regs.r[11], 4, "4 IRQs handled");
    assert_eq!(
        harness.exact().chip.cpu.regs.r[9],
        42,
        "post-SLEEP code ran"
    );
    assert!(
        summary.idle_cycles_skipped >= 250,
        "expected substantial idle-loop collapse, got {}",
        summary.idle_cycles_skipped
    );
    assert!(harness.play().engine.stats().idle_collapses >= 4);
    assert_eq!(isr_pc, vbr + 0x600);
}

// ---------------------------------------------------------------------------
// 4. Self-modifying code (store + OCBWB + CCR.ICI + ICBI) & DMA overwrite
// ---------------------------------------------------------------------------

#[test]
fn lockstep_self_modifying_code_and_dma_overwrite() {
    let start_pc = P1_BASE + 0x1000;
    let helper_pc = P1_BASE + 0x1800; // Separate 1 KiB code page (page +2)!
    let patch_target = P1_BASE + 0x1006; // Same-block next instruction!
    let mut bus = Sh4TestBus::new();

    // Helper on a DIFFERENT 1 KiB code page (0x1800): ADD #100, R3; RTS; NOP
    bus.write_words_phys(RAM_BASE + 0x1800, &[add_imm(3, 100), rts(), nop()]);

    // Main program at 0x1000 (1 KiB page 0x1000..0x13FF):
    //   0x1000: MOV.L @(disp,PC), R4  -> patch_target (0x1006)
    //   0x1002: MOV.L @(disp,PC), R5  -> new instruction word `ADD #7, R0`
    //   0x1004: MOV.W R5, @R4         -> SELF-MODIFIES THE VERY NEXT INSTRUCTION IN THIS BLOCK!
    //   0x1006: ADD #1, R0            -> patched to ADD #7, R0 BEFORE executing!
    //   0x1008: OCBWB @R4             -> cache-block maintenance
    //   0x100A: MOV.L @(disp,PC), R6  -> CCR address (0xFF00_001C)
    //   0x100C: MOV.L @(disp,PC), R7  -> CCR_ICI
    //   0x100E: MOV.L R7, @R6         -> write CCR.ICI (global icache invalidate!)
    //   0x1010: MOV.L @(disp,PC), R8  -> helper_pc (0x8C00_1800)
    //   0x1012: JSR @R8               -> warm cache block on page 0x1800
    //   0x1014: NOP
    // loop (0x1016):
    //   0x1016: ADD #1, R1            -> later patched by DMA to ADD #9, R1!
    //   0x1018: BRA -3                -> jump back to 0x1016 (0x1018+4 - 6 = 0x1016)
    //   0x101A: NOP
    // Literal pool at 0x1020..0x1033:
    //   0x1000: (0x1000&!3)+4 + 7*4 = 0x1004 + 28 = 0x1020
    //   0x1002: (0x1002&!3)+4 + 8*4 = 0x1004 + 32 = 0x1024
    //   0x100A: (0x100A&!3)+4 + 7*4 = 0x100C + 28 = 0x1028
    //   0x100C: (0x100C&!3)+4 + 7*4 = 0x1010 + 28 = 0x102C
    //   0x1010: (0x1010&!3)+4 + 7*4 = 0x1014 + 28 = 0x1030
    let main_words = [
        mov_l_pc(4, 7),
        mov_l_pc(5, 8),
        mov_w_store(5, 4),
        add_imm(0, 1), // overwritten to add_imm(0, 7)!
        ocbwb(4),
        mov_l_pc(6, 7),
        mov_l_pc(7, 7),
        mov_l_store(7, 6),
        mov_l_pc(8, 7),
        jsr(8),
        nop(),
        add_imm(1, 1), // 0x1016: overwritten by DMA to add_imm(1, 9)!
        bra(-3),       // 0x1018: (0x1018 + 4) - 6 = 0x1016
        nop(),         // 0x101A
    ];
    bus.write_words_phys(RAM_BASE + 0x1000, &main_words);
    bus.write_u32_phys(RAM_BASE + 0x1020, patch_target);
    bus.write_u32_phys(RAM_BASE + 0x1024, u32::from(add_imm(0, 7)));
    bus.write_u32_phys(RAM_BASE + 0x1028, CCR);
    bus.write_u32_phys(RAM_BASE + 0x102C, CCR_ICI);
    bus.write_u32_phys(RAM_BASE + 0x1030, helper_pc);

    // Also stage an on-chip DMAC transfer that overwrites 0x1016 with `ADD #20, R1` later!
    let dma_src = RAM_BASE + 0x5000;
    bus.write_words_phys(dma_src, &[add_imm(1, 20), bra(-3)]);

    let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
    // Pre-program DMAC channel 0 (source = dma_src, dest = RAM_BASE + 0x1016, 2 bytes word transfer)
    let _ = chip.on_chip.dmac.write(SAR0, dma_src);
    let _ = chip.on_chip.dmac.write(DAR0, RAM_BASE + 0x1016);
    let _ = chip.on_chip.dmac.write(DMATCR0, 1);
    // TS=2 (word, 2 bytes), RS=4 (auto-request), DE=1; DMAOR.DME=1
    let _ = chip.on_chip.dmac.write(CHCR0, (2 << 4) | (4 << 8) | 1);
    let _ = chip.on_chip.dmac.write(DMAOR, 1);

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());

    // Step 1: runs same-block SMC (`ADD #1` -> `ADD #7`), `OCBWB`, `CCR.ICI`, calls helper on page 0x1800,
    // and runs several iterations of `ADD #1, R1`.
    harness
        .step(LockstepStep::new(50, 64))
        .expect("same-block SMC + OCBWB + CCR.ICI must lockstep");
    assert_eq!(harness.exact().chip.cpu.regs.r[0], 7, "patched ADD #7 ran");
    assert_eq!(harness.exact().chip.cpu.regs.r[3], 100, "helper ran");
    let r1_before_dma = harness.exact().chip.cpu.regs.r[1];
    assert!(r1_before_dma > 0);

    // Verify helper block at page 0x1800 is cached.
    let helper_page_key = {
        let mut tmp = harness.play().chip;
        tmp.cpu.regs.pc = helper_pc;
        harness.play().engine.current_key(&tmp)
    };
    assert!(
        harness
            .play()
            .engine
            .cache()
            .peek(&helper_page_key)
            .is_some(),
        "helper block on separate page must be cached"
    );

    // Step 2: External DMA overwrites 0x1016 (`ADD #1, R1` -> `ADD #9, R1`), followed by explicit ICBI!
    harness
        .step(
            LockstepStep::new(30, 32).with_input(Sh4Input::DmaWriteWords {
                phys_addr: RAM_BASE + 0x1016,
                words: [add_imm(1, 9), 0],
                count: 1,
            }),
        )
        .expect("external DMA code overwrite must lockstep");
    assert!(
        harness
            .play()
            .engine
            .cache()
            .peek(&helper_page_key)
            .is_some(),
        "surgical DMA invalidation must keep unrelated code page 0x1800 cached!"
    );
    let r1_after_ext_dma = harness.exact().chip.cpu.regs.r[1];
    assert!(
        r1_after_ext_dma >= r1_before_dma + 9,
        "DMA-patched ADD #9 must execute"
    );

    // Step 3: Explicit ICBI + On-chip DMAC transfer overwrites 0x1016 -> `ADD #20, R1`!
    harness
        .step(LockstepStep::new(20, 32).with_input(Sh4Input::Icbi(RAM_BASE + 0x1016)))
        .expect("explicit ICBI must lockstep");
    harness
        .step(LockstepStep::new(30, 32).with_input(Sh4Input::StepOnChipDma))
        .expect("on-chip DMAC code overwrite must lockstep");

    let r1_after_onchip_dma = harness.exact().chip.cpu.regs.r[1];
    assert!(
        r1_after_onchip_dma >= r1_after_ext_dma + 20,
        "on-chip DMAC patched ADD #20 must execute"
    );
    assert_eq!(harness.exact().chip, harness.play().chip);

    let stats = harness.play().engine.stats();
    assert!(stats.write_invalidations >= 3);
    assert!(stats.cache_flush_invalidations >= 2);
    assert!(stats.global_invalidations >= 1);
}

// ---------------------------------------------------------------------------
// 5. MMU P0 execution + PTEH.ASID switch + same-ASID remap + TLB miss + RTE
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn lockstep_mmu_p0_asid_switch_remap_and_tlb_miss() {
    let vbr = P1_BASE + 0x2000;
    let start_pc = P1_BASE + 0x1000;
    let p0_fn = 0x0000_1000_u32;
    let p0_unmapped = 0x0000_9000_u32;

    let phys_a = RAM_BASE + 0x1_0000; // ASID 1 initial: ADD #10, R0; RTS; NOP
    let phys_b = RAM_BASE + 0x1_1000; // ASID 2:         ADD #20, R0; RTS; NOP
    let phys_c = RAM_BASE + 0x1_2000; // ASID 1 remap:   ADD #50, R0; RTS; NOP
    let phys_d = RAM_BASE + 0x1_3000; // Unmapped page:  ADD #77, R0; RTS; NOP

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(phys_a, &[add_imm(0, 10), rts(), nop()]);
    bus.write_words_phys(phys_b, &[add_imm(0, 20), rts(), nop()]);
    bus.write_words_phys(phys_c, &[add_imm(0, 50), rts(), nop()]);
    bus.write_words_phys(phys_d, &[add_imm(0, 77), rts(), nop()]);

    // TLB miss handler at VBR + 0x400 (P1_BASE + 0x2400):
    // Maps p0_unmapped (ASID 1) -> phys_d (4 KiB page) via PTEL + LDTLB, increments R10, RTE!
    let tlb_handler_words = [
        add_imm(10, 1),    // 0x2400: R10 += 1 (TLB miss counter)
        mov_l_pc(4, 3),    // 0x2402: R4 = PTEL_ADDR (at 0x2410)
        mov_l_pc(5, 3),    // 0x2404: R5 = ptel_d    (at 0x2414)
        mov_l_store(5, 4), // 0x2406: *PTEL = ptel_d (PTEH already has VPN | ASID!)
        ldtlb(),           // 0x2408: load UTLB entry
        rte(),             // 0x240A: resume faulting fetch at p0_unmapped
        nop(),             // 0x240C
        nop(),             // 0x240E
    ];
    bus.write_words_phys(RAM_BASE + 0x2400, &tlb_handler_words);
    let page_4k_open = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);
    bus.write_u32_phys(RAM_BASE + 0x2410, PTEL);
    bus.write_u32_phys(RAM_BASE + 0x2414, phys_d | page_4k_open);

    // Driver program in P1 (0x8C00_1000):
    // 1. Call p0_fn under ASID 1 (+10 -> R0 = 10)
    // 2. Switch PTEH.ASID = 2, call p0_fn (+20 -> R0 = 30)
    // 3. Switch PTEH.ASID = 1, call p0_fn (cache HIT! +10 -> R0 = 40)
    // 4. Same-ASID remap of ASID 1's p0_fn -> phys_c via associative UTLB invalidate + LDTLB,
    //    call p0_fn (+50 -> R0 = 90)
    // 5. Switch back to ASID 2, call p0_fn (ASID 2 block still valid! +20 -> R0 = 110)
    // 6. Switch to ASID 1, call p0_unmapped -> InstructionTlbMiss -> handler maps phys_d -> RTE -> (+77 -> R0 = 187)
    // 7. Halt spin: BRA -2; NOP
    let main_words = [
        mov_l_pc(4, 15), // 0x1000 -> 0x1040: R4 = PTEH
        mov_l_pc(5, 16), // 0x1002 -> 0x1044: R5 = p0_fn
        mov_l_pc(6, 16), // 0x1004 -> 0x1048: R6 = PTEL
        mov_l_pc(7, 17), // 0x1006 -> 0x104C: R7 = phys_c | page_4k_open
        // Call p0_fn (ASID 1):
        jsr(5), // 0x1008
        nop(),  // 0x100A
        // Switch PTEH.ASID = 2:
        mov_imm(1, 2),     // 0x100C
        mov_l_store(1, 4), // 0x100E: PTEH = 2
        jsr(5),            // 0x1010: call p0_fn (ASID 2)
        nop(),             // 0x1012
        // Switch back to PTEH.ASID = 1:
        mov_imm(1, 1),     // 0x1014
        mov_l_store(1, 4), // 0x1016: PTEH = 1
        jsr(5),            // 0x1018: call p0_fn (ASID 1 — cache hit!)
        nop(),             // 0x101A
        // Associative UTLB invalidate of old ASID 1 entry at p0_fn (clears V in UTLB & ITLB):
        mov_l_pc(8, 13), // 0x101C -> (0x101C&!3)+4 + 13*4 = 0x1020+52 = 0x1054: R8 = 0xF600_0080
        mov_l_pc(9, 13), // 0x101E -> 0x1020+52? Wait: (0x101E&!3)+4 = 0x1020, +14*4 = 0x1058
        mov_l_store(9, 8), // 0x1020: associative write clears old p0_fn (ASID 1) V bit!
        // Remap p0_fn (ASID 1) -> phys_c via PTEH + PTEL + LDTLB:
        mov_l_store(9, 4), // 0x1022: PTEH = p0_fn | 1
        mov_l_store(7, 6), // 0x1024: PTEL = phys_c | page_4k_open
        ldtlb(),           // 0x1026: load new UTLB mapping for ASID 1!
        jsr(5),            // 0x1028: call remapped p0_fn (ASID 1 -> +50!)
        nop(),             // 0x102A
        // Switch back to ASID 2 and verify ASID 2 still works (+20):
        mov_imm(1, 2),     // 0x102C
        mov_l_store(1, 4), // 0x102E: PTEH = 2
        jsr(5),            // 0x1030: call p0_fn (ASID 2 -> +20!)
        nop(),             // 0x1032
        // Switch to ASID 1 and call unmapped p0_unmapped (triggers InstructionTlbMiss!):
        mov_imm(1, 1),     // 0x1034
        mov_l_store(1, 4), // 0x1036: PTEH = 1
        mov_l_pc(2, 7),    // 0x1038 -> (0x1038&!3)+4 + 7*4 = 0x103C+28 = 0x1058? Let's use 0x105C!
        jsr(2),            // 0x103A
        nop(),             // 0x103C
        bra(-2),           // 0x103E -> halt!
        nop(),             // 0x1040 (shift literal pool to 0x1044!)
    ];
    let mut prog = main_words;
    // Literal pool at 0x1044..0x105F:
    // 0x1000: (0x1000&!3)+4 = 0x1004. 0x1044 - 0x1004 = 0x40 = 16*4 => disp = 16
    // 0x1002: (0x1002&!3)+4 = 0x1004. 0x1048 - 0x1004 = 0x44 = 17*4 => disp = 17
    // 0x1004: (0x1004&!3)+4 = 0x1008. 0x104C - 0x1008 = 0x44 = 17*4 => disp = 17
    // 0x1006: (0x1006&!3)+4 = 0x1008. 0x1050 - 0x1008 = 0x48 = 18*4 => disp = 18
    // 0x101C: (0x101C&!3)+4 = 0x1020. 0x1054 - 0x1020 = 0x34 = 13*4 => disp = 13
    // 0x101E: (0x101E&!3)+4 = 0x1020. 0x1058 - 0x1020 = 0x38 = 14*4 => disp = 14
    // 0x1038: (0x1038&!3)+4 = 0x103C. 0x105C - 0x103C = 0x20 = 8*4  => disp = 8
    prog[0] = mov_l_pc(4, 16);
    prog[1] = mov_l_pc(5, 17);
    prog[2] = mov_l_pc(6, 17);
    prog[3] = mov_l_pc(7, 18);
    prog[14] = mov_l_pc(8, 13);
    prog[15] = mov_l_pc(9, 14);
    prog[28] = mov_l_pc(2, 8);

    bus.write_words_phys(RAM_BASE + 0x1000, &prog);
    bus.write_u32_phys(RAM_BASE + 0x1044, PTEH);
    bus.write_u32_phys(RAM_BASE + 0x1048, p0_fn);
    bus.write_u32_phys(RAM_BASE + 0x104C, PTEL);
    bus.write_u32_phys(RAM_BASE + 0x1050, phys_c | page_4k_open);
    bus.write_u32_phys(RAM_BASE + 0x1054, 0xF600_0080); // associative UTLB write
    bus.write_u32_phys(RAM_BASE + 0x1058, p0_fn | 1); // VPN | ASID 1 (V=0 for invalidate)
    bus.write_u32_phys(RAM_BASE + 0x105C, p0_unmapped);

    let mut chip = fresh_chip(start_pc, vbr);
    // Pre-populate UTLB[0] = (p0_fn, ASID 1 -> phys_a), UTLB[1] = (p0_fn, ASID 2 -> phys_b)
    // and enable MMUCR.AT = 1 with initial PTEH.ASID = 1, URC = 2.
    let _ = chip.on_chip.mmu.write(0xF600_0000, p0_fn | 1 | (1 << 8));
    let _ = chip.on_chip.mmu.write(0xF700_0000, phys_a | page_4k_open);
    let _ = chip.on_chip.mmu.write(0xF600_0100, p0_fn | 2 | (1 << 8));
    let _ = chip.on_chip.mmu.write(0xF700_0100, phys_b | page_4k_open);
    let _ = chip.on_chip.mmu.write(PTEH, 1);
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT | (2 << 10));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());

    let script = [
        LockstepStep::new(20, 32),
        LockstepStep::new(25, 32),
        LockstepStep::new(30, 32),
        LockstepStep::new(40, 32),
        LockstepStep::new(80, 64),
    ];
    let summary = harness
        .run_script(&script)
        .expect("MMU P0 + ASID switch + remap + TLB miss must lockstep bit-identically");

    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(
        harness.exact().chip.cpu.regs.r[0],
        10 + 20 + 10 + 50 + 20 + 77,
        "all ASID 1/2/remap/TLB-miss P0 calls must accumulate identically"
    );
    assert_eq!(
        harness.exact().chip.cpu.regs.r[10],
        1,
        "InstructionTlbMiss handler must have fired once"
    );
    assert_eq!(summary.total_exceptions, 1);
    assert!(harness.play().engine.stats().asid_invalidations >= 2);
}

// ---------------------------------------------------------------------------
// 6. Forced guard-failure, cross-page delay slot, MMIO DeviceSync, UBC break
// ---------------------------------------------------------------------------

#[test]
fn lockstep_forced_fallback_cross_page_delay_slot_mmio_and_ubc() {
    let vbr = P1_BASE + 0x2000;
    let start_pc = P1_BASE + 0x13F4; // Ends right on a 1 KiB page boundary at 0x13FE!
    let next_page_target = P1_BASE + 0x1420;
    let mmio_reg = 0xA05F_0010_u32; // P2 -> physical MMIO_BASE + 0x10

    let mut bus = Sh4TestBus::new();

    // 0x13F4..0x1401:
    //   0x13F4: MOV #5, R0
    //   0x13F6: MOV.L @(disp,PC), R4 -> mmio_reg (at 0x1410)
    //   0x13F8: MOV.L R0, @R4        -> MMIO write (DeviceSync!)
    //   0x13FA: MOV.L @R4, R1        -> MMIO read  (DeviceSync!)
    //   0x13FC: ADD R1, R0           -> R0 = 10
    //   0x13FE: BRA next_page_target -> CROSS-PAGE DELAY SLOT! (slot at 0x1400 in next 1 KiB page!)
    //   0x1400: ADD #3, R0           -> delay slot on next 1 KiB page! (R0 = 13)
    let words = [
        mov_imm(0, 5),
        mov_l_pc(4, 6), // (0x13F6 & !3) + 4 + 6*4 = 0x13F4 + 4 + 24 = 0x1410
        mov_l_store(0, 4),
        mov_l_load(4, 1),
        add_reg(1, 0),
        bra(15), // (0x13FE + 4) + 15*2 = 0x1402 + 30 = 0x1420
        add_imm(0, 3),
    ];
    bus.write_words_phys(RAM_BASE + 0x13F4, &words);
    bus.write_u32_phys(RAM_BASE + 0x1410, mmio_reg);

    // At 0x1420: arm UBC break-before on 0x1430, then run through 0x1430!
    //   0x1420: MOV.L @(disp,PC), R5 -> BARA (0xFF20_0000, at 0x1440)
    //   0x1422: MOV.L @(disp,PC), R6 -> 0x8C00_1430 (at 0x1444)
    //   0x1424: MOV.L R6, @R5        -> BARA = 0x8C00_1430
    //   0x1426: MOV.L @(disp,PC), R5 -> BAMRA (0xFF20_0004, at 0x1448)
    //   0x1428: MOV #4, R6           -> BASM=1 (ignore ASID)
    //   0x142A: MOV.L R6, @R5
    //   0x142C: MOV.L @(disp,PC), R5 -> BBRA (0xFF20_0008, at 0x144C)
    //   0x142E: MOV #0x14, R6        -> FETCH | READ
    //   0x1430: MOV.W R6, @R5        -> arms UBC right before 0x1432!
    //   0x1432: ADD #99, R0          -> UBC break-before fires here (if BARA = 0x1432)!
    //   0x1434: BRA -2; NOP
    let ubc_setup = [
        mov_l_pc(5, 7),    // 0x1420 -> 0x1424 + 28 = 0x1440
        mov_l_pc(6, 8),    // 0x1422 -> 0x1424 + 32 = 0x1444
        mov_l_store(6, 5), // 0x1424: BARA = 0x8C00_1432
        mov_l_pc(5, 8),    // 0x1426 -> 0x1428 + 32 = 0x1448
        mov_imm(6, 4),     // 0x1428: BASM
        mov_l_store(6, 5), // 0x142A: BAMRA = 4
        mov_l_pc(5, 7),    // 0x142C -> 0x1430 + 28 = 0x144C
        mov_imm(6, 0x14),  // 0x142E: BBR_FETCH | BBR_READ
        mov_w_store(6, 5), // 0x1430: BBRA = 0x14 (UBC armed!)
        add_imm(0, 99),    // 0x1432: triggers UserBreakBefore!
        bra(-2),           // 0x1434
        nop(),             // 0x1436
    ];
    bus.write_words_phys(RAM_BASE + 0x1420, &ubc_setup);
    bus.write_u32_phys(RAM_BASE + 0x1440, BARA);
    bus.write_u32_phys(RAM_BASE + 0x1444, P1_BASE + 0x1432);
    bus.write_u32_phys(RAM_BASE + 0x1448, BAMRA);
    bus.write_u32_phys(RAM_BASE + 0x144C, BBRA);

    // General exception handler at VBR + 0x100 (0x8C00_2100) for UBC UserBreakBefore:
    // Disables BBRA, sets R13 = 7, RTE (resumes 0x1432: ADD #99, R0)!
    let ubc_handler = [
        mov_l_pc(5, 3),    // 0x2100 -> 0x2104 + 12 = 0x2110 (BBRA)
        mov_imm(6, 0),     // 0x2102: disable channel A
        mov_w_store(6, 5), // 0x2104: BBRA = 0
        mov_imm(13, 7),    // 0x2106: R13 = 7
        rte(),             // 0x2108
        nop(),             // 0x210A
        nop(),
        nop(),
    ];
    bus.write_words_phys(RAM_BASE + 0x2100, &ubc_handler);
    bus.write_u32_phys(RAM_BASE + 0x2110, BBRA);

    let chip = fresh_chip(start_pc, vbr);
    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());

    let script = [
        // Step 0: Force guard failure right at start!
        LockstepStep::new(6, 16).with_forced_fallback(FallbackReason::ForcedByTest),
        // Step 1: MMIO read + cross-page BRA at 0x13FE!
        LockstepStep::new(15, 16),
        // Step 2: Force guard failure mid-UBC setup!
        LockstepStep::new(15, 16).with_forced_fallback(FallbackReason::ForcedByTest),
        // Step 3: UBC arms & UserBreakBefore fires -> handler disables UBC -> RTE -> ADD #99!
        LockstepStep::new(60, 64),
        // Step 4: Force guard failure once more during spin!
        LockstepStep::new(12, 16).with_forced_fallback(FallbackReason::ForcedByTest),
    ];

    let summary = harness
        .run_script(&script)
        .expect("forced fallback, cross-page delay slot, MMIO, and UBC must lockstep");

    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.regs.r[0], 5 + 5 + 3 + 99);
    assert_eq!(harness.exact().chip.cpu.regs.r[13], 7);
    assert!(summary.play_fallbacks >= 3);
    assert_eq!(summary.total_exceptions, 1);
    assert_eq!(next_page_target, P1_BASE + 0x1420);

    // Also verify fetching directly from non-executable MMIO space falls back cleanly
    // with `FallbackReason::UnmappedOrMmioFetch` before any side effect!
    let mmio_fetch_chip = fresh_chip(0xA05F_0000, vbr);
    let mut mmio_bus = Sh4TestBus::new();
    mmio_bus.mmio[0..2].copy_from_slice(&nop().to_le_bytes());
    let mut mmio_harness = make_harness(&mmio_fetch_chip, mmio_bus, Sh4PlayConfig::new());
    mmio_harness
        .step(LockstepStep::new(20, 4))
        .expect("non-executable MMIO fetch must fall back cleanly to Exact");
    assert_eq!(mmio_harness.exact().chip, mmio_harness.play().chip);
    assert!(mmio_harness.play().engine.stats().exact_fallbacks >= 1);
    assert_eq!(mmio_harness.play().engine.stats().blocks_compiled, 0);
}

// ---------------------------------------------------------------------------
// 7. Mutant divergence tests proving LockstepHarness pinpoints every bug
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn lockstep_mutant_divergence_pinpoints_exact_mismatch() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;
    let data_addr = P1_BASE + 0x8000;

    let mut bus = Sh4TestBus::new();
    let prog = [
        mov_l_pc(4, 3),    // 0x1000 -> 0x1010: R4 = data_addr
        mov_imm(0, 1),     // 0x1002: R0 = 1
        add_imm(0, 2),     // 0x1004: R0 = 3
        mov_l_store(0, 4), // 0x1006: *data_addr = 3
        trapa(5),          // 0x1008: raises TRAPA #5 -> VBR + 0x100
        bra(-2),           // 0x100A
        nop(),             // 0x100C
        nop(),             // 0x100E
    ];
    bus.write_words_phys(RAM_BASE + 0x1000, &prog);
    bus.write_u32_phys(RAM_BASE + 0x1010, data_addr);
    bus.write_words_phys(RAM_BASE + 0x2100, &[rte(), nop()]);

    let chip = fresh_chip(start_pc, vbr);

    // Mutant 1: Register corruption (R0)
    {
        let exact = ExactSh4Subject::new(&chip, bus.clone());
        let play = PlaySh4Subject::new(&chip, bus.clone(), Sh4PlayConfig::new())
            .with_mutant(PlayMutant::CorruptR0);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
        let LockstepError::Divergence(report) = h.step(LockstepStep::new(4, 4)).unwrap_err();
        assert_eq!(report.step_index, 0);
        assert_eq!(
            report.kind,
            DivergenceKind::RegisterMismatch(StateDiff {
                field: "R0",
                expected: 3,
                actual: 2,
            })
        );
    }

    // Mutant 2: Off-by-one cycle count
    {
        let exact = ExactSh4Subject::new(&chip, bus.clone());
        let play = PlaySh4Subject::new(&chip, bus.clone(), Sh4PlayConfig::new())
            .with_mutant(PlayMutant::OffByOneCycle);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
        let LockstepError::Divergence(report) = h.step(LockstepStep::new(4, 4)).unwrap_err();
        assert_eq!(
            report.kind,
            DivergenceKind::CycleMismatch {
                expected: 4,
                actual: 5,
            }
        );
    }

    // Mutant 3: Corrupted bus write value
    {
        let exact = ExactSh4Subject::new(&chip, bus.clone());
        let play = PlaySh4Subject::new(&chip, bus.clone(), Sh4PlayConfig::new())
            .with_mutant(PlayMutant::CorruptBusWrite);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
        let LockstepError::Divergence(report) = h.step(LockstepStep::new(5, 5)).unwrap_err();
        assert!(
            matches!(report.kind, DivergenceKind::BusEventMismatch { .. }),
            "expected BusEventMismatch, got {:?}",
            report.kind
        );
    }

    // Mutant 4: Dropped exception event (TRAPA)
    {
        let exact = ExactSh4Subject::new(&chip, bus.clone());
        let play = PlaySh4Subject::new(&chip, bus.clone(), Sh4PlayConfig::new())
            .with_mutant(PlayMutant::DropException);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
        let LockstepError::Divergence(report) = h.step(LockstepStep::new(20, 16)).unwrap_err();
        assert_eq!(
            report.kind,
            DivergenceKind::ExceptionCountMismatch {
                expected: 1,
                actual: 0,
            }
        );
    }

    // Mutant 5: Ignored forced guard failure
    {
        let exact = ExactSh4Subject::new(&chip, bus.clone());
        let play = PlaySh4Subject::new(&chip, bus.clone(), Sh4PlayConfig::new())
            .with_mutant(PlayMutant::IgnoreForcedFallback);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
        let LockstepError::Divergence(report) = h
            .step(LockstepStep::new(4, 4).with_forced_fallback(FallbackReason::ForcedByTest))
            .unwrap_err();
        assert_eq!(
            report.kind,
            DivergenceKind::ForcedFallbackNotTaken {
                requested: FallbackReason::ForcedByTest,
            }
        );
    }

    // Mutant 6: Skipped DMA code-page invalidation -> Play executes stale cached code!
    {
        let mut smc_bus = Sh4TestBus::new();
        smc_bus.write_words_phys(RAM_BASE + 0x1000, &[add_imm(0, 1), bra(-3), nop()]);
        let smc_chip = fresh_chip(start_pc, vbr);
        let exact = ExactSh4Subject::new(&smc_chip, smc_bus.clone());
        let play = PlaySh4Subject::new(&smc_chip, smc_bus, Sh4PlayConfig::new())
            .with_mutant(PlayMutant::SkipDmaInvalidation);
        let mut h = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());

        // Step 0 warms the block cache at 0x8C00_1000 (`ADD #1, R0`).
        h.step(LockstepStep::new(6, 8)).expect("warm step matches");
        // Step 1 overwrites 0x1000 via DMA with `ADD #9, R0`, but mutant skips invalidation!
        let LockstepError::Divergence(report) = h
            .step(LockstepStep::new(6, 8).with_input(Sh4Input::DmaWriteWords {
                phys_addr: RAM_BASE + 0x1000,
                words: [add_imm(0, 9), 0],
                count: 1,
            }))
            .unwrap_err();
        assert_eq!(report.step_index, 1);
        assert!(
            matches!(
                report.kind,
                DivergenceKind::RegisterMismatch(StateDiff { field: "R0", .. })
            ),
            "expected stale-code R0 mismatch, got {:?}",
            report.kind
        );
    }
}

// ---------------------------------------------------------------------------
// 8. Verify P2 (uncached physical) & P3 (MMU-translated kernel) execution
// ---------------------------------------------------------------------------

#[test]
fn lockstep_p2_physical_and_p3_translated_execution() {
    let vbr = P1_BASE + 0x2000;
    let p2_pc = P2_BASE + 0x1000;
    let p3_pc = 0xC000_2000_u32;
    let phys_p3 = RAM_BASE + 0x1_4000;

    let mut bus = Sh4TestBus::new();
    // P2 code calls P3 translated function via JSR, then halts.
    bus.write_words_phys(
        RAM_BASE + 0x1000,
        &[
            mov_l_pc(4, 2), // (0x1000&!3)+4 + 2*4 = 0x100C: R4 = p3_pc
            jsr(4),         // 0x1002
            add_imm(0, 5),  // 0x1004 (delay slot: R0 = 5)
            bra(-2),        // 0x1006
            nop(),          // 0x1008
            nop(),          // 0x100A
        ],
    );
    bus.write_u32_phys(RAM_BASE + 0x100C, p3_pc);
    bus.write_words_phys(phys_p3, &[add_imm(0, 17), rts(), nop()]);

    let mut chip = fresh_chip(p2_pc, vbr);
    let page_4k_open = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);
    let _ = chip.on_chip.mmu.write(0xF600_0000, p3_pc | 3 | (1 << 8));
    let _ = chip.on_chip.mmu.write(0xF700_0000, phys_p3 | page_4k_open);
    let _ = chip.on_chip.mmu.write(PTEH, 3);
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    harness
        .run_script(&[LockstepStep::new(40, 32)])
        .expect("P2 physical and P3 MMU-translated code must lockstep bit-identically");

    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.regs.r[0], 22);
}

// ---------------------------------------------------------------------------
// 9. Review regression tests (Muse Spark 1.3 & CodeRabbit items 1..11)
// ---------------------------------------------------------------------------

#[test]
fn regression_default_code_memory_policy_is_fail_safe_conservative() {
    assert!(!DefaultCodeMemory.is_executable(RAM_BASE));
    assert!(DefaultCodeMemory.is_mmio(RAM_BASE));
    assert!(AllRamCodeMemory.is_executable(RAM_BASE));
    assert!(!AllRamCodeMemory.is_mmio(RAM_BASE));

    let start_pc = P1_BASE + 0x1000;
    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[add_imm(0, 5), nop()]);
    let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
    let mut engine = Sh4PlayEngine::with_defaults();
    let mut driver = BlockDriver::new();

    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 10, 4);
    let step = {
        let mut exec = engine.bind(&mut chip, &mut bus);
        driver.step(&mut exec, budget).expect("clean fallback")
    };
    assert!(step.fell_back_to_exact);
    assert_eq!(
        step.fallback_reason,
        Some(FallbackReason::UnmappedOrMmioFetch)
    );
    assert_eq!(engine.stats().blocks_compiled, 0);
    assert_eq!(chip.cpu.regs.r[0], 5);
}

/// A block never runs an instruction of two accesses when one can reach a
/// device: it ends before it, and before the branch when it is in a delay slot.
#[test]
fn a_block_ends_before_two_accesses_that_can_reach_a_device() {
    let start_pc = P1_BASE + 0x1000;
    let ram_word = P1_BASE + 0x8000;
    let other_ram_word = P1_BASE + 0x8010;
    let mmio_word = 0xA05F_0010_u32;
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 20, 2);

    // MAC.L @R4+, @R5+ reads @R5 first, then @R4.
    for program in [[mac_l(4, 5), nop()], [bra(0), mac_l(4, 5)]] {
        for (first, second) in [
            (mmio_word, ram_word),
            (ram_word, mmio_word),
            (other_ram_word, ram_word),
        ] {
            let mut bus = Sh4TestBus::new();
            bus.write_words_phys(RAM_BASE + 0x1000, &program);
            for at in [ram_word, other_ram_word] {
                bus.write_u32_phys(at - P1_BASE + RAM_BASE, 3);
            }
            bus.mmio[0x10..0x14].copy_from_slice(&7_u32.to_le_bytes());
            let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
            chip.cpu.regs.r[5] = first;
            chip.cpu.regs.r[4] = second;
            let (mut exact, mut exact_bus) = (chip, bus.clone());
            let before = chip;

            let mut engine = Sh4PlayEngine::with_defaults();
            let mut driver = BlockDriver::new();
            let step = {
                let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
                driver.step(&mut exec, budget).expect("block step")
            };
            assert!(!step.fell_back_to_exact);
            if first != mmio_word && second != mmio_word {
                assert!(step.outcome.cycles_consumed > 0);
                assert_eq!(chip.cpu.regs.macl, 9, "plain memory stays in the block");
                continue;
            }
            assert_eq!(step.outcome.cycles_consumed, 0);
            assert_eq!(step.outcome.instructions_retired, 0);
            assert_eq!(chip, before);
            assert!(bus.bus_log.is_empty());

            // The parts give what Exact gives.
            let _ = exact.step(&mut exact_bus);
            let mut parts = 0;
            while engine
                .step_part_with_policy(&mut chip, &mut bus, &TestMemoryPolicy)
                .0
                .is_none()
            {
                parts += 1;
                assert!(parts < 8, "the instruction does not end");
            }
            assert!(parts > 0);
            assert_eq!(chip.cpu.regs.macl, 21);
            assert_eq!(chip, exact);
            assert_eq!(bus.bus_log, exact_bus.bus_log);
        }
    }
}

#[test]
fn lockstep_two_accesses_in_one_instruction_on_a_device() {
    let start_pc = P1_BASE + 0x1000;
    let ram_word = P1_BASE + 0x8000;
    let mmio_word = 0xA05F_0010_u32;

    for program in [
        [mac_l(4, 5), nop(), add_imm(0, 1), bra(-2), nop()],
        [bra(0), mac_l(4, 5), add_imm(0, 1), bra(-2), nop()],
    ] {
        for (first, second) in [(mmio_word, ram_word), (ram_word, mmio_word)] {
            let mut bus = Sh4TestBus::new();
            bus.write_words_phys(RAM_BASE + 0x1000, &program);
            bus.write_u32_phys(RAM_BASE + 0x8000, 3);
            bus.mmio[0x10..0x14].copy_from_slice(&7_u32.to_le_bytes());
            let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
            chip.cpu.regs.r[5] = first;
            chip.cpu.regs.r[4] = second;

            let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
            harness
                .run_script(&[LockstepStep::new(20, 16), LockstepStep::new(20, 16)])
                .expect("an access pair on a device must lockstep");
            assert_eq!(harness.exact().chip, harness.play().chip);
            assert_eq!(harness.play().chip.cpu.regs.macl, 21);
            assert_eq!(harness.play().chip.cpu.regs.r[0], 1);
        }
    }
}

#[test]
fn regression_dma_unit_into_area7_or_p4_invalidates_cached_blocks() {
    let start_pc = P1_BASE + 0x1000;
    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[add_imm(0, 1), bra(-3), nop()]);
    // Source word in RAM: MMUCR value with TI=1 to invalidate TLB via DMA into P4/Area-7!
    let dma_src = RAM_BASE + 0x5000;
    bus.write_u32_phys(dma_src, 1 << 2);

    let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
    let mut engine = Sh4PlayEngine::with_defaults();
    let mut driver = BlockDriver::new();

    // Warm the block cache at 0x8C00_1000.
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 10, 8);
    {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        let _ = driver.step(&mut exec, budget).expect("warm block");
    }
    assert!(!engine.cache().is_empty(), "block cache should be warm");

    // Program DMAC channel 0 to write 4 bytes from RAM to Area-7 MMUCR (`0x1F00_0010`).
    // RS=5 selects auto-request Memory -> Register (Area-7/P4).
    let _ = chip.on_chip.dmac.write(SAR0, dma_src);
    let _ = chip.on_chip.dmac.write(DAR0, 0x1F00_0010);
    let _ = chip.on_chip.dmac.write(DMATCR0, 1);
    let _ = chip.on_chip.dmac.write(CHCR0, (3 << 4) | (5 << 8) | 1); // TS=3 (longword), RS=5 (mem->reg), DE=1
    let _ = chip.on_chip.dmac.write(DMAOR, 1);

    let before_globals = engine.stats().global_invalidations;
    let unit = engine.dma_unit(&mut chip, &mut bus);
    assert!(unit.is_some());
    assert!(
        engine.cache().is_empty(),
        "DMA into Area-7/P4 must invalidate cached blocks"
    );
    assert_eq!(engine.stats().global_invalidations, before_globals + 1);
}

#[test]
fn regression_cache_hit_rejects_mismatched_phys_start_after_ldtlb_and_itlb_eviction() {
    let p0_pc = 0x0000_1000_u32;
    let phys_a = RAM_BASE + 0x1_0000;
    let phys_b = RAM_BASE + 0x1_1000;
    let page_4k_open = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(phys_a, &[add_imm(0, 10), rts(), nop()]);
    bus.write_words_phys(phys_b, &[add_imm(0, 55), rts(), nop()]);

    let mut chip = fresh_chip(p0_pc, P1_BASE + 0x2000);
    chip.cpu.regs.pr = p0_pc;
    // Map P0 0x1000 (ASID 1) -> phys_a in UTLB[0].
    let _ = chip.on_chip.mmu.write(0xF600_0000, p0_pc | 1 | (1 << 8));
    let _ = chip.on_chip.mmu.write(0xF700_0000, phys_a | page_4k_open);
    let _ = chip.on_chip.mmu.write(PTEH, 1);
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

    let mut engine = Sh4PlayEngine::with_defaults();
    let mut driver = BlockDriver::new();
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 10, 8);

    // Warm BlockCache at (pc=0x1000, asid=1) -> phys_a.
    {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        let _ = driver.step(&mut exec, budget).expect("run phys_a");
    }
    assert_eq!(chip.cpu.regs.r[0], 10);

    // Simulate UTLB remap + ITLB eviction resolving the same virtual PC to phys_b
    // without bumping the tracker's ASID epoch (so lookup_key could alias).
    let _ = chip.on_chip.mmu.write(0xF700_0000, phys_b | page_4k_open);
    // Evict all 4 ITLB entries (first fill used oldest entry 3 under reset LRUI=0).
    for idx in 0..4_u32 {
        let _ = chip.on_chip.mmu.write(0xF200_0000 | (idx << 8), 0);
    }

    // Next step must reject the cached phys_a block because cached.phys_start != phys_b!
    {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        let _ = driver.step(&mut exec, budget).expect("run phys_b");
    }
    assert_eq!(
        chip.cpu.regs.r[0], 65,
        "must compile & execute phys_b (+55), not stale cached phys_a (+10)"
    );
}

#[test]
fn regression_cost_prediction_never_reads_mmio_speculatively() {
    #[derive(Default)]
    struct ReadCountingMmioBus {
        read16_calls: u32,
        fetch16_calls: u32,
    }

    impl External for ReadCountingMmioBus {
        fn read8(&mut self, _address: u32) -> u8 {
            0
        }
        fn read16(&mut self, _address: u32) -> u16 {
            self.read16_calls += 1;
            nop()
        }
        fn fetch16(&mut self, _address: u32) -> u16 {
            self.fetch16_calls += 1;
            nop()
        }
        fn peek16(&self, _address: u32) -> Option<u16> {
            // Read-to-clear MMIO does not support passive peek.
            None
        }
        fn read32(&mut self, _address: u32) -> u32 {
            0
        }
        fn read_burst(&mut self, _address: u32) -> [u8; BURST] {
            [0; BURST]
        }
        fn write8(&mut self, _address: u32, _value: u8) {}
        fn write16(&mut self, _address: u32, _value: u16) {}
        fn write32(&mut self, _address: u32, _value: u32) {}
        fn write_burst(&mut self, _address: u32, _data: &[u8; BURST]) {}
    }

    let mut chip = fresh_chip(0xA05F_0000, P1_BASE + 0x2000);
    let mut bus = ReadCountingMmioBus::default();
    let mut engine = Sh4PlayEngine::with_defaults();
    let mut driver = BlockDriver::new();

    // Direct cost prediction must be conservative and perform ZERO bus reads.
    assert_eq!(
        predict_exact_step_cost(&chip, &bus),
        (MAX_SINGLE_STEP_CYCLES, 2)
    );
    assert_eq!(bus.read16_calls, 0);
    assert_eq!(bus.fetch16_calls, 0);

    // Tight budget (< 18 cycles): refuses admission with ZERO speculative reads!
    let tight = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 4, 4);
    let step_tight = {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        driver.step(&mut exec, tight).expect("tight budget")
    };
    assert_eq!(step_tight.outcome.cycles_consumed, 0);
    assert_eq!(bus.read16_calls, 0);
    assert_eq!(bus.fetch16_calls, 0);

    // Sufficient budget (>= 18 cycles): Exact executes the MMIO fetch exactly ONCE.
    let ample = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 20, 4);
    let step_ample = {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        driver.step(&mut exec, ample).expect("ample budget")
    };
    assert!(step_ample.fell_back_to_exact);
    assert_eq!(step_ample.outcome.cycles_consumed, 1);
    assert_eq!(bus.fetch16_calls, 1);
    assert_eq!(bus.read16_calls, 0);
}

#[test]
fn regression_associative_utlb_multihit_on_tight_budget_never_overshoots() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;
    let page_4k_open = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);

    let mut bus = Sh4TestBus::new();
    // MOV.L R5, @R4 where R4 = 0xF600_0080 (associative UTLB write), R5 = 0x0000_1001.
    bus.write_words_phys(RAM_BASE + 0x1000, &[mov_l_store(5, 4), nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = 0xF600_0080;
    chip.cpu.regs.r[5] = 0x0000_1001;
    // Duplicate matching UTLB entries 0 and 1 for VPN 0x1000, ASID 1!
    let _ = chip
        .on_chip
        .mmu
        .write(0xF600_0000, 0x0000_1000 | 1 | (1 << 8));
    let _ = chip
        .on_chip
        .mmu
        .write(0xF700_0000, (RAM_BASE + 0x1_0000) | page_4k_open);
    let _ = chip
        .on_chip
        .mmu
        .write(0xF600_0100, 0x0000_1000 | 1 | (1 << 8));
    let _ = chip
        .on_chip
        .mmu
        .write(0xF700_0100, (RAM_BASE + 0x1_1000) | page_4k_open);
    let _ = chip.on_chip.mmu.write(PTEH, 1);

    // Predicted cost must include the +7 exception entry clocks (1 + 7 = 8)!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (8, 1));

    // Tight 4-cycle budget: neither Play nor Exact may overshoot or mutate state.
    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    harness
        .run_script(&[LockstepStep::new(4, 4), LockstepStep::new(8, 4)])
        .expect("associative UTLB DataTlbMultipleHit must lockstep without budget overrun");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x140);
}

#[test]
fn regression_faulting_delay_slot_fits_in_one_instruction_budget() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    // BRA +4; MOV.L @R4, R0 with misaligned R4 -> delay slot faults (1+1+7 = 9 cycles, 1 insn).
    bus.write_words_phys(RAM_BASE + 0x1000, &[bra(4), mov_l_load(4, 0), nop()]);
    bus.write_words_phys(RAM_BASE + 0x2100, &[nop(), bra(-2), nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = P1_BASE + 0x8001; // misaligned 32-bit read -> DataAddressErrorRead

    assert_eq!(predict_exact_step_cost(&chip, &bus), (9, 1));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    let summary = harness
        .run_script(&[LockstepStep::new(10, 1)])
        .expect("faulting delay slot must retire cleanly under max_instructions=1");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 1);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x0E0);
    assert_eq!(harness.exact().chip.cpu.regs.pc, vbr + 0x100);
}

#[test]
fn regression_delay_slot_and_exact_fallback_preserve_device_sync() {
    let start_pc = P1_BASE + 0x1000;
    let target_pc = P1_BASE + 0x1010;
    let mmio_addr = 0xA05F_0020_u32;

    let mut bus = Sh4TestBus::new();
    // 0x1000: BRA target_pc (disp = (0x1010 - 0x1004)/2 = 6); slot: MOV.L R0, @R4 (MMIO!)
    bus.write_words_phys(RAM_BASE + 0x1000, &[bra(6), mov_l_store(0, 4)]);
    // 0x1010: MOV.L R0, @R4 (MMIO single instruction)
    bus.write_words_phys(RAM_BASE + 0x1010, &[mov_l_store(0, 4), nop()]);

    // Case A: Block path delayed branch with MMIO delay slot.
    let mut chip_a = fresh_chip(start_pc, P1_BASE + 0x2000);
    chip_a.cpu.regs.r[0] = 0xCAFE_BABE;
    chip_a.cpu.regs.r[4] = mmio_addr;
    let mut engine_a = Sh4PlayEngine::with_defaults();
    let mut driver_a = BlockDriver::new();
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 20, 8);
    let step_a = {
        let mut exec = engine_a.bind_with_policy(&mut chip_a, &mut bus, TestMemoryPolicy);
        driver_a
            .step(&mut exec, budget)
            .expect("block delay-slot MMIO")
    };
    assert!(!step_a.fell_back_to_exact);
    assert_eq!(
        step_a.outcome.exit,
        BlockExit::DeviceSync {
            address: u64::from(MMIO_BASE + 0x20),
        }
    );
    assert_eq!(step_a.outcome.next_pc, u64::from(target_pc));

    // Case B: Exact fallback path on BOTH delayed pair (`ExecutedPair`) and single op (`Executed`).
    let mut chip_b = fresh_chip(start_pc, P1_BASE + 0x2000);
    chip_b.cpu.regs.r[0] = 0xDEAD_BEEF;
    chip_b.cpu.regs.r[4] = mmio_addr;
    let mut engine_b = Sh4PlayEngine::with_defaults();
    engine_b.set_forced_fallback(Some(FallbackReason::ForcedByTest));
    let mut driver_b = BlockDriver::new();

    let step_pair = {
        let mut exec = engine_b.bind_with_policy(&mut chip_b, &mut bus, TestMemoryPolicy);
        driver_b
            .step(&mut exec, budget)
            .expect("exact fallback ExecutedPair MMIO")
    };
    assert!(step_pair.fell_back_to_exact);
    assert_eq!(
        step_pair.outcome.exit,
        BlockExit::DeviceSync {
            address: u64::from(MMIO_BASE + 0x20),
        }
    );
    assert_eq!(step_pair.outcome.next_pc, u64::from(target_pc));

    let step_single = {
        let mut exec = engine_b.bind_with_policy(&mut chip_b, &mut bus, TestMemoryPolicy);
        driver_b
            .step(&mut exec, budget)
            .expect("exact fallback Executed MMIO")
    };
    assert!(step_single.fell_back_to_exact);
    assert_eq!(
        step_single.outcome.exit,
        BlockExit::DeviceSync {
            address: u64::from(MMIO_BASE + 0x20),
        }
    );
}

#[test]
fn regression_suspended_part_step_predicts_from_saved_pending_word() {
    let start_pc = P1_BASE + 0x1000;
    let mut bus = Sh4TestBus::new();
    // TAS.B @R4 costs 5 cycles (fetch, read8, write8).
    bus.write_words_phys(RAM_BASE + 0x1000, &[tas_b(4), nop()]);

    let mut chip = fresh_chip(start_pc, P1_BASE + 0x2000);
    chip.cpu.regs.r[4] = P1_BASE + 0x8000;

    // Run 1 part (fetches TAS.B word and suspends before read8).
    assert_eq!(chip.part(&mut bus), None);
    assert!(chip.cpu.mid_step());

    // Simulate DMA overwriting code at start_pc with NOP (1 cycle)!
    bus.write_words_phys(RAM_BASE + 0x1000, &[nop()]);

    // Cost predictor must use the saved pending TAS.B (5 cycles), NOT overwritten NOP (1 cycle)!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (5, 1));

    let mut engine = Sh4PlayEngine::with_defaults();
    let mut driver = BlockDriver::new();

    // Tight 3-cycle budget must refuse cleanly without budget overrun.
    let tight = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 3, 4);
    let step_tight = {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        driver.step(&mut exec, tight).expect("no budget overrun")
    };
    assert_eq!(step_tight.outcome.cycles_consumed, 0);
    assert!(chip.cpu.mid_step());

    // 5-cycle budget completes the suspended TAS.B cleanly.
    let ok = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 5, 4);
    let step_ok = {
        let mut exec = engine.bind_with_policy(&mut chip, &mut bus, TestMemoryPolicy);
        driver
            .step(&mut exec, ok)
            .expect("completes suspended TAS.B")
    };
    assert!(step_ok.fell_back_to_exact);
    assert_eq!(step_ok.outcome.cycles_consumed, 5);
    assert!(!chip.cpu.mid_step());
    assert_eq!(
        bus.ram[0x8000], 0x80,
        "saved TAS.B ran, not overwritten NOP"
    );
}

#[test]
fn regression_ubc_break_before_delivers_on_7_cycle_budget() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[nop(), nop()]);
    bus.write_words_phys(RAM_BASE + 0x2100, &[nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    // Arm channel A break-before (PCB=0) on start_pc + 2 (0x8C00_1002).
    let _ = chip.ubc.write(BARA, start_pc + 2);
    let _ = chip.ubc.write(BAMRA, 4); // ignore ASID
    let _ = chip.ubc.write(BBRA, 0x14); // FETCH | READ

    // At start_pc (unmatched NOP), UBC does not fire -> exact cost is 1 cycle!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (1, 1));

    // Step 1 cycle to start_pc + 2 (matched break-before NOP) -> exact cost is 7 cycles (not 8)!
    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    harness
        .step(LockstepStep::new(1, 1))
        .expect("unmatched NOP executes in 1 cycle");
    assert_eq!(
        predict_exact_step_cost(&harness.exact().chip, &harness.exact().bus),
        (7, 1)
    );

    // Exact 7-cycle budget MUST deliver UserBreakBefore instead of stalling!
    let summary = harness
        .run_script(&[LockstepStep::new(7, 1)])
        .expect("UBC break-before must deliver cleanly on 7-cycle budget");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 1);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x1E0);
    assert_eq!(harness.exact().chip.cpu.regs.pc, vbr + 0x100);
}

#[test]
fn regression_ocbi_on_store_queue_does_not_mispredict_tlb_fault() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[ocbi(4), nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = 0xE000_0000; // store-queue area
    // Enable MMUCR.AT = 1 with empty UTLB (non-SQ address would fault, SQ OCBI does not).
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);

    assert_eq!(predict_exact_step_cost(&chip, &bus), (1, 1));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    let summary = harness
        .run_script(&[LockstepStep::new(1, 1)])
        .expect("OCBI on store queue must retire in 1 cycle with no TLB fault");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 0);
    assert_eq!(harness.exact().chip.cpu.regs.pc, start_pc + 2);
}

#[test]
fn regression_ubc_slot_break_before_delivers_on_7_cycle_budget() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    // Delayed memory pair: BRA +4; MOV.L @R4, R0 with UBC break-before on slot_pc (start_pc + 2).
    bus.write_words_phys(RAM_BASE + 0x1000, &[bra(4), mov_l_load(4, 0), nop()]);
    bus.write_words_phys(RAM_BASE + 0x2100, &[nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = P1_BASE + 0x8000;
    let _ = chip.ubc.write(BARA, start_pc + 2);
    let _ = chip.ubc.write(BAMRA, 4); // ignore ASID
    let _ = chip.ubc.write(BBRA, 0x14); // FETCH | READ, PCB = 0 (break-before)

    // Exact restores pre-step CPU state and charges only ENTRY_CLOCKS (7), not 1+1+7=9!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (7, 1));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    let summary = harness
        .run_script(&[LockstepStep::new(7, 1)])
        .expect("UBC delay-slot break-before must deliver on 7-cycle budget");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 1);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x1E0);
    assert_eq!(harness.exact().chip.cpu.regs.spc, start_pc);
    assert_eq!(harness.exact().chip.cpu.regs.pc, vbr + 0x100);
}

#[test]
fn regression_ocbi_on_associative_utlb_address_does_not_predict_multihit_fault() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[ocbi(4), nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = 0xF600_0080; // P4 associative UTLB address

    // OCBI does not write P4/UTLB registers -> 1 cycle, no associative-write fault!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (1, 1));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    let summary = harness
        .run_script(&[LockstepStep::new(1, 1)])
        .expect("privileged OCBI on 0xF600_0080 must retire in 1 cycle");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 0);
    assert_eq!(harness.exact().chip.cpu.regs.pc, start_pc + 2);
}

#[test]
fn regression_ubc_slot_user_address_error_precedes_break_before() {
    let vbr = P1_BASE + 0x2000;
    let user_branch_pc = 0x7FFF_FFFE_u32;
    let priv_slot_pc = 0x8000_0000_u32;
    let phys_page = RAM_BASE + 0x1_0000;
    let page_4k_user = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);

    let mut bus = Sh4TestBus::new();
    // Place `BRA -2` at the last 2 bytes of the 4 KiB page (`0x7FFF_FFFE`).
    bus.write_words_phys(phys_page + 0xFFE, &[bra(-2)]);
    bus.write_words_phys(RAM_BASE + 0x2100, &[nop()]);

    let mut chip = fresh_chip(user_branch_pc, vbr);
    // User mode (`SR.MD == 0`, `SR.BL == 0`) with MMU mapping `0x7FFF_F000 -> phys_page`.
    chip.cpu.regs.set_sr(0);
    let _ = chip
        .on_chip
        .mmu
        .write(0xF600_0000, 0x7FFF_F000 | 1 | (1 << 8));
    let _ = chip
        .on_chip
        .mmu
        .write(0xF700_0000, phys_page | page_4k_user);
    let _ = chip.on_chip.mmu.write(PTEH, 1);
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT);
    // Arm UBC break-before on `0x8000_0000` (the privileged slot address).
    let _ = chip.ubc.write(BARA, priv_slot_pc);
    let _ = chip.ubc.write(BAMRA, 4);
    let _ = chip.ubc.write(BBRA, 0x14);

    // Cpu::fetch raises InstructionAddressError (1 + 7 = 8 cycles) before Watch::fetch runs!
    assert_eq!(predict_exact_step_cost(&chip, &bus), (8, 1));

    // Tight 7-cycle budget must NOT overrun; 8-cycle budget delivers InstructionAddressError.
    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    harness
        .run_script(&[LockstepStep::new(7, 1), LockstepStep::new(8, 1)])
        .expect("user-mode slot InstructionAddressError must not overrun 7-cycle budget");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x0E0);
    assert_eq!(harness.exact().chip.cpu.tea, priv_slot_pc);
}

#[test]
fn regression_ubc_seq_mode_branch_arms_slot_break_before() {
    let start_pc = P1_BASE + 0x1000;
    let vbr = P1_BASE + 0x2000;

    let mut bus = Sh4TestBus::new();
    bus.write_words_phys(RAM_BASE + 0x1000, &[bra(4), mov_l_load(4, 0), nop()]);
    bus.write_words_phys(RAM_BASE + 0x2100, &[nop()]);

    let mut chip = fresh_chip(start_pc, vbr);
    chip.cpu.regs.r[4] = P1_BASE + 0x8000;
    // SEQ mode: channel A matches `start_pc` (BRA), arming channel B break-before on `start_pc + 2` (slot).
    let _ = chip.ubc.write(BARA, start_pc);
    let _ = chip.ubc.write(BAMRA, 4);
    let _ = chip.ubc.write(BBRA, 0x14);
    let _ = chip.ubc.write(BARB, start_pc + 2);
    let _ = chip.ubc.write(BAMRB, 4);
    let _ = chip.ubc.write(BBRB, 0x14);
    let _ = chip.ubc.write(BRCR, 1 << 3); // SEQ = 1, PCBA = 0, PCBB = 0

    assert_eq!(predict_exact_step_cost(&chip, &bus), (7, 1));

    let mut harness = make_harness(&chip, bus, Sh4PlayConfig::new());
    let summary = harness
        .run_script(&[LockstepStep::new(7, 1)])
        .expect("SEQ-mode channel-A->B slot break-before must deliver on 7-cycle budget");
    assert_eq!(harness.exact().chip, harness.play().chip);
    assert_eq!(summary.total_exceptions, 1);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x1E0);
    assert_eq!(harness.exact().chip.cpu.regs.spc, start_pc);
}
