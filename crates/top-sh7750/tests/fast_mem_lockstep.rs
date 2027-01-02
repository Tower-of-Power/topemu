// SPDX-License-Identifier: MPL-2.0
//! `PERF-04`: Exact-vs-Play SH-4 direct-RAM (`FastRamMap` / `FastBusBridge`)
//! and fast Store Queue (`PREF @Rn`) lockstep acceptance suite.
//!
//! Validates `FastRamMap`, `FastBusBridge`, `CodePageBitmap`, `FastMemoryConfig`,
//! and `Sh4PlayEngine::bind_fast` against Exact `Sh7750::step` via
//! `top_block::LockstepHarness` across:
//! 1. 8/16/32/64-bit (`FMOV.D` `SZ=1`) Area 3 mirror (`0x0C..0x0F`), P1/P2/P0+MMU loops,
//! 2. Cross-mirror self-modifying code + `CodePageBitmap` filtering,
//! 3. `PREF @Rn` Store Queue bursts (`SQ0`/`SQ1`) to RAM (including overwriting a
//!    cached code page!), Area 4 TA FIFO (`0x1000_0000`), MMU-translated SQ, and
//!    user-mode `MMUCR.SQMD` privilege fault fallback,
//! 4. Operand cache (`CCR.OCE`, `CCR.CB`, `CCR.WT`, `CCR.ORA` OC-RAM `0x7C00_0000`
//!    and `0xF500_xxxx` data array) coherence,
//! 5. `FastMemoryConfig::disabled()` off-switch, `on_state_restore()`, and mutant
//!    divergence detection,
//! 6. runs of linked blocks (`Sh4FastBlockExecutor::linked`), which every other
//!    test here uses too: each reason to end one, at any cut.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_block::{
    ArchStateSnapshot, BlockBudget, BlockDriver, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    ExceptionEvent, FallbackReason, LockstepHarness, LockstepStep, LockstepSubject, StepTrace,
};
use top_sh7750::chip::{BURST, External, Owed, Sh7750};
use top_sh7750::cpu::Event;
use top_sh7750::exception::Exception;
use top_sh7750::peripherals::ccn::{
    CCR, CCR_CB, CCR_ICI, CCR_OCE, CCR_ORA, CCR_WT, MMUCR, MMUCR_AT, MMUCR_SQMD, PTEH, PTEL,
    PTEL_D, PTEL_V, QACR0, QACR1,
};
use top_sh7750::peripherals::dmac::{CHCR0, DAR0, DMAOR, DMATCR0, SAR0};
use top_sh7750::peripherals::tmu::{TCNT0, TCOR0, TCR0, TSTR};
use top_sh7750::play::{
    CodeMemoryPolicy, FastBusBridge, FastMemoryBus, FastMemoryConfig, FastRamMap,
    MAX_SINGLE_STEP_CYCLES, Sh4PlayConfig, Sh4PlayEngine, effective_asid, pack_mode,
    predict_exact_step_cost,
};
use top_sh7750::regs::{fpscr, sr};
use top_time::{DcTimebase, Time};

const CYCLE_TICKS: u64 = DcTimebase::CORE_CLOCK;
const VERSION: u32 = 0x0402_0500;

/// Area 3 Main RAM: 16 MiB backing mirrored 4× across `0x0C00_0000..0x1000_0000`.
/// We use a compact 256 KiB backing mirrored across `0x0C00_0000..0x1000_0000`
/// (power of two, 256 KiB divides 64 MiB cleanly!) so tests stay lightweight.
const RAM_BASE: u32 = 0x0C00_0000;
const RAM_WINDOW_END: u32 = 0x1000_0000;
const RAM_BACKING_LEN: usize = 0x4_0000; // 256 KiB
const RAM_MASK: u32 = (RAM_BACKING_LEN as u32) - 1;

/// Read-only Boot ROM window: 64 KiB at `0x0000_0000..0x0001_0000`.
const ROM_BASE: u32 = 0x0000_0000;
const ROM_LEN: usize = 0x1_0000;

/// Observable Area 4 TA FIFO window (`0x1000_0000..0x1000_0100`).
const TA_FIFO_BASE: u32 = 0x1000_0000;
const TA_FIFO_END: u32 = 0x1000_0100;

/// Observable Area 0 Holly MMIO window (`0x005F_8000..0x005F_8100`).
const MMIO_BASE: u32 = 0x005F_8000;
const MMIO_END: u32 = 0x005F_8100;

const P1_RAM: u32 = 0x8C00_0000;
const P1_RAM_MIRROR1: u32 = 0x8D00_0000;
const P2_RAM_MIRROR2: u32 = 0xAE00_0000;
const P2_RAM_MIRROR3: u32 = 0xAF00_0000;

// ---------------------------------------------------------------------------
// SH-4 instruction encoders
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
const fn ldtlb() -> u16 {
    0x0038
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
const fn mov_b_store(rm: u16, rn: u16) -> u16 {
    0x2000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_store(rm: u16, rn: u16) -> u16 {
    0x2001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_store(rm: u16, rn: u16) -> u16 {
    0x2002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_b_load(rm: u16, rn: u16) -> u16 {
    0x6000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_load(rm: u16, rn: u16) -> u16 {
    0x6001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_load(rm: u16, rn: u16) -> u16 {
    0x6002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_pc(rn: u16, disp8: u8) -> u16 {
    0xD000 | ((rn & 0xF) << 8) | (disp8 as u16)
}
const fn pref(rn: u16) -> u16 {
    0x0083 | ((rn & 0xF) << 8)
}
const fn ocbwb(rn: u16) -> u16 {
    0x00B3 | ((rn & 0xF) << 8)
}
const fn bra(disp12: i16) -> u16 {
    0xA000 | ((disp12 as u16) & 0x0FFF)
}
const fn bf(disp8: i8) -> u16 {
    0x8B00 | ((disp8 as u8) as u16)
}
const fn bfs(disp8: i8) -> u16 {
    0x8F00 | ((disp8 as u8) as u16)
}
const fn jsr(rn: u16) -> u16 {
    0x400B | ((rn & 0xF) << 8)
}
const fn mov_reg(rm: u16, rn: u16) -> u16 {
    0x6003 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn xor_reg(rm: u16, rn: u16) -> u16 {
    0x200A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn trapa(imm8: u8) -> u16 {
    0xC300 | imm8 as u16
}
const fn ldc_sr(rm: u16) -> u16 {
    0x400E | ((rm & 0xF) << 8)
}
const fn ldc_vbr(rm: u16) -> u16 {
    0x402E | ((rm & 0xF) << 8)
}
const fn ldc_spc(rm: u16) -> u16 {
    0x404E | ((rm & 0xF) << 8)
}
const fn ldc_ssr(rm: u16) -> u16 {
    0x403E | ((rm & 0xF) << 8)
}
const fn fmov_load(rm: u16, rn: u16) -> u16 {
    0xF008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_store(rm: u16, rn: u16) -> u16 {
    0xF00A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fadd(rm: u16, rn: u16) -> u16 {
    0xF000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fdiv(rm: u16, rn: u16) -> u16 {
    0xF003 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
/// `STS PR, Rn`.
const fn sts_pr(rn: u16) -> u16 {
    0x002A | (rn << 8)
}
/// `STS.L PR, @-Rn`.
const fn sts_l_pr(rn: u16) -> u16 {
    0x4022 | (rn << 8)
}
const fn stc_spc(rn: u16) -> u16 {
    0x0042 | ((rn & 0xF) << 8)
}
const fn fschg() -> u16 {
    0xF3FD
}
const fn frchg() -> u16 {
    0xFBFD
}

/// A loop that loads a constant at `0x20` and counts in its delay slot, then
/// `store` before the next round. R7 points at the delay slot, R8 holds
/// `ADD #5, R0`, R6 points at the constant, R10 holds its next value.
const fn slot_and_constant_loop(store: u16) -> [u16; 18] {
    [
        mov_l_pc(2, 7), // 0x00: the constant at 0x20
        add_reg(2, 3),
        dt(9),
        bfs(-5), // 0x06: back to 0x00
        add_imm(0, 1),
        store,         // 0x0A
        add_imm(9, 8), // R9 is 0 here
        bra(-9),       // 0x0E: back to 0x00
        add_imm(10, 1),
        nop(),
        nop(),
        nop(),
        nop(),
        nop(),
        nop(),
        nop(),
        1, // 0x20
        0,
    ]
}

// ---------------------------------------------------------------------------
// Split-memory test platform (mirrors Dreamcast layout)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct FastPolicy;

impl CodeMemoryPolicy for FastPolicy {
    fn is_executable(&self, phys_addr: u32) -> bool {
        let p = phys_addr & 0x1FFF_FFFF;
        (RAM_BASE..RAM_WINDOW_END).contains(&p) || p < ROM_LEN as u32
    }

    fn is_mmio(&self, phys_addr: u32) -> bool {
        let p = phys_addr & 0x1FFF_FFFF;
        !((RAM_BASE..RAM_WINDOW_END).contains(&p) || p < ROM_LEN as u32)
    }

    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        let p = phys_addr & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            RAM_BASE | (p & RAM_MASK)
        } else {
            p
        }
    }
}

#[derive(Clone, Debug)]
struct SlowDevices {
    mmio: [u8; 0x100],
    ta_bursts: Vec<(u32, [u8; BURST])>,
    current_cycle: u64,
    block_cycle_offset: u64,
    device_events: Vec<BusEvent>,
}

impl SlowDevices {
    fn new() -> Self {
        Self {
            mmio: [0; 0x100],
            ta_bursts: Vec::new(),
            current_cycle: 0,
            block_cycle_offset: 0,
            device_events: Vec::new(),
        }
    }
}

impl External for SlowDevices {
    fn read8(&mut self, address: u32) -> u8 {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            let v = self.mmio[(address - MMIO_BASE) as usize];
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 1,
                value: u64::from(v),
            });
            v
        } else {
            0
        }
    }

    fn read16(&mut self, address: u32) -> u16 {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            let off = (address - MMIO_BASE) as usize;
            let v = u16::from_le_bytes([self.mmio[off], self.mmio[off + 1]]);
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 2,
                value: u64::from(v),
            });
            v
        } else {
            0
        }
    }

    fn read32(&mut self, address: u32) -> u32 {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            let off = (address - MMIO_BASE) as usize;
            let v = u32::from_le_bytes([
                self.mmio[off],
                self.mmio[off + 1],
                self.mmio[off + 2],
                self.mmio[off + 3],
            ]);
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 4,
                value: u64::from(v),
            });
            v
        } else {
            0
        }
    }

    fn read_burst(&mut self, _address: u32) -> [u8; BURST] {
        [0; BURST]
    }

    fn write8(&mut self, address: u32, value: u8) {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            self.mmio[(address - MMIO_BASE) as usize] = value;
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 1,
                value: u64::from(value),
            });
        }
    }

    fn write16(&mut self, address: u32, value: u16) {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            let off = (address - MMIO_BASE) as usize;
            self.mmio[off..off + 2].copy_from_slice(&value.to_le_bytes());
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 2,
                value: u64::from(value),
            });
        }
    }

    fn write32(&mut self, address: u32, value: u32) {
        if (MMIO_BASE..MMIO_END).contains(&address) {
            let off = (address - MMIO_BASE) as usize;
            self.mmio[off..off + 4].copy_from_slice(&value.to_le_bytes());
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: 4,
                value: u64::from(value),
            });
        }
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        if (TA_FIFO_BASE..TA_FIFO_END).contains(&address) {
            self.ta_bursts.push((address, *data));
            let head = u64::from_le_bytes(data[..8].try_into().unwrap());
            self.device_events.push(BusEvent {
                cycle: self.current_cycle + self.block_cycle_offset,
                kind: BusEventKind::DeviceIo,
                address: u64::from(address),
                width: BURST as u8,
                value: head,
            });
        }
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.block_cycle_offset = cycles;
    }
}

#[derive(Clone, Debug)]
struct PlatformMemory {
    rom: Vec<u8>,
    ram: Vec<u8>,
    slow: SlowDevices,
    /// What [`FastMemoryBus::needs_board`] says.
    asks: bool,
}

/// The same memory without a fast path.
impl FastMemoryBus for PlatformMemory {
    fn needs_board(&self) -> bool {
        self.asks
    }
}

impl PlatformMemory {
    fn new() -> Self {
        Self {
            rom: vec![0; ROM_LEN],
            ram: vec![0; RAM_BACKING_LEN],
            slow: SlowDevices::new(),
            asks: false,
        }
    }

    fn write_rom_words(&mut self, offset: u32, words: &[u16]) {
        let base = offset as usize;
        for (i, &w) in words.iter().enumerate() {
            self.rom[base + i * 2..base + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn write_ram_words(&mut self, offset: u32, words: &[u16]) {
        let base = (offset & RAM_MASK) as usize;
        for (i, &w) in words.iter().enumerate() {
            self.ram[base + i * 2..base + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn read_ram_u32(&self, offset: u32) -> u32 {
        let base = (offset & RAM_MASK) as usize;
        u32::from_le_bytes(self.ram[base..base + 4].try_into().unwrap())
    }

    fn as_fast_bridge(&mut self) -> FastBusBridge<'_, SlowDevices> {
        let mut map = FastRamMap::new();
        map.map_rom_slice(ROM_BASE, ROM_LEN as u32, &self.rom, true)
            .unwrap();
        map.map_ram_slice(RAM_BASE, RAM_WINDOW_END, &mut self.ram, true)
            .unwrap();
        FastBusBridge::new(map, &mut self.slow)
    }

    /// Reference slow External implementation (matches Exact hardware decode).
    fn ram_hash(&self) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for &b in &self.ram {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
        h
    }
}

impl External for PlatformMemory {
    fn read8(&mut self, address: u32) -> u8 {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            self.ram[(p & RAM_MASK) as usize]
        } else if p < ROM_LEN as u32 {
            self.rom[p as usize]
        } else {
            self.slow.read8(p)
        }
    }

    fn read16(&mut self, address: u32) -> u16 {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            u16::from_le_bytes([self.ram[off], self.ram[off + 1]])
        } else if p < ROM_LEN as u32 {
            let off = p as usize;
            u16::from_le_bytes([self.rom[off], self.rom[off + 1]])
        } else {
            self.slow.read16(p)
        }
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            Some(u16::from_le_bytes([self.ram[off], self.ram[off + 1]]))
        } else if p < ROM_LEN as u32 {
            let off = p as usize;
            Some(u16::from_le_bytes([self.rom[off], self.rom[off + 1]]))
        } else {
            None
        }
    }

    fn read32(&mut self, address: u32) -> u32 {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            u32::from_le_bytes(self.ram[off..off + 4].try_into().unwrap())
        } else if p < ROM_LEN as u32 {
            let off = p as usize;
            u32::from_le_bytes(self.rom[off..off + 4].try_into().unwrap())
        } else {
            self.slow.read32(p)
        }
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            let mut out = [0; BURST];
            out.copy_from_slice(&self.ram[off..off + BURST]);
            out
        } else {
            self.slow.read_burst(p)
        }
    }

    fn write8(&mut self, address: u32, value: u8) {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            self.ram[(p & RAM_MASK) as usize] = value;
        } else if p >= ROM_LEN as u32 {
            self.slow.write8(p, value);
        }
    }

    fn write16(&mut self, address: u32, value: u16) {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            self.ram[off..off + 2].copy_from_slice(&value.to_le_bytes());
        } else if p >= ROM_LEN as u32 {
            self.slow.write16(p, value);
        }
    }

    fn write32(&mut self, address: u32, value: u32) {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            self.ram[off..off + 4].copy_from_slice(&value.to_le_bytes());
        } else if p >= ROM_LEN as u32 {
            self.slow.write32(p, value);
        }
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        let p = address & 0x1FFF_FFFF;
        if (RAM_BASE..RAM_WINDOW_END).contains(&p) {
            let off = (p & RAM_MASK) as usize;
            self.ram[off..off + BURST].copy_from_slice(data);
        } else {
            self.slow.write_burst(p, data);
        }
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.slow.set_block_cycle_offset(cycles);
    }
}

fn snapshot_state(chip: &Sh7750, mem: &PlatformMemory, cycles: u64) -> ArchStateSnapshot {
    let regs = &chip.cpu.regs;
    let mmu = &chip.on_chip.mmu;
    let time = Time::dc(cycles * CYCLE_TICKS);
    let mut snap = ArchStateSnapshot::new(u64::from(regs.pc), cycles, time)
        .with_mode(pack_mode(regs, mmu))
        .with_asid(effective_asid(regs.pc, mmu))
        .with_flags(u64::from(regs.sr));
    for i in 0..16 {
        let names = [
            "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
            "R14", "R15",
        ];
        snap = snap.with_reg(names[i], u64::from(regs.r[i]));
    }
    for i in 0..16 {
        let names = [
            "FR0", "FR1", "FR2", "FR3", "FR4", "FR5", "FR6", "FR7", "FR8", "FR9", "FR10", "FR11",
            "FR12", "FR13", "FR14", "FR15",
        ];
        snap = snap.with_reg(names[i], u64::from(regs.fr[i]));
    }
    snap.with_reg("PR", u64::from(regs.pr))
        .with_reg("SR", u64::from(regs.sr))
        .with_reg("FPSCR", u64::from(regs.fpscr))
        .with_reg("EXPEVT", u64::from(chip.cpu.expevt))
        .with_reg("TEA", u64::from(chip.cpu.tea))
        .with_reg("MMUCR", u64::from(mmu.mmucr()))
        .with_reg("RAM_HASH", mem.ram_hash())
        .with_reg("TA_BURSTS", mem.slow.ta_bursts.len() as u64)
}

#[derive(Clone, Copy, Debug)]
enum Input {
    StateRestore,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Mutant {
    #[default]
    None,
    CorruptSqBurst,
    WrongMirrorOffset,
}

struct ExactSubject {
    chip: Sh7750,
    mem: PlatformMemory,
    cycles: u64,
}

impl LockstepSubject for ExactSubject {
    type Input = Input;
    type Error = Infallible;

    fn apply_input(&mut self, _input: Self::Input) {}

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining_cycles = budget.max_cycles;
        let mut remaining_insns = budget.max_instructions;
        let mut exceptions = Vec::new();
        while remaining_cycles > 0 && remaining_insns > 0 {
            self.mem.slow.current_cycle = self.cycles;
            self.mem.slow.block_cycle_offset = 0;
            if remaining_cycles < MAX_SINGLE_STEP_CYCLES || remaining_insns < 2 {
                let (cost, insns) = predict_exact_step_cost(&self.chip, &self.mem);
                if cost > remaining_cycles || insns > remaining_insns {
                    break;
                }
            }
            let event = self.chip.step(&mut self.mem);
            let used = u64::from(self.chip.cpu.clocks());
            match event {
                Event::Executed | Event::Slept => remaining_insns -= 1,
                Event::ExecutedPair => remaining_insns -= 2,
                Event::Exception(exc) | Event::Blocked(exc) => {
                    exceptions.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: exc.code(),
                        fault_address: is_addr_exc(exc).then_some(u64::from(self.chip.cpu.tea)),
                    });
                    remaining_insns -= 1;
                }
                Event::Asleep | Event::Unimplemented(_) => break,
            }
            self.cycles += used;
            remaining_cycles -= used;
        }
        Ok(StepTrace {
            snapshot: snapshot_state(&self.chip, &self.mem, self.cycles),
            bus_events: core::mem::take(&mut self.mem.slow.device_events),
            exceptions,
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        snapshot_state(&self.chip, &self.mem, self.cycles)
    }
}

struct PlaySubject {
    chip: Sh7750,
    mem: PlatformMemory,
    engine: Sh4PlayEngine,
    driver: BlockDriver,
    cycles: u64,
    forced_fallback: Option<FallbackReason>,
    mutant: Mutant,
    /// The most blocks that one step of the driver ran.
    longest_run: u64,
}

impl PlaySubject {
    /// Runs one step in its exact parts, as a board does when a block consumes
    /// nothing.
    fn run_parts(&mut self) -> Event {
        loop {
            let (event, _) =
                self.engine
                    .step_part_with_policy(&mut self.chip, &mut self.mem, &FastPolicy);
            if let Some(event) = event {
                return event;
            }
        }
    }
}

impl LockstepSubject for PlaySubject {
    type Input = Input;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        match input {
            Input::StateRestore => self.engine.on_state_restore(),
        }
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.forced_fallback = reason;
        self.engine.set_forced_fallback(reason);
    }

    #[allow(clippy::too_many_lines)]
    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining_cycles = budget.max_cycles;
        let mut remaining_insns = budget.max_instructions;
        let mut exceptions = Vec::new();
        let mut fell_back = false;
        let mut first_reason = None;
        let mut all_reasons = Vec::new();
        let mut idle_skipped = 0_u64;

        while remaining_cycles > 0 && remaining_insns > 0 {
            self.mem.slow.current_cycle = self.cycles;
            self.mem.slow.block_cycle_offset = 0;

            let mut sub = BlockBudget::new(
                Time::dc(self.cycles * CYCLE_TICKS),
                budget.cycle_ticks,
                remaining_cycles,
                remaining_insns,
            );
            sub.allow_idle_collapse = budget.allow_idle_collapse;
            let before = self.engine.stats().blocks_executed;
            let scheduled = {
                let mut bridge = self.mem.as_fast_bridge();
                let mut exec = self
                    .engine
                    .bind_fast(&mut self.chip, &mut bridge, FastPolicy)
                    .linked();
                self.driver.step(&mut exec, sub).unwrap()
            };
            let blocks = self.engine.stats().blocks_executed - before;
            self.longest_run = self.longest_run.max(blocks);
            if scheduled.fell_back_to_exact {
                fell_back = true;
                if let Some(r) = scheduled.fallback_reason {
                    if first_reason.is_none() {
                        first_reason = Some(r);
                    }
                    all_reasons.push(r);
                }
            }
            let outcome = scheduled.outcome;
            match outcome.exit {
                BlockExit::Exception { vector } => {
                    let fault_address =
                        is_addr_vector(vector).then_some(u64::from(self.chip.cpu.tea));
                    exceptions.push(ExceptionEvent {
                        cycle: self.cycles
                            + outcome
                                .cycles_consumed
                                .saturating_sub(u64::from(self.chip.cpu.clocks())),
                        vector,
                        fault_address,
                    });
                }
                BlockExit::IdleWait { cycles_skipped } => idle_skipped += cycles_skipped,
                _ => {}
            }
            if outcome.cycles_consumed == 0 && outcome.instructions_retired == 0 {
                // The block starts with an instruction that needs the exact
                // parts, or the budget is at its end.
                let (cost, insns) = predict_exact_step_cost(&self.chip, &self.mem);
                if cost > remaining_cycles || insns > remaining_insns {
                    break;
                }
                let event = self.run_parts();
                let used = u64::from(self.chip.cpu.clocks());
                match event {
                    Event::Executed | Event::Slept => remaining_insns -= 1,
                    Event::ExecutedPair => remaining_insns -= 2,
                    Event::Exception(exc) | Event::Blocked(exc) => {
                        exceptions.push(ExceptionEvent {
                            cycle: self.cycles,
                            vector: exc.code(),
                            fault_address: is_addr_exc(exc).then_some(u64::from(self.chip.cpu.tea)),
                        });
                        remaining_insns -= 1;
                    }
                    Event::Asleep | Event::Unimplemented(_) => break,
                }
                self.cycles += used;
                remaining_cycles -= used;
                continue;
            }
            self.cycles += outcome.cycles_consumed;
            remaining_cycles -= outcome.cycles_consumed;
            remaining_insns = remaining_insns.saturating_sub(outcome.instructions_retired);

            match self.mutant {
                Mutant::None => {}
                Mutant::CorruptSqBurst => {
                    if self.engine.fast_mem_stats().sq_fast_ram_bursts > 0 {
                        self.mem.ram[0x6000] ^= 0xFF;
                    }
                }
                Mutant::WrongMirrorOffset => {
                    self.mem.ram[0x5000] ^= 0xAA;
                }
            }
        }

        Ok(StepTrace {
            snapshot: snapshot_state(&self.chip, &self.mem, self.cycles),
            bus_events: core::mem::take(&mut self.mem.slow.device_events),
            exceptions,
            fell_back_to_exact: fell_back,
            fallback_reason: first_reason,
            fallback_reasons: all_reasons,
            idle_cycles_skipped: idle_skipped,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        snapshot_state(&self.chip, &self.mem, self.cycles)
    }
}

const fn is_addr_exc(exc: Exception) -> bool {
    matches!(
        exc,
        Exception::InstructionAddressError
            | Exception::DataAddressErrorRead
            | Exception::DataAddressErrorWrite
            | Exception::InstructionTlbMiss
            | Exception::DataTlbMissRead
            | Exception::DataTlbMissWrite
            | Exception::DataTlbProtectionRead
            | Exception::DataTlbProtectionWrite
            | Exception::InitialPageWrite
    )
}

const fn is_addr_vector(vector: u32) -> bool {
    matches!(
        vector,
        0x0E0 | 0x100 | 0x040 | 0x060 | 0x0A0 | 0x0C0 | 0x080
    )
}

fn make_harness(
    chip: &Sh7750,
    mem: PlatformMemory,
    config: Sh4PlayConfig,
    mutant: Mutant,
) -> LockstepHarness<ExactSubject, PlaySubject> {
    let exact = ExactSubject {
        chip: *chip,
        mem: mem.clone(),
        cycles: 0,
    };
    let play = PlaySubject {
        chip: *chip,
        mem,
        engine: Sh4PlayEngine::new(config),
        driver: BlockDriver::new(),
        cycles: 0,
        forced_fallback: None,
        mutant,
        longest_run: 0,
    };
    LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap())
}

#[test]
fn fast_ram_mirrors_64bit_fmov_cross_mirror_smc_and_bitmap() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();

    // Boot ROM at 0xA000_0000 jumps directly into Area 3 P1 code at 0x8C00_1000.
    mem.write_rom_words(
        0,
        &[
            mov_l_pc(0, 1), // PC+4+4 = 0x0008
            jsr(0),
            nop(),
            nop(),
        ],
    );
    mem.rom[8..12].copy_from_slice(&(P1_RAM + 0x1000).to_le_bytes());

    // Area 3 code at 0x8C00_1000:
    // - Write 8/16/32/64-bit across Area 3 mirrors 0x8C, 0x8D, 0xAE, 0xAF
    // - Read them back through different mirrors
    // - Self-modify code at 0x8C00_1400 by writing through mirror 0x8D00_1400!
    // - Jump to 0x8C00_1400 twice (before and after cross-mirror SMC)
    chip.cpu.regs.pc = 0xA000_0000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.fpscr = fpscr::SZ; // 64-bit FMOV!
    chip.cpu.regs.r[1] = P1_RAM + 0x5000;
    chip.cpu.regs.r[2] = P1_RAM_MIRROR1 + 0x5000;
    chip.cpu.regs.r[3] = P2_RAM_MIRROR2 + 0x5000;
    chip.cpu.regs.r[4] = P2_RAM_MIRROR3 + 0x5000;
    chip.cpu.regs.r[5] = 0x1234_5678;
    chip.cpu.regs.r[6] = P1_RAM + 0x1400; // target subroutine
    chip.cpu.regs.r[7] = P1_RAM_MIRROR1 + 0x1400; // alias of target subroutine!
    chip.cpu.regs.r[8] = u32::from(add_imm(10, 7)); // patched instruction
    chip.cpu.regs.r[9] = 4; // loop count
    chip.cpu.regs.r[10] = 0;
    chip.cpu.regs.fr[0] = 0xAABB_CCDD;
    chip.cpu.regs.fr[1] = 0x1122_3344;

    mem.write_ram_words(
        0x1000,
        &[
            // Loop: 8/16/32/64-bit writes & reads across mirrors
            mov_b_store(5, 1), // @0x8C00_5000 = 0x78
            mov_b_load(2, 11), // read via 0x8D00_5000
            add_imm(1, 2),
            add_imm(2, 2),
            mov_w_store(5, 1), // @0x8C00_5002 = 0x5678
            mov_w_load(2, 12), // read via 0x8D00_5002
            add_imm(1, 6),     // 8-byte aligned: +0x8
            add_imm(3, 8),     // 0xAE00_5008
            fmov_store(0, 1),  // 64-bit store DR0 -> @0x8C00_5008
            fmov_load(3, 2),   // 64-bit load DR1 <- @0xAE00_5008
            add_imm(4, 16),    // 0xAF00_5010
            mov_l_store(5, 4), // 32-bit store -> @0xAF00_5010
            mov_l_load(1, 13), // read from 0x8C00_5008
            add_reg(11, 10),
            add_reg(12, 10),
            add_reg(13, 10),
            dt(9),
            bf(-19),
            // Call 0x8C00_1400 (caches page 0x0C00_1400): initially ADD #1, R10
            jsr(6),
            nop(),
            // Overwrite 0x8C00_1400 via mirror 0x8D00_1400 -> ADD #7, R10!
            mov_w_store(8, 7),
            // Call 0x8C00_1400 again -> MUST execute ADD #7, R10!
            jsr(6),
            nop(),
            bra(-2),
            nop(),
        ],
    );
    mem.write_ram_words(0x1400, &[add_imm(10, 1), rts(), nop()]);

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..8 {
        harness.step(LockstepStep::new(40, 64)).expect("lockstep");
    }

    let fstats = harness.play().engine.fast_mem_stats();
    assert!(fstats.fast_reads > 0, "expected direct fast RAM reads");
    assert!(fstats.fast_writes > 0, "expected direct fast RAM writes");
    assert!(
        fstats.fast_fetches > 0,
        "expected direct fast ROM/RAM fetches"
    );
    assert!(
        fstats.bitmap_skipped_invalidations > 0,
        "stack/data writes should be skipped by CodePageBitmap"
    );
    assert!(
        fstats.bitmap_triggered_invalidations > 0,
        "cross-mirror SMC write must trigger CodePageBitmap invalidation"
    );
    assert_eq!(harness.exact().chip.cpu.regs.fr[2], 0xAABB_CCDD);
    assert_eq!(harness.exact().chip.cpu.regs.fr[3], 0x1122_3344);
    assert_eq!(harness.exact().mem.ram, harness.play().mem.ram);
}

#[test]
fn a_variable_next_to_code_leaves_the_blocks_alone() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.r[1] = P1_RAM + 0x1014; // the variable, right after the code
    chip.cpu.regs.r[7] = P1_RAM + 0x1002; // the instruction that is patched
    chip.cpu.regs.r[8] = u32::from(add_imm(0, 5));
    chip.cpu.regs.r[9] = 100;
    mem.write_ram_words(
        0x1000,
        &[
            mov_l_store(0, 1),
            add_imm(0, 1), // patched to ADD #5, R0
            mov_l_load(1, 2),
            add_reg(2, 3),
            dt(9),
            bf(-7), // 0x1000
            mov_w_store(8, 7),
            mov_imm(9, 8),
            bra(-10), // 0x1000
            nop(),
        ],
    );

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..4 {
        harness.step(LockstepStep::new(40, 64)).expect("lockstep");
    }
    let turns = harness.exact().chip.cpu.regs.r[0];
    assert!((10..100).contains(&turns), "{turns} turns");
    let engine = &harness.play().engine;
    let (stats, fast) = (engine.stats(), engine.fast_mem_stats());
    assert_eq!(stats.write_invalidations, 0);
    assert_eq!(fast.bitmap_triggered_invalidations, 0);
    assert!(fast.bitmap_skipped_invalidations >= u64::from(turns));
    // At most one block for each instruction of the loop where a step can stop.
    assert!(stats.blocks_compiled <= 6, "{stats:?}");

    // A store to an instruction of the same page still drops the blocks.
    for _ in 0..12 {
        harness.step(LockstepStep::new(200, 320)).expect("lockstep");
    }
    assert_eq!(
        harness.exact().mem.ram[0x1002..0x1004],
        add_imm(0, 5).to_le_bytes()
    );
    assert!(harness.play().engine.stats().write_invalidations > 0);
    assert_eq!(harness.exact().mem.ram, harness.play().mem.ram);
}

#[test]
fn a_store_into_the_running_block_ends_it_with_and_without_a_cache() {
    for config in [
        Sh4PlayConfig::new(),
        Sh4PlayConfig::new().with_cache_capacity(0),
    ] {
        let mut chip = Sh7750::power_on(0, VERSION);
        let mut mem = PlatformMemory::new();
        chip.cpu.regs.pc = P1_RAM + 0x1000;
        chip.cpu.regs.sr = sr::MD | sr::BL;
        chip.cpu.regs.r[0] = 0;
        chip.cpu.regs.r[7] = P1_RAM + 0x1004;
        chip.cpu.regs.r[8] = u32::from(add_imm(0, 5));
        mem.write_ram_words(
            0x1000,
            &[mov_w_store(8, 7), nop(), add_imm(0, 1), bra(-2), nop()],
        );
        let mut harness = make_harness(&chip, mem, config, Mutant::None);
        harness.step(LockstepStep::new(20, 32)).expect("lockstep");
        assert_eq!(harness.play().chip.cpu.regs.r[0], 5);
    }
}

#[test]
fn a_store_into_the_delay_slot_of_a_cached_block() {
    let code = P1_RAM + 0x1000;
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    chip.cpu.regs.pc = code;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.r[6] = code + 0x20;
    chip.cpu.regs.r[7] = code + 0x08;
    chip.cpu.regs.r[8] = u32::from(add_imm(0, 5));
    chip.cpu.regs.r[9] = 8;
    chip.cpu.regs.r[10] = 1000;
    mem.write_ram_words(0x1000, &slot_and_constant_loop(mov_w_store(8, 7)));

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..20 {
        harness.step(LockstepStep::new(50, 64)).expect("lockstep");
    }
    // Eight turns with the first slot, all later ones with the new one.
    let count = harness.exact().chip.cpu.regs.r[0];
    assert!(count >= 8 + 8 * 5, "{count}");
    assert_eq!((count - 8) % 5, 0);
    assert!(harness.play().engine.stats().write_invalidations > 0);
}

#[test]
fn a_store_to_the_constant_of_a_cached_block() {
    let code = P1_RAM + 0x1000;
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    chip.cpu.regs.pc = code;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.r[6] = code + 0x20;
    chip.cpu.regs.r[7] = code + 0x08;
    chip.cpu.regs.r[8] = u32::from(add_imm(0, 5));
    chip.cpu.regs.r[9] = 8;
    chip.cpu.regs.r[10] = 1000;
    mem.write_ram_words(0x1000, &slot_and_constant_loop(mov_l_store(10, 6)));

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..20 {
        harness.step(LockstepStep::new(50, 64)).expect("lockstep");
    }
    // Eight turns add 1, the next eight add 1000, and so on.
    let sum = harness.exact().chip.cpu.regs.r[3];
    assert!(sum >= 8 + 8 * 1000, "{sum}");
    // The constant is data: the blocks stay, and load the new value.
    let stats = harness.play().engine.stats();
    assert_eq!(stats.write_invalidations, 0);
    // At most one block for each instruction where a step can stop.
    assert!(stats.blocks_compiled <= 9, "{stats:?}");
}

#[test]
fn fast_store_queue_ram_smc_ta_fifo_mmu_and_sqmd_fault() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();

    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.vbr = P1_RAM + 0x3000;

    // Set QACR0 = 0x0C (Area 3 RAM), QACR1 = 0x10 (Area 4 TA FIFO).
    // Fill SQ0 (0xE000_6000) with data and PREF -> RAM 0x0C00_6000!
    // Fill SQ0 (0xE000_2000) with new code [ADD #11, R10; RTS; NOP] and PREF ->
    // overwrites cached code page at 0x0C00_2000!
    // Fill SQ1 (0xE000_0020) and PREF -> Area 4 TA FIFO 0x1000_0020!
    // Write to Holly MMIO 0xA05F_8000 -> DeviceSync!
    let mut code = Vec::new();
    // R1 = QACR0, R0 = 0x0C; write QACR0; R1 = QACR1, R0 = 0x10; write QACR1
    chip.cpu.regs.r[1] = QACR0;
    chip.cpu.regs.r[2] = QACR1;
    chip.cpu.regs.r[3] = 0xE000_6000; // SQ0 -> RAM 0x0C00_6000
    chip.cpu.regs.r[4] = 0xE000_0020; // SQ1 -> TA FIFO 0x1000_0020
    chip.cpu.regs.r[5] = 0xCAFE_BABE;
    chip.cpu.regs.r[6] = P1_RAM + 0x2000; // cached target code page
    chip.cpu.regs.r[7] = 0xE000_2000; // SQ0 -> RAM 0x0C00_2000 (SMC via PREF!)
    let patched_pair = u32::from(add_imm(10, 11)) | (u32::from(rts()) << 16);
    chip.cpu.regs.r[8] = patched_pair;
    chip.cpu.regs.r[9] = u32::from(nop()) | (u32::from(nop()) << 16);
    chip.cpu.regs.r[11] = 0xA05F_8000; // MMIO
    chip.cpu.regs.r[10] = 0;

    code.extend_from_slice(&[
        mov_imm(0, 0x0C),
        mov_l_store(0, 1), // QACR0 = 0x0C (Area 3)
        mov_imm(0, 0x10),
        mov_l_store(0, 2), // QACR1 = 0x10 (Area 4 TA FIFO)
        // Call 0x8C00_2000 first so it gets compiled & cached (ADD #1, R10).
        jsr(6),
        nop(),
        // Fill SQ0 word 0 and burst to data RAM 0x0C00_6000.
        mov_l_store(5, 3),
        pref(3),
        // Fill SQ0 with patched instructions and burst into cached code page 0x0C00_2000!
        mov_l_store(8, 7),
        add_imm(7, 4),
        mov_l_store(9, 7),
        add_imm(7, -4),
        pref(7),
        // Call 0x8C00_2000 again -> MUST execute ADD #11, R10!
        jsr(6),
        nop(),
        // Fill SQ1 and burst to Area 4 TA FIFO 0x1000_0020!
        mov_l_store(5, 4),
        pref(4),
        // Touch MMIO register (DeviceSync)
        mov_l_store(5, 11),
        mov_l_load(11, 12),
        bra(-2),
        nop(),
    ]);
    mem.write_ram_words(0x1000, &code);
    mem.write_ram_words(0x2000, &[add_imm(10, 1), rts(), nop()]);

    let mut harness = make_harness(&chip, mem.clone(), Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..8 {
        harness
            .step(LockstepStep::new(40, 64))
            .expect("SQ lockstep");
    }

    assert_eq!(harness.exact().chip.cpu.regs.r[10], 12); // 1 + 11
    assert_eq!(harness.exact().mem.read_ram_u32(0x6000), 0xCAFE_BABE);
    assert_eq!(harness.exact().mem.slow.ta_bursts.len(), 1);
    assert_eq!(harness.exact().mem.slow.ta_bursts[0].0, 0x1000_0020);
    assert_eq!(harness.exact().mem.ram, harness.play().mem.ram);
    assert_eq!(
        harness.exact().mem.slow.ta_bursts,
        harness.play().mem.slow.ta_bursts
    );

    let fstats = harness.play().engine.fast_mem_stats();
    assert_eq!(fstats.sq_fast_ram_bursts, 2, "2 RAM-targeted SQ bursts");
    assert_eq!(fstats.sq_slow_bursts, 1, "1 TA-FIFO-targeted SQ burst");

    // Verify FastMemoryConfig::disabled() off-switch produces identical state
    // with zero fast-path counters!
    let mut off_harness = make_harness(
        &chip,
        mem.clone(),
        Sh4PlayConfig::new().with_fast_memory(FastMemoryConfig::disabled()),
        Mutant::None,
    );
    for _ in 0..8 {
        off_harness
            .step(LockstepStep::new(40, 64))
            .expect("off-switch lockstep");
    }
    let off_stats = off_harness.play().engine.fast_mem_stats();
    assert_eq!(off_stats.fast_reads, 0);
    assert_eq!(off_stats.fast_writes, 0);
    assert_eq!(off_stats.sq_fast_ram_bursts, 0);
    assert_eq!(off_stats.sq_slow_bursts, 3);

    // Mutant check: corrupted SQ burst MUST be caught immediately!
    let mut mutant_harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::CorruptSqBurst);
    let mut caught = false;
    for _ in 0..8 {
        if let Err(err) = mutant_harness.step(LockstepStep::new(40, 64)) {
            match err {
                top_block::LockstepError::Divergence(rep) => {
                    if let DivergenceKind::RegisterMismatch(diff) = rep.kind {
                        assert_eq!(diff.field, "RAM_HASH");
                        caught = true;
                        break;
                    }
                }
                other => panic!("unexpected lockstep error: {other:?}"),
            }
        }
    }
    assert!(
        caught,
        "LockstepHarness must catch corrupted SQ burst mutant"
    );
}

#[test]
fn fast_store_queue_mmu_translated_and_sqmd_privilege_fault() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();

    // Map virtual 0xE000_0000 (SQ0) -> physical 0x0C00_7000 (PR=3, V=1, D=1, SZ=4K)
    // and virtual 0x0000_1000 (user code) -> physical 0x0C00_1000 (PR=3, V=1, D=1, SZ=4K).
    let vbr = P1_RAM + 0x3000;
    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.sr = sr::MD; // BL = 0 so exceptions enter VBR + 0x100
    chip.cpu.regs.vbr = vbr;

    // Pre-program UTLB entries via MMU registers in code (or directly on initial state):
    let _ = chip.on_chip.mmu.write(PTEH, 0xE000_0000 | 1);
    let _ = chip
        .on_chip
        .mmu
        .write(PTEL, 0x0C00_7000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4));
    chip.on_chip.mmu.load();
    let _ = chip.on_chip.mmu.write(MMUCR, 1 << 10); // URC = 1
    let _ = chip.on_chip.mmu.write(PTEH, 0x0000_1000 | 1);
    let _ = chip
        .on_chip
        .mmu
        .write(PTEL, 0x0C00_1000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4));
    chip.on_chip.mmu.load();
    // Enable MMUCR.AT | MMUCR.SQMD (privileged-only store queues)
    let _ = chip.on_chip.mmu.write(MMUCR, MMUCR_AT | MMUCR_SQMD);

    // Privileged code at 0x8C00_1000:
    // 1. Write to SQ0 @0xE000_0000 and PREF @0xE000_0000 -> translated to RAM 0x0C00_7000!
    // 2. Drop to user mode at 0x0000_1010 via LDC SSR / LDC SPC / RTE!
    chip.cpu.regs.r[1] = 0xE000_0000;
    chip.cpu.regs.r[2] = 0xDEAD_BEEF;
    chip.cpu.regs.r[3] = 0x0000_1020; // user PC
    chip.cpu.regs.r[4] = 0; // user SR (MD=0, BL=0)
    chip.cpu.regs.r[10] = 0;

    mem.write_ram_words(
        0x1000,
        &[
            mov_l_store(2, 1), // fill SQ0[0] (privileged, MMU translated)
            pref(1),           // MMU-translated SQ burst -> 0x0C00_7000!
            ldc_spc(3),
            ldc_ssr(4),
            rte(),
            nop(),
        ],
    );
    // User-mode code at virtual 0x0000_1020 (phys 0x0C00_1020):
    // PREF @0xE000_0000 with MMUCR.SQMD=1 -> DataAddressErrorRead (0x0E0)!
    mem.write_ram_words(0x1020, &[pref(1), bra(-2), nop()]);

    // General exception handler at VBR + 0x100: record R10 = 0x42, return to halt.
    mem.write_ram_words(0x3100, &[mov_imm(10, 0x42), bra(-2), nop()]);

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    for _ in 0..8 {
        harness
            .step(LockstepStep::new(30, 32))
            .expect("MMU SQ + SQMD fault lockstep");
    }

    assert_eq!(harness.exact().mem.read_ram_u32(0x7000), 0xDEAD_BEEF);
    assert_eq!(harness.exact().chip.cpu.regs.r[10], 0x42);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x0E0);
    assert_eq!(harness.play().engine.fast_mem_stats().sq_fast_ram_bursts, 1);
}

#[test]
fn operand_cache_ccr_and_oc_ram_coherence_with_fast_ram() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();

    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.r[1] = CCR;
    chip.cpu.regs.r[2] = CCR_OCE | CCR_CB | CCR_WT | CCR_ORA;
    chip.cpu.regs.r[3] = 0x7C00_1000; // Operand-cache RAM (must NOT hit FastRamMap!)
    chip.cpu.regs.r[4] = 0xF500_1000; // P4 OC data array (must see OC-RAM write!)
    chip.cpu.regs.r[5] = P1_RAM + 0x4000; // Area 3 RAM (hits FastRamMap!)
    chip.cpu.regs.r[6] = 0x1357_9BDF;
    chip.cpu.regs.r[7] = CCR_OCE | CCR_CB | CCR_WT | CCR_ORA | CCR_ICI;

    mem.write_ram_words(
        0x1000,
        &[
            mov_l_store(2, 1), // CCR = OCE | CB | WT | ORA
            mov_l_store(6, 3), // store to OC-RAM 0x7C00_1000
            mov_l_load(4, 8),  // read back via P4 OC data array 0xF500_1000
            mov_l_store(8, 5), // store to Area 3 fast RAM 0x8C00_4000
            ocbwb(5),          // cache block writeback
            mov_l_store(7, 1), // CCR.ICI global icache invalidate
            mov_l_load(5, 9),  // read back from fast RAM
            bra(-2),
            nop(),
        ],
    );

    let mut harness = make_harness(&chip, mem, Sh4PlayConfig::new(), Mutant::None);
    harness
        .step(LockstepStep::new(30, 32).with_input(Input::StateRestore))
        .expect("OC coherence step 1");
    harness
        .step(LockstepStep::new(40, 64))
        .expect("OC coherence step 2");

    assert_eq!(harness.exact().chip.cpu.regs.r[8], 0x1357_9BDF);
    assert_eq!(harness.exact().chip.cpu.regs.r[9], 0x1357_9BDF);
    assert_eq!(harness.exact().mem.read_ram_u32(0x4000), 0x1357_9BDF);
    assert!(harness.play().engine.fast_mem_stats().fast_writes > 0);
    assert!(harness.play().engine.fast_mem_stats().fast_reads > 0);

    // Silence unused-helper warning if any.
    let _ = (ldtlb, ldc_sr, ldc_vbr, fschg, Mutant::WrongMirrorOffset);
}

const fn mac_l(rm: u16, rn: u16) -> u16 {
    0x000F | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}

#[test]
fn dma_unit_with_policy_invalidates_mirrored_and_boundary_crossing_code_pages() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new());
    let mut driver = BlockDriver::new();

    // Cached subroutine at canonical `0x8C00_1400`: initially `ADD #1, R10; RTS; NOP`.
    // Also place a cached subroutine at `0x8C00_0000` (start of mirror) to test
    // mirror-boundary wraparound invalidation (`0x0C03_FFE0`, len 64).
    mem.write_ram_words(0x1400, &[add_imm(10, 1), rts(), nop()]);
    mem.write_ram_words(0x0000, &[add_imm(10, 2), rts(), nop()]);
    // Source buffer at `0x0C00_8000` holds patched `[ADD #15, R10; RTS; NOP; NOP]`.
    mem.write_ram_words(0x8000, &[add_imm(10, 15), rts(), nop(), nop()]);

    // Driver at `0x8C00_1000` calls `0x8C00_1400` and `0x8C00_0000`.
    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    chip.cpu.regs.r[1] = P1_RAM + 0x1400;
    chip.cpu.regs.r[2] = P1_RAM;
    chip.cpu.regs.r[10] = 0;
    mem.write_ram_words(0x1000, &[jsr(1), nop(), jsr(2), nop(), bra(-2), nop()]);

    // Run until both subroutines are compiled and cached.
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 40, 64);
    for _ in 0..4 {
        let mut bridge = mem.as_fast_bridge();
        let mut exec = engine.bind_fast(&mut chip, &mut bridge, FastPolicy);
        let _ = driver.step(&mut exec, budget).unwrap();
    }
    assert_eq!(chip.cpu.regs.r[10], 3); // 1 + 2
    assert!(
        engine
            .code_page_bitmap()
            .has_code(u64::from(RAM_BASE + 0x1400) >> 10)
    );
    assert!(
        engine
            .code_page_bitmap()
            .has_code(u64::from(RAM_BASE) >> 10)
    );

    // Configure SH-4 DMAC channel 0 targeting MIRRORED destination `0x0D00_1400`
    // (mirror 1 alias of canonical `0x0C00_1400`) for 8 longwords (32 bytes).
    let _ = chip.on_chip.dmac.write(SAR0, RAM_BASE + 0x8000);
    let _ = chip.on_chip.dmac.write(DAR0, 0x0D00_1400);
    let _ = chip.on_chip.dmac.write(DMATCR0, 8);
    let _ = chip
        .on_chip
        .dmac
        .write(CHCR0, (1 << 14) | (1 << 12) | (4 << 8) | (3 << 4) | 1);
    let _ = chip.on_chip.dmac.write(DMAOR, 1);

    // Drive DMAC via `dma_unit_with_policy` -> MUST invalidate canonical `0x0C00_1400`!
    while engine
        .dma_unit_with_policy(&mut chip, &mut mem, &FastPolicy)
        .is_some()
    {}
    assert!(
        !engine
            .code_page_bitmap()
            .has_code(u64::from(RAM_BASE + 0x1400) >> 10),
        "mirrored DMAC destination 0x0D00_1400 must invalidate canonical page 0x0C00_1400"
    );

    // Test mirror-boundary wraparound burst (`0x0C03_FFE0`, len 64 -> wraps
    // past 256 KiB backing end into canonical `0x0C00_0000`!).
    mem.write_ram_words(0x0000, &[add_imm(10, 9), rts(), nop()]);
    let _ = engine.invalidate_write_with_policy(RAM_BASE + 0x3_FFE0, 64, &FastPolicy);
    assert!(
        !engine
            .code_page_bitmap()
            .has_code(u64::from(RAM_BASE) >> 10),
        "mirror-boundary crossing write must invalidate wrapped canonical page 0x0C00_0000"
    );

    // Re-run from `0x8C00_1000` -> MUST execute patched `ADD #15` and `ADD #9`!
    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.r[10] = 0;
    for _ in 0..4 {
        let mut bridge = mem.as_fast_bridge();
        let mut exec = engine.bind_fast(&mut chip, &mut bridge, FastPolicy);
        let _ = driver.step(&mut exec, budget).unwrap();
    }
    assert_eq!(chip.cpu.regs.r[10], 24); // 15 + 9
}

/// Bus tracking per-part `owed()` clock sync for multi-part P4 register ops
/// (such as `MAC.L` reading `TCNT0` twice across a timer clock edge).
struct PerPartClockBus {
    ram: Vec<u8>,
    part_offset: u64,
    last_synced_part: u64,
    owed_calls: u32,
}

impl PerPartClockBus {
    fn new() -> Self {
        Self {
            ram: vec![0; 0x4000],
            part_offset: 0,
            last_synced_part: 0,
            owed_calls: 0,
        }
    }
}

impl External for PerPartClockBus {
    fn read8(&mut self, address: u32) -> u8 {
        self.ram[(address & 0x3FFF) as usize]
    }
    fn read16(&mut self, address: u32) -> u16 {
        let off = (address & 0x3FFF) as usize;
        u16::from_le_bytes([self.ram[off], self.ram[off + 1]])
    }
    fn read32(&mut self, address: u32) -> u32 {
        let off = (address & 0x3FFF) as usize;
        u32::from_le_bytes(self.ram[off..off + 4].try_into().unwrap())
    }
    fn read_burst(&mut self, _address: u32) -> [u8; BURST] {
        [0; BURST]
    }
    fn write8(&mut self, address: u32, value: u8) {
        self.ram[(address & 0x3FFF) as usize] = value;
    }
    fn write16(&mut self, address: u32, value: u16) {
        let off = (address & 0x3FFF) as usize;
        self.ram[off..off + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn write32(&mut self, address: u32, value: u32) {
        let off = (address & 0x3FFF) as usize;
        self.ram[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn write_burst(&mut self, _address: u32, _data: &[u8; BURST]) {}
    fn owed(&mut self) -> Owed {
        self.owed_calls += 1;
        // Advance 4 peripheral clocks per part edge so TMU0 (prescaler /4)
        // ticks by 1 between part 1 and part 2 of a 2-access instruction!
        let delta = self.part_offset.saturating_sub(self.last_synced_part);
        self.last_synced_part = self.part_offset;
        Owed {
            core: 0,
            bus: 0,
            peripheral: (delta as u32) * 4,
        }
    }
}

impl FastMemoryBus for PerPartClockBus {
    fn set_access_part_offset(&mut self, part_cycles: u64) {
        self.part_offset = part_cycles;
    }
}

#[test]
fn multi_part_p4_register_op_syncs_on_chip_clocks_before_each_part() {
    let mut exact = Sh7750::power_on(0, VERSION);
    let mut exact_bus = PerPartClockBus::new();

    // Start TMU0 at TCNT0 = 100, prescaler /4 (TCR0 = 0, TSTR = 1).
    let _ = exact.on_chip.tmu.write(TCOR0, 100);
    let _ = exact.on_chip.tmu.write(TCNT0, 100);
    let _ = exact.on_chip.tmu.write(TCR0, 0);
    let _ = exact.on_chip.tmu.write(TSTR, 1);

    // `MAC.L @R1+, @R2+` with R1 = TCNT0, R2 = TCNT0 reads TCNT0 in part 1
    // (100 - 1 = 99) and TCNT0 again in part 2 (99 - 1 = 98), accumulating
    // 99 * 98 = 9702 in MACL!
    exact.cpu.regs.pc = P1_RAM;
    exact.cpu.regs.sr = sr::MD | sr::BL;
    exact.cpu.regs.r[1] = TCNT0;
    exact.cpu.regs.r[2] = TCNT0;
    exact_bus.ram[0..2].copy_from_slice(&mac_l(1, 2).to_le_bytes());

    let mut play = exact;
    let mut play_bus = PerPartClockBus::new();
    play_bus.ram.copy_from_slice(&exact_bus.ram);

    // Run Exact using part-by-part execution (matching `top-machine-dc::Machine::part`).
    let mut part_idx = 0_u64;
    loop {
        exact_bus.part_offset = part_idx;
        let ev = exact.part(&mut exact_bus);
        part_idx += 1;
        if ev.is_some() {
            break;
        }
    }

    // Run Play through `Sh4PlayEngine::bind_fast`.
    let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new());
    let mut driver = BlockDriver::new();
    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 20, 16);
    let mut exec = engine.bind_fast(&mut play, &mut play_bus, FastPolicy);
    let step = driver.step(&mut exec, budget).unwrap();

    // The block ends before the instruction, and nothing of it is done.
    assert_eq!(step.outcome.cycles_consumed, 0);
    assert_eq!(play_bus.owed_calls, 0);
    assert_eq!(play.cpu.regs.pc, P1_RAM);
    assert_eq!(play.cpu.regs.r[1], TCNT0);

    // The board runs the parts.
    for part in 0..part_idx {
        play_bus.part_offset = part;
        let (event, _) = engine.step_part_with_policy(&mut play, &mut play_bus, &FastPolicy);
        assert_eq!(event.is_some(), part + 1 == part_idx);
    }

    assert_eq!(exact_bus.owed_calls, 2, "Exact synced clocks on both parts");
    assert_eq!(
        play_bus.owed_calls, 2,
        "Play must sync clocks before each register access"
    );
    assert_eq!(exact.cpu.regs.macl, 99 * 98);
    assert_eq!(play.cpu.regs.macl, exact.cpu.regs.macl);
    assert_eq!(play.cpu.regs.mach, exact.cpu.regs.mach);
    assert_eq!(play.on_chip.tmu, exact.on_chip.tmu);
}

#[test]
fn invalidate_write_29bit_wraparound_evicts_cached_block_on_page_zero() {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new());
    let mut driver = BlockDriver::new();

    // Compile and cache a block on physical page 0 (`0x0000_0000`, reached via P1 `0x8000_0000`).
    chip.cpu.regs.pc = 0x8000_0000;
    chip.cpu.regs.sr = sr::MD | sr::BL;
    mem.write_rom_words(0, &[add_imm(0, 1), bra(-2), nop()]);

    let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(CYCLE_TICKS).unwrap(), 10, 16);
    {
        let mut bridge = mem.as_fast_bridge();
        let mut exec = engine.bind_fast(&mut chip, &mut bridge, FastPolicy);
        let _ = driver.step(&mut exec, budget).unwrap();
    }
    assert!(!engine.cache().is_empty());
    assert!(engine.code_page_bitmap().has_code(0));

    // A write spanning the 29-bit wraparound (`0x1FFF_FC00`, len `0x800`) wraps
    // onto page 0 and MUST evict the cached block on page 0 as well as clearing
    // its bitmap bit!
    let evicted = engine.invalidate_write(0x1FFF_FC00, 0x800);
    assert_eq!(
        evicted, 1,
        "wrapped write must evict cached block on page 0"
    );
    assert!(engine.cache().is_empty());
    assert!(!engine.code_page_bitmap().has_code(0));
}

// ---------------------------------------------------------------------------
// Runs of linked blocks
// ---------------------------------------------------------------------------

/// A subroutine in RAM, `ADD #1, R10`.
const CALLED: u32 = 0x1400;

/// A chip at `code`, with interrupts and exceptions open, the vectors at
/// `0x3000` and a variable for R1.
fn linked_scene(code: &[u16]) -> (Sh7750, PlatformMemory) {
    let mut chip = Sh7750::power_on(0, VERSION);
    let mut mem = PlatformMemory::new();
    chip.cpu.regs.set_sr(sr::MD);
    chip.cpu.regs.pc = P1_RAM + 0x1000;
    chip.cpu.regs.vbr = P1_RAM + 0x3000;
    chip.cpu.regs.r[1] = P1_RAM + 0x5000;
    chip.cpu.regs.r[6] = P1_RAM + CALLED;
    mem.write_ram_words(0x1000, code);
    mem.write_ram_words(CALLED, &[add_imm(10, 1), rts(), nop()]);
    (chip, mem)
}

/// Runs a program that never ends with linked blocks and without them, each
/// next to the reference loop, and gives the harness with linked blocks. The
/// steps stop at any distance from the end of a block, in cycles and in
/// instructions, and then use up either of them in a long run.
fn check_linked(
    name: &str,
    (chip, mem): &(Sh7750, PlatformMemory),
) -> LockstepHarness<ExactSubject, PlaySubject> {
    let run = |config| {
        let mut harness = make_harness(chip, mem.clone(), config, Mutant::None);
        let cycles = (1..=32).map(|cycles| LockstepStep::new(cycles, 4_096));
        let instructions = (1..=16).map(|instructions| LockstepStep::new(4_096, instructions));
        let long = [
            LockstepStep::new(4_096, 100_000),
            LockstepStep::new(100_000, 4_096),
            LockstepStep::new(3_001, 4_096).with_input(Input::StateRestore),
            LockstepStep::new(100_000, 4_096),
        ];
        for step in cycles.chain(instructions).chain(long) {
            harness
                .step(step)
                .unwrap_or_else(|error| panic!("{name}, {step:?}: {error:?}"));
        }
        harness
    };
    let linked = run(Sh4PlayConfig::new());
    let alone = run(Sh4PlayConfig::new().with_linked_blocks(false));
    // The same blocks, one by one or in runs.
    assert_eq!(
        linked.play().engine.stats(),
        alone.play().engine.stats(),
        "{name}"
    );
    assert_eq!(alone.play().longest_run, 1, "{name}");
    assert!(linked.play().longest_run > 1, "{name}");
    linked
}

/// Loops and calls of two subroutines.
fn loops_and_calls() -> (Sh7750, PlatformMemory) {
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        mov_l_store(10, 1),
        mov_l_load(1, 11),
        add_imm(10, 1),
        dt(9),
        bf(-6),
        jsr(6),
        nop(),
        jsr(7),
        nop(),
        bra(-12),
        nop(),
    ]);
    scene.0.cpu.regs.r[7] = P1_RAM + CALLED + 0x20;
    scene
        .1
        .write_ram_words(CALLED + 0x20, &[add_imm(10, 2), rts(), nop()]);
    scene
}

#[test]
fn linked_blocks_go_on_until_the_budget_ends() {
    let harness = check_linked("loops and calls", &loops_and_calls());
    // Nothing in the program ends a run, and no block has ten instructions.
    let longest = harness.play().longest_run;
    assert!(longest > 4_096 / 10, "{longest} blocks");

    // P1 and P2 have different blocks for the same memory.
    let mut scene = loops_and_calls();
    scene.0.cpu.regs.r[7] = 0xAC00_0000 + CALLED;
    check_linked("P1 and P2", &scene);

    // `FPSCR` is in the key: a run follows it from block to block.
    let mut scene = linked_scene(&[
        mov_imm(9, 2),
        fmov_store(0, 1),
        fmov_load(1, 2),
        fschg(),
        fmov_load(1, 4),
        fschg(),
        frchg(),
        add_imm(10, 1),
        frchg(),
        dt(9),
        bf(-11),
        bra(-13),
        nop(),
    ]);
    scene.0.cpu.regs.fr = core::array::from_fn(|n| 0x3F80_0000 + n as u32);
    let harness = check_linked("FPSCR", &scene);
    let longest = harness.play().longest_run;
    assert!(longest > 4_096 / 10, "{longest} blocks");

    // Here each turn of the loop has the other `SZ` and `FR`. An address links
    // only to the block that ran there last, so each turn ends the run.
    let mut scene = linked_scene(&[
        mov_imm(9, 2),
        fmov_store(0, 1),
        fmov_load(1, 2),
        fschg(),
        frchg(),
        add_imm(10, 1),
        dt(9),
        bf(-8),
        bra(-10),
        nop(),
    ]);
    scene.0.cpu.regs.fr = core::array::from_fn(|n| 0x3F80_0000 + n as u32);
    check_linked("a loop that changes FPSCR", &scene);
}

#[test]
fn a_device_access_ends_a_run_at_its_own_clock() {
    let mut scene = linked_scene(&[
        mov_imm(9, 4),
        add_imm(10, 1),
        dt(9),
        bf(-4),
        mov_l_store(10, 2),
        mov_l_load(2, 11),
        bra(-8),
        nop(),
    ]);
    scene.0.cpu.regs.r[2] = 0xA000_0000 | MMIO_BASE;
    // The harness compares the clock of each access.
    let harness = check_linked("device", &scene);
    assert!(harness.exact().chip.cpu.regs.r[11] > 100);
    // Up to the store: four turns of the loop and what follows the last load.
    assert!(harness.play().longest_run <= 6);
}

#[test]
fn a_new_interrupt_mask_block_bit_or_bank_ends_a_run() {
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        add_imm(10, 1),
        dt(9),
        bf(-4),
        ldc_sr(12),
        add_imm(10, 1),
        ldc_sr(14),
        add_imm(3, 1),
        ldc_sr(13),
        bra(-11),
        add_imm(3, 2),
    ]);
    scene.0.cpu.regs.r[12] = sr::MD | sr::IMASK;
    scene.0.cpu.regs.r[13] = sr::MD;
    scene.0.cpu.regs.r[14] = sr::MD | sr::RB | sr::BL;
    let harness = check_linked("SR", &scene);
    assert!(harness.play().longest_run <= 6);

    // `SR.T` and `SR.S` are nothing to a block or an interrupt.
    scene.0.cpu.regs.r[12] = sr::MD | sr::T;
    scene.0.cpu.regs.r[14] = sr::MD | sr::S;
    let harness = check_linked("SR.T", &scene);
    assert!(harness.play().longest_run > 100);
}

#[test]
fn a_run_takes_new_code_written_by_one_of_its_blocks() {
    let mut scene = linked_scene(&[
        mov_w_store(8, 6),
        jsr(6),
        xor_reg(13, 8),
        mov_imm(9, 2),
        dt(9),
        bf(-3),
        jsr(6),
        nop(),
        bra(-10),
        nop(),
    ]);
    scene.0.cpu.regs.r[8] = u32::from(add_imm(10, 5));
    scene.0.cpu.regs.r[13] = u32::from(add_imm(10, 5) ^ add_imm(10, 1));
    let harness = check_linked("code", &scene);
    assert!(harness.play().engine.stats().write_invalidations > 100);
}

#[test]
fn a_run_ends_before_a_page_that_goes_through_the_mmu() {
    let mut scene = loops_and_calls();
    let chip = &mut scene.0;
    let mmu = &mut chip.on_chip.mmu;
    let _ = mmu.write(PTEH, 0x0000_1000 | 1);
    let _ = mmu.write(PTEL, 0x0C00_1000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4));
    mmu.load();
    let _ = mmu.write(MMUCR, MMUCR_AT);
    chip.cpu.regs.r[7] = CALLED;
    let harness = check_linked("MMU", &scene);
    assert!(harness.exact().chip.cpu.regs.r[10] > 100);
    assert_eq!(harness.exact().chip.cpu.expevt, scene.0.cpu.expevt);
}

#[test]
fn an_exception_or_an_idle_loop_ends_a_run() {
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        add_imm(10, 1),
        dt(9),
        bf(-4),
        trapa(1),
        mov_reg(14, 12),
        add_imm(12, 1),
        mov_l_load(12, 13), // not aligned, until the handler puts R12 right
        bra(-10),
        nop(),
    ]);
    scene.0.cpu.regs.r[14] = P1_RAM + 0x5000;
    scene
        .1
        .write_ram_words(0x3100, &[mov_reg(14, 12), add_imm(11, 1), rte(), nop()]);
    let harness = check_linked("exceptions", &scene);
    assert!(harness.exact().chip.cpu.regs.r[11] > 100);

    let mut scene = linked_scene(&[add_imm(10, 1), dt(9), bf(-4), bra(-2), nop()]);
    scene.0.cpu.regs.r[9] = 1_000;
    let harness = check_linked("idle loop", &scene);
    assert!(harness.play().engine.stats().idle_collapses > 0);
}

/// A block runs in stretches when the whole of it fits in the budget. Each
/// scene has one kind of instruction that ends a stretch, in the middle of a
/// block, and a short loop that goes on in the same run.
#[test]
fn a_stretch_ends_at_what_needs_a_step_of_its_own() {
    // A device, in one access and in the two of `MAC.L`.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        add_imm(10, 1),
        mov_l_store(10, 1),
        dt(9),
        bf(-5),
        mov_l_load(1, 11),
        mov_l_store(10, 2),
        add_reg(11, 12),
        mov_l_load(2, 13),
        mov_reg(1, 4),
        mov_reg(1, 5),
        mac_l(4, 5),
        add_imm(12, 3),
        mov_reg(2, 4),
        mac_l(4, 5),
        mov_l_store(12, 5),
        bra(-18),
        nop(),
    ]);
    scene.0.cpu.regs.r[2] = 0xA000_0000 | MMIO_BASE;
    let harness = check_linked("devices in a block", &scene);
    assert!(harness.exact().chip.cpu.regs.r[13] > 100);

    // A store over the next instructions of its own block: `ADD #1, R10` and
    // `ADD #5, R10` in turn.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        dt(9),
        bf(-3),
        add_imm(12, 1),
        mov_w_store(8, 7),
        xor_reg(14, 8),
        add_imm(10, 1),
        add_imm(12, 1),
        bra(-10),
        nop(),
    ]);
    scene.0.cpu.regs.r[7] = P1_RAM + 0x1000 + 6 * 2;
    scene.0.cpu.regs.r[8] = u32::from(add_imm(10, 5));
    scene.0.cpu.regs.r[14] = u32::from(add_imm(10, 5) ^ add_imm(10, 1));
    let harness = check_linked("code of the block itself", &scene);
    assert!(harness.play().engine.stats().write_invalidations > 100);

    // An FPU trap after other instructions, and its handler, which goes on
    // after the division.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        fadd(4, 2),
        dt(9),
        bf(-4),
        add_imm(10, 1),
        fmov_store(2, 1),
        fdiv(0, 4),
        fadd(6, 2),
        bra(-10),
        nop(),
    ]);
    let regs = &mut scene.0.cpu.regs;
    regs.set_fpscr(fpscr::DN | fpscr::DIVIDE_BY_ZERO << fpscr::ENABLE_SHIFT);
    regs.fr = [0x3F80_0000; 16];
    regs.fr[0] = 0;
    scene.1.write_ram_words(
        0x3100,
        &[
            stc_spc(12),
            add_imm(12, 2),
            ldc_spc(12),
            add_imm(11, 1),
            rte(),
            nop(),
        ],
    );
    let harness = check_linked("FPU trap", &scene);
    assert!(harness.exact().chip.cpu.regs.r[11] > 100);
}

/// A TLB miss takes the exception of its own instruction, with the ones before
/// it done: in the middle of a stretch, after an access that the MMU allows, and
/// in a block of translated memory.
#[test]
fn a_tlb_miss_in_the_middle_of_a_block() {
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        add_imm(10, 1),
        dt(9),
        bf(-4),
        mov_l_store(10, 1),
        mov_l_load(5, 3),
        mov_reg(4, 12),
        mov_l_load(12, 13), // no entry, until the handler puts R12 right
        add_reg(13, 3),
        jsr(7),
        nop(),
        bra(-13),
        nop(),
    ]);
    let chip = &mut scene.0;
    let mmu = &mut chip.on_chip.mmu;
    let _ = mmu.write(PTEH, 0x0000_1000 | 1);
    let _ = mmu.write(PTEL, 0x0C00_1000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4));
    mmu.load();
    let _ = mmu.write(MMUCR, MMUCR_AT);
    chip.cpu.regs.r[4] = 0x0000_6000;
    chip.cpu.regs.r[5] = 0x0000_1000;
    chip.cpu.regs.r[7] = CALLED + 0x20;
    chip.cpu.regs.r[14] = P1_RAM + 0x5000;
    scene.1.write_ram_words(
        CALLED + 0x20,
        &[
            add_imm(10, 2),
            mov_reg(4, 12),
            mov_l_load(12, 13),
            add_reg(13, 3),
            rts(),
            nop(),
        ],
    );
    scene
        .1
        .write_ram_words(0x3400, &[mov_reg(14, 12), add_imm(11, 1), rte(), nop()]);
    let harness = check_linked("TLB miss", &scene);
    assert!(harness.exact().chip.cpu.regs.r[11] > 100);
    assert_eq!(harness.exact().chip.cpu.expevt, 0x040);
}

/// A delayed branch runs in the stretch with the instruction in its slot, or
/// with the full path if the slot needs more. Each scene runs next to the
/// reference loop.
#[test]
fn a_delayed_branch_belongs_to_the_stretch() {
    // Slots in RAM and in a device that see the new PR.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        add_imm(10, 1),
        dt(9),
        bfs(-4),
        mov_l_store(10, 1),
        mov_reg(1, 5),
        jsr(6),
        sts_l_pr(5),
        mov_reg(2, 5),
        add_imm(5, 4),
        jsr(6),
        sts_l_pr(5),
        bra(-14),
        sts_pr(12),
    ]);
    scene.0.cpu.regs.r[2] = 0xA000_0000 | MMIO_BASE;
    let harness = check_linked("PR in the slot", &scene);
    assert_eq!(
        harness.exact().chip.cpu.regs.r[12],
        P1_RAM + 0x1000 + 12 * 2
    );

    // A store in the slot over `ADD #1, R10` at the target.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        dt(9),
        bf(-3),
        xor_reg(14, 8),
        bra(0),
        mov_w_store(8, 7),
        add_imm(10, 1),
        bra(-9),
        nop(),
    ]);
    scene.0.cpu.regs.r[7] = P1_RAM + 0x1000 + 6 * 2;
    scene.0.cpu.regs.r[8] = u32::from(add_imm(10, 5));
    scene.0.cpu.regs.r[14] = u32::from(add_imm(10, 5) ^ add_imm(10, 1));
    let harness = check_linked("code at the target", &scene);
    assert!(harness.play().engine.stats().write_invalidations > 100);

    // An FPU trap in the slot. The handler goes on with the slot, which traps
    // again without the branch.
    let mut scene = linked_scene(&[
        mov_imm(9, 3),
        fadd(4, 2),
        dt(9),
        bf(-4),
        bra(2),
        fdiv(0, 4),
        bra(-8),
        nop(),
    ]);
    let regs = &mut scene.0.cpu.regs;
    regs.set_fpscr(fpscr::DN | fpscr::DIVIDE_BY_ZERO << fpscr::ENABLE_SHIFT);
    regs.fr = [0x3F80_0000; 16];
    regs.fr[0] = 0;
    scene.1.write_ram_words(
        0x3100,
        &[
            stc_spc(12),
            add_imm(12, 2),
            ldc_spc(12),
            add_imm(11, 1),
            rte(),
            nop(),
        ],
    );
    let harness = check_linked("FPU trap in the slot", &scene);
    assert!(harness.exact().chip.cpu.regs.r[11] > 100);
}

/// Runs `steps` steps of linked blocks with a whole budget each. `seen` gets
/// the chip before and after each step, the blocks that ran and whether the
/// reference loop took over.
fn step_linked<B: FastMemoryBus>(
    chip: &mut Sh7750,
    bus: &mut B,
    engine: &mut Sh4PlayEngine,
    policy: impl CodeMemoryPolicy + Copy,
    steps: u32,
    mut seen: impl FnMut(&Sh7750, &Sh7750, u64, bool),
) {
    let ticks = NonZeroU64::new(CYCLE_TICKS).unwrap();
    let budget = BlockBudget::new(Time::dc(0), ticks, 4_096, 4_096);
    let mut driver = BlockDriver::new();
    for _ in 0..steps {
        let (before, blocks) = (*chip, engine.stats().blocks_executed);
        let mut exec = engine.bind_fast(chip, bus, policy).linked();
        let step = driver.step(&mut exec, budget).unwrap();
        let blocks = engine.stats().blocks_executed - blocks;
        seen(&before, chip, blocks, step.fell_back_to_exact);
    }
}

#[test]
fn a_board_that_asks_gets_its_turn_after_each_block() {
    let longest = |asks| {
        let (mut chip, mut mem) = loops_and_calls();
        mem.asks = asks;
        let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new());
        let mut longest = 0;
        step_linked(
            &mut chip,
            &mut mem,
            &mut engine,
            FastPolicy,
            50,
            |_, _, blocks, _| longest = longest.max(blocks),
        );
        longest
    };
    assert_eq!(longest(true), 1);
    assert!(longest(false) > 100);
}

/// RAM that holds code only while it is open.
#[derive(Clone, Copy)]
struct OpenRam(bool);

impl CodeMemoryPolicy for OpenRam {
    fn is_executable(&self, phys_addr: u32) -> bool {
        FastPolicy.is_executable(phys_addr) && (self.0 || phys_addr < ROM_LEN as u32)
    }

    fn is_mmio(&self, phys_addr: u32) -> bool {
        FastPolicy.is_mmio(phys_addr)
    }

    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        FastPolicy.canonical_phys(phys_addr)
    }
}

#[test]
fn a_run_does_not_enter_memory_that_holds_no_code_now() {
    let (mut chip, mut mem) = linked_scene(&[]);
    chip.cpu.regs.pc = 0xA000_0000;
    mem.write_rom_words(
        0,
        &[mov_imm(9, 2), dt(9), bf(-3), jsr(6), nop(), bra(-7), nop()],
    );
    let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new());
    let mut bus = mem.as_fast_bridge();
    let mut longest = 0;
    step_linked(
        &mut chip,
        &mut bus,
        &mut engine,
        OpenRam(true),
        50,
        |_, _, blocks, _| longest = longest.max(blocks),
    );
    assert!(longest > 100, "{longest} blocks");

    // The blocks of the subroutine are still in the cache.
    let count = chip.cpu.regs.r[10];
    step_linked(
        &mut chip,
        &mut bus,
        &mut engine,
        OpenRam(false),
        50,
        |before, after, _, exact| {
            assert!(exact || before.cpu.regs.r[10] == after.cpu.regs.r[10]);
        },
    );
    assert!(chip.cpu.regs.r[10] > count);
}
