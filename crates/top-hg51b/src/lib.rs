// SPDX-License-Identifier: MPL-2.0
//! Hitachi `HG51B169` (Capcom `Cx4`) 24-bit RISC DSP core for `TopEmu`.
//!
//! Implements the clean-room hardware contract specified in
//! `crates/top-core/src/snes/chips/cx4.rs`:
//! - 16-bit instruction set operating on a 24-bit datapath
//! - 2×256-word program cache with tag lookup, locks, forced preload, and page wrap
//! - 3 KiB shared data RAM with internal `$C00–$FFF` -> `$800–$BFF` fold
//! - 3 KiB internal data ROM (`1024 × 24`-bit packed lookup words)
//! - Cycle-paced byte DMA with fault lock and `$7F53` recovery
//! - Timed external byte transfers (`$2E` / `$2F`) and `WAIT`
//! - Host register aperture `$7F40–$7FFF` (mirrored at `$6F40–$6FFF`), suspend, and IRQ
//! - Zero `unsafe`, zero floating-point arithmetic, `#![no_std]` (`alloc` for disassembly only).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod alu;
pub mod disassemble;

#[cfg(test)]
mod tests;

use alu::{
    CONSTANTS, Flags, MASK_24, add, multiply_signed_24, preshift_a, rotate_right,
    shift_left_logical, shift_right_arith, shift_right_logical, sign_extend_byte, sign_extend_word,
};
use top_state::pod_struct;

pub use disassemble::{disassemble, disassemble_bytes, selector_name};

/// Size of the Cx4 shared internal data RAM in bytes (3 KiB).
pub const RAM_BYTES: usize = 3072;
/// Size of one physical program cache page in bytes (`256 × 16`-bit words).
pub const CACHE_PAGE_BYTES: usize = 512;
/// Total size of both physical program cache pages in bytes (`2 × 256` words).
pub const PRAM_BYTES: usize = 1024;
/// Size of the internal Cx4 data ROM in bytes (`1024 × 24`-bit packed words).
pub const DATA_ROM_BYTES: usize = 3072;
/// Number of 24-bit lookup words in the internal Cx4 data ROM.
pub const DATA_ROM_WORDS: usize = 1024;
/// Maximum 23-bit logical word PC (`(pb << 8) | pc`).
pub const MAX_LOGICAL_PC: u32 = 0x007F_FFFF;

const CF_PAGE: u8 = 1 << 0;
const CF_VALID0: u8 = 1 << 1;
const CF_VALID1: u8 = 1 << 2;
const CF_LOCK0: u8 = 1 << 3;
const CF_LOCK1: u8 = 1 << 4;
const CF_FILLING: u8 = 1 << 5;
const CF_FILL_PAGE: u8 = 1 << 6;

const CTRL_HALTED: u8 = 1 << 0;
const CTRL_FAULT_LOCK: u8 = 1 << 1;
const CTRL_SUSPENDED: u8 = 1 << 2;
const CTRL_IRQ_DISABLE: u8 = 1 << 3;
const CTRL_IRQ_LATCH: u8 = 1 << 4;
const CTRL_IRQ_LINE: u8 = 1 << 5;
const CTRL_SINGLE_ROM: u8 = 1 << 6;
const CTRL_WAITING_EXT: u8 = 1 << 7;

const DMA_IDLE: u8 = 0;
const DMA_START_BYTE: u8 = 1;
const DMA_SOURCE_WAIT: u8 = 2;
const DMA_DEST_WAIT: u8 = 3;

const EXT_IDLE: u8 = 0;
const EXT_READ: u8 = 1;
const EXT_WRITE: u8 = 2;

/// Memory classification on the Cx4 24-bit external bus (`cx4.rs` note 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusKind {
    /// Cartridge program ROM (read-only, `1 + rom_wait` cycles/byte).
    Rom,
    /// Cartridge save RAM (read/write, `1 + ram_wait` cycles/byte).
    SaveRam,
    /// Cx4 internal 3 KiB shared data RAM (read/write, `1` cycle/byte).
    InternalRam,
    /// Unmapped address (reads `0`, faults DMA).
    Unmapped,
}

/// Side-effect-free memory reads supplied by the SNES cartridge board.
pub trait ReadBus {
    /// Classify a 24-bit Cx4 bus address.
    fn classify_bus(&self, addr: u32) -> BusKind;
    /// Read one byte from the 24-bit Cx4 bus.
    fn read_bus(&self, addr: u32) -> u8;
    /// Read one byte from the 3 KiB internal data RAM (`offset` in `0..3072`).
    fn read_ram(&self, offset: usize) -> u8;
    /// Read one byte from the 1 KiB program cache (`offset` in `0..1024`).
    fn read_cache(&self, offset: usize) -> u8;
    /// Read one 24-bit lookup word from the 3 KiB internal data ROM (`index` in `0..1024`).
    fn read_data_rom(&self, index: u16) -> u32;
}

/// Mutable bus interface for Cx4 execution, DMA, and cache refills.
pub trait Bus: ReadBus {
    /// Write one byte to the 24-bit Cx4 bus (internal RAM or save RAM).
    fn write_bus(&mut self, addr: u32, value: u8);
    /// Write one byte to the 3 KiB internal data RAM (`offset` in `0..3072`).
    fn write_ram(&mut self, offset: usize, value: u8);
    /// Write one byte to the 1 KiB program cache (`offset` in `0..1024`).
    fn write_cache(&mut self, offset: usize, value: u8);
}

/// Result of advancing the Cx4 by one 50 ns oscillator cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CycleResult {
    /// Starting 23-bit logical PC of an instruction that retired on this cycle.
    pub retired_pc: Option<u32>,
}

/// Architectural register snapshot for debugger inspection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Registers {
    pub pc: u32,
    pub pb: u16,
    pub p: u16,
    pub a: u32,
    pub flags: u8,
    pub mul_hi: u32,
    pub mul_lo: u32,
    pub mdr: u32,
    pub rom_latch: u32,
    pub ram_latch: u32,
    pub bus_addr: u32,
    pub ram_dp: u32,
    pub sp: u8,
    pub status: u8,
    pub r: [u32; 16],
}

/// Fold a 12-bit internal DSP RAM address (`$C00–$FFF` -> `$800–$BFF`, `cx4.rs` note 2).
#[must_use]
pub fn fold_internal_ram(addr: u32) -> usize {
    let [lo, hi, ..] = addr.to_le_bytes();
    let low = u16::from_le_bytes([lo, hi & 0x0F]);
    let folded = if low >= 0x0C00 { low - 0x0400 } else { low };
    usize::from(folded)
}

/// Canonical POD scalar state of the Hitachi `HG51B169` (`Cx4`) DSP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Core {
    pub a: u32,
    pub r: [u32; 16],
    pub flags: u8,
    pub mul_hi: u32,
    pub mul_lo: u32,
    pub mdr: u32,
    pub rom_latch: u32,
    pub ram_latch: u32,
    pub bus_addr: u32,
    pub ram_dp: u32,
    pub p: u16,
    pub pb: u16,
    pub pc: u8,
    pub sp: u8,
    pub stack_pb: [u16; 8],
    pub stack_pc: [u8; 8],
    pub prg_base: u32,
    pub start_page: u16,
    pub start_pc: u8,
    pub cache_tag: [u32; 2],
    pub cache_flags: u8,
    pub fill_tag: u32,
    pub fill_index: u16,
    pub fill_wait: u8,
    pub dma_src: u32,
    pub dma_len: u16,
    pub dma_dst: u32,
    pub dma_phase: u8,
    pub dma_wait: u8,
    pub dma_dst_cost: u8,
    pub dma_byte: u8,
    pub ext_addr: u32,
    pub ext_wait: u8,
    pub ext_state: u8,
    pub rom_wait: u8,
    pub ram_wait: u8,
    pub control: u8,
    pub suspend_cycles: u16,
    pub exec_wait: u8,
    pub active_pc: u32,
    pub vectors: [u8; 32],
}

pod_struct!(Core {
    1 => a: u32,
    2 => r: [u32; 16],
    3 => flags: u8,
    4 => mul_hi: u32,
    5 => mul_lo: u32,
    6 => mdr: u32,
    7 => rom_latch: u32,
    8 => ram_latch: u32,
    9 => bus_addr: u32,
    10 => ram_dp: u32,
    11 => p: u16,
    12 => pb: u16,
    13 => pc: u8,
    14 => sp: u8,
    15 => stack_pb: [u16; 8],
    16 => stack_pc: [u8; 8],
    17 => prg_base: u32,
    18 => start_page: u16,
    19 => start_pc: u8,
    20 => cache_tag: [u32; 2],
    21 => cache_flags: u8,
    22 => fill_tag: u32,
    23 => fill_index: u16,
    24 => fill_wait: u8,
    25 => dma_src: u32,
    26 => dma_len: u16,
    27 => dma_dst: u32,
    28 => dma_phase: u8,
    29 => dma_wait: u8,
    30 => dma_dst_cost: u8,
    31 => dma_byte: u8,
    32 => ext_addr: u32,
    33 => ext_wait: u8,
    34 => ext_state: u8,
    35 => rom_wait: u8,
    36 => ram_wait: u8,
    37 => control: u8,
    38 => suspend_cycles: u16,
    39 => exec_wait: u8,
    40 => active_pc: u32,
    41 => vectors: [u8; 32],
});

impl Default for Core {
    fn default() -> Self {
        Self::power_on()
    }
}

impl Core {
    /// Reset / cold power-on state (`cx4.rs` note 8): halted, single-ROM bit set,
    /// IRQ enabled, both waits = 3 (`$33`), zero status.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            a: 0,
            r: [0; 16],
            flags: 0,
            mul_hi: 0,
            mul_lo: 0,
            mdr: 0,
            rom_latch: 0,
            ram_latch: 0,
            bus_addr: 0,
            ram_dp: 0,
            p: 0,
            pb: 0,
            pc: 0,
            sp: 0,
            stack_pb: [0; 8],
            stack_pc: [0; 8],
            prg_base: 0,
            start_page: 0,
            start_pc: 0,
            cache_tag: [0; 2],
            cache_flags: 0,
            fill_tag: 0,
            fill_index: 0,
            fill_wait: 0,
            dma_src: 0,
            dma_len: 0,
            dma_dst: 0,
            dma_phase: DMA_IDLE,
            dma_wait: 0,
            dma_dst_cost: 0,
            dma_byte: 0,
            ext_addr: 0,
            ext_wait: 0,
            ext_state: EXT_IDLE,
            rom_wait: 3,
            ram_wait: 3,
            control: CTRL_HALTED | CTRL_SINGLE_ROM,
            suspend_cycles: 0,
            exec_wait: 0,
            active_pc: 0,
            vectors: [0; 32],
        }
    }

    /// Reset the core to power-on register state.
    pub const fn reset(&mut self) {
        *self = Self::power_on();
    }

    /// Validate all POD invariants before admitting a deserialized savestate.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.a <= MASK_24
            && self.r.iter().all(|&v| v <= MASK_24)
            && self.flags <= 0x0F
            && self.mul_hi <= MASK_24
            && self.mul_lo <= MASK_24
            && self.mdr <= MASK_24
            && self.rom_latch <= MASK_24
            && self.ram_latch <= MASK_24
            && self.bus_addr <= MASK_24
            && self.ram_dp <= MASK_24
            && self.p <= 0x7FFF
            && self.pb <= 0x7FFF
            && self.start_page <= 0x7FFF
            && self.sp <= 7
            && self.stack_pb.iter().all(|&pb| pb <= 0x7FFF)
            && self.prg_base <= MASK_24
            && self.cache_tag[0] <= MASK_24
            && self.cache_tag[1] <= MASK_24
            && self.cache_flags <= 0x7F
            && self.fill_tag <= MASK_24
            && self.fill_index <= 512
            && self.fill_wait <= 8
            && self.dma_src <= MASK_24
            && self.dma_dst <= MASK_24
            && self.dma_phase <= DMA_DEST_WAIT
            && self.dma_wait <= 8
            && self.dma_dst_cost <= 8
            && self.ext_addr <= MASK_24
            && self.ext_wait <= 7
            && self.ext_state <= EXT_WRITE
            && self.rom_wait <= 7
            && self.ram_wait <= 7
            && self.suspend_cycles <= 224
            && self.exec_wait <= 2
            && self.active_pc <= MAX_LOGICAL_PC
    }

    /// Live 23-bit logical word PC (`((pb & 0x7FFF) << 8) | pc`).
    #[must_use]
    pub const fn logical_pc(&self) -> u32 {
        let [p0, p1] = (self.pb & 0x7FFF).to_le_bytes();
        u32::from_le_bytes([self.pc, p0, p1, 0])
    }

    /// Whether the S-CPU `/IRQ` output line is currently asserted.
    #[must_use]
    pub const fn irq_line(&self) -> bool {
        self.control & CTRL_IRQ_LINE != 0
    }

    /// Whether the internal Cx4 IRQ latch (status bit 1) is set.
    #[must_use]
    pub const fn irq_latch(&self) -> bool {
        self.control & CTRL_IRQ_LATCH != 0
    }

    /// Whether the core is currently halted.
    #[must_use]
    pub const fn halted(&self) -> bool {
        self.control & CTRL_HALTED != 0
    }

    /// Whether the core is locked by a DMA fault (requires `$7F53` write to clear).
    #[must_use]
    pub const fn fault_lock(&self) -> bool {
        self.control & CTRL_FAULT_LOCK != 0
    }

    /// Whether the core is currently suspended.
    #[must_use]
    pub const fn suspended(&self) -> bool {
        self.control & CTRL_SUSPENDED != 0
    }

    /// Whether a program cache refill is currently in progress.
    #[must_use]
    pub const fn cache_filling(&self) -> bool {
        self.cache_flags & CF_FILLING != 0
    }

    /// Whether a Cx4 DMA transfer is currently active.
    #[must_use]
    pub const fn dma_active(&self) -> bool {
        self.dma_phase != DMA_IDLE
    }

    /// Whether a timed external bus transfer (`$2E`/`$2F`) is pending.
    #[must_use]
    pub const fn ext_pending(&self) -> bool {
        self.ext_state != EXT_IDLE
    }

    /// Selected physical cache page (`false` = page 0, `true` = page 1).
    #[must_use]
    pub const fn cache_page(&self) -> bool {
        self.cache_flags & CF_PAGE != 0
    }

    /// Whether physical cache page `page` (`0` or `1`) holds a valid tag.
    #[must_use]
    pub const fn cache_valid(&self, page: usize) -> bool {
        let mask = if page == 0 { CF_VALID0 } else { CF_VALID1 };
        self.cache_flags & mask != 0
    }

    /// Whether physical cache page `page` (`0` or `1`) is replacement-locked.
    #[must_use]
    pub const fn page_locked(&self, page: usize) -> bool {
        let mask = if page == 0 { CF_LOCK0 } else { CF_LOCK1 };
        self.cache_flags & mask != 0
    }

    /// Status byte read at `$7F53–$7F5F` (`cx4.rs` register map).
    /// Bit 0 = suspended, bit 1 = IRQ latch, bit 6 = running, bit 7 = busy.
    #[must_use]
    pub const fn status(&self) -> u8 {
        let busy = self.cache_filling() || self.dma_active() || self.ext_pending();
        let running = busy || !self.halted();
        let mut s = 0u8;
        if self.suspended() {
            s |= 0x01;
        }
        if self.irq_latch() {
            s |= 0x02;
        }
        if running {
            s |= 0x40;
        }
        if busy {
            s |= 0x80;
        }
        s
    }

    /// Architectural register snapshot for debugger views.
    #[must_use]
    pub const fn registers(&self) -> Registers {
        Registers {
            pc: self.logical_pc(),
            pb: self.pb,
            p: self.p,
            a: self.a,
            flags: self.flags,
            mul_hi: self.mul_hi,
            mul_lo: self.mul_lo,
            mdr: self.mdr,
            rom_latch: self.rom_latch,
            ram_latch: self.ram_latch,
            bus_addr: self.bus_addr,
            ram_dp: self.ram_dp,
            sp: self.sp,
            status: self.status(),
            r: self.r,
        }
    }

    /// True when stepping additional oscillator cycles cannot change any state.
    #[must_use]
    pub const fn is_completely_idle(&self) -> bool {
        !self.cache_filling()
            && self.dma_phase == DMA_IDLE
            && self.ext_state == EXT_IDLE
            && !(self.suspended() && self.suspend_cycles > 0)
            && (self.halted() || self.fault_lock() || self.suspended())
    }

    /// If the next oscillator cycle will fetch and execute a new instruction,
    /// returns its 23-bit logical word PC `((pb & 0x7FFF) << 8) | pc`.
    #[must_use]
    pub const fn pending_pc(&self) -> Option<u32> {
        if self.fault_lock()
            || self.suspended()
            || self.cache_filling()
            || self.dma_active()
            || self.halted()
            || self.exec_wait != 0
            || self.waiting_ext()
        {
            return None;
        }
        Some(self.logical_pc())
    }

    /// Compute the 24-bit cartridge-bus byte address for logical page `page`.
    #[must_use]
    pub const fn page_tag(&self, page: u16) -> u32 {
        let [p0, p1] = (page & 0x7FFF).to_le_bytes();
        let offset = u32::from_le_bytes([p0, p1, 0, 0]) << 9;
        self.prg_base.wrapping_add(offset) & MASK_24
    }

    /// Side-effect-free peek of an instruction word at 23-bit logical PC `logical_pc`,
    /// reading from the resident cache page when present or falling back to the bus.
    #[must_use]
    pub fn peek_instruction(&self, bus: &impl ReadBus, logical_pc: u32) -> u16 {
        let [idx, page_lo, page_hi, _] = logical_pc.to_le_bytes();
        let page = u16::from_le_bytes([page_lo, page_hi & 0x7F]);
        let tag = self.page_tag(page);
        let word_off = usize::from(idx) * 2;
        for phys in 0..2 {
            if self.cache_valid(phys) && self.cache_tag[phys] == tag {
                let base = phys * CACHE_PAGE_BYTES + word_off;
                return u16::from_le_bytes([bus.read_cache(base), bus.read_cache(base + 1)]);
            }
        }
        let byte_addr = tag.wrapping_add(u32::from(idx) * 2) & MASK_24;
        let lo = bus.read_bus(byte_addr);
        let hi = bus.read_bus(byte_addr.wrapping_add(1) & MASK_24);
        u16::from_le_bytes([lo, hi])
    }

    /// Side-effect-free host read across `$6000–$7FFF` (banks `$00–$3F` / `$80–$BF`).
    #[must_use]
    pub fn read_host(&self, bus: &impl ReadBus, offset: u16) -> u8 {
        let reg = (offset & 0x0FFF) | 0x7000;
        match reg {
            0x7000..=0x7BFF => bus.read_ram(usize::from(reg - 0x7000)),
            0x7F40..=0x7F42 => self.dma_src.to_le_bytes()[usize::from(reg - 0x7F40)],
            0x7F43..=0x7F44 => self.dma_len.to_le_bytes()[usize::from(reg - 0x7F43)],
            0x7F45..=0x7F47 => self.dma_dst.to_le_bytes()[usize::from(reg - 0x7F45)],
            0x7F48 => u8::from(self.cache_page()),
            0x7F49..=0x7F4B => self.prg_base.to_le_bytes()[usize::from(reg - 0x7F49)],
            0x7F4C => (u8::from(self.page_locked(1)) << 1) | u8::from(self.page_locked(0)),
            0x7F4D..=0x7F4E => self.start_page.to_le_bytes()[usize::from(reg - 0x7F4D)],
            0x7F4F => self.start_pc,
            0x7F50 => ((self.rom_wait & 7) << 4) | (self.ram_wait & 7),
            0x7F51 => u8::from(self.irq_disable()),
            0x7F52 => u8::from(self.single_rom()),
            0x7F53..=0x7F5F => self.status(),
            0x7F60..=0x7F7F => self.vectors[usize::from(reg - 0x7F60)],
            0x7F80..=0x7FAF => {
                let rel = usize::from(reg - 0x7F80);
                self.r[rel / 3].to_le_bytes()[rel % 3]
            }
            0x7FC0..=0x7FEF => {
                let rel = usize::from(reg - 0x7FC0);
                self.r[rel / 3].to_le_bytes()[rel % 3]
            }
            _ => 0,
        }
    }

    /// Host write across `$6000–$7FFF` (banks `$00–$3F` / `$80–$BF`).
    pub fn write_host(&mut self, bus: &mut impl Bus, offset: u16, value: u8) {
        let reg = (offset & 0x0FFF) | 0x7000;
        match reg {
            0x7000..=0x7BFF => bus.write_ram(usize::from(reg - 0x7000), value),
            0x7F40..=0x7F42 => set_lane_24(&mut self.dma_src, usize::from(reg - 0x7F40), value),
            0x7F43..=0x7F44 => set_lane_16(&mut self.dma_len, usize::from(reg - 0x7F43), value),
            0x7F45..=0x7F47 => {
                set_lane_24(&mut self.dma_dst, usize::from(reg - 0x7F45), value);
                if reg == 0x7F47 && self.halted() && !self.fault_lock() && self.dma_len != 0 {
                    self.dma_phase = DMA_START_BYTE;
                }
            }
            0x7F48 => {
                self.set_cache_page(value & 1 != 0);
                if self.halted() && !self.fault_lock() {
                    let page = usize::from(self.cache_page());
                    let tag = self.page_tag(self.start_page);
                    self.start_cache_fill(page, tag);
                }
            }
            0x7F49..=0x7F4B => set_lane_24(&mut self.prg_base, usize::from(reg - 0x7F49), value),
            0x7F4C => {
                self.set_page_lock(0, value & 1 != 0);
                self.set_page_lock(1, value & 2 != 0);
            }
            0x7F4D => set_lane_16(&mut self.start_page, 0, value),
            0x7F4E => set_lane_16(&mut self.start_page, 1, value & 0x7F),
            0x7F4F => {
                self.start_pc = value;
                if self.halted() && !self.fault_lock() {
                    self.pb = self.start_page;
                    self.pc = self.start_pc;
                    self.set_halted(false);
                    self.exec_wait = 0;
                    self.set_waiting_ext(false);
                    self.change_page();
                }
            }
            0x7F50 => {
                self.ram_wait = value & 7;
                self.rom_wait = (value >> 4) & 7;
            }
            0x7F51 => {
                let disable = value & 1 != 0;
                self.set_ctrl(CTRL_IRQ_DISABLE, disable);
                if disable {
                    self.set_ctrl(CTRL_IRQ_LATCH, false);
                    self.set_ctrl(CTRL_IRQ_LINE, false);
                }
            }
            0x7F52 => self.set_ctrl(CTRL_SINGLE_ROM, value & 1 != 0),
            0x7F53 => {
                self.set_halted(true);
                self.set_ctrl(CTRL_FAULT_LOCK, false);
                self.exec_wait = 0;
                self.set_waiting_ext(false);
            }
            0x7F55 => {
                self.set_ctrl(CTRL_SUSPENDED, true);
                self.suspend_cycles = 0;
            }
            0x7F56..=0x7F5C => {
                self.set_ctrl(CTRL_SUSPENDED, true);
                self.suspend_cycles = (reg - 0x7F55) * 32;
            }
            0x7F5D => {
                self.set_ctrl(CTRL_SUSPENDED, false);
                self.suspend_cycles = 0;
            }
            0x7F5E => self.set_ctrl(CTRL_IRQ_LATCH, false),
            0x7F60..=0x7F7F => self.vectors[usize::from(reg - 0x7F60)] = value,
            0x7F80..=0x7FAF => {
                let rel = usize::from(reg - 0x7F80);
                set_lane_24(&mut self.r[rel / 3], rel % 3, value);
            }
            0x7FC0..=0x7FEF => {
                let rel = usize::from(reg - 0x7FC0);
                set_lane_24(&mut self.r[rel / 3], rel % 3, value);
            }
            _ => {}
        }
    }

    /// Advance the Cx4 by one 50 ns oscillator cycle (`cx4.rs` note 6).
    ///
    /// Priority order: fault lock, suspend, active cache fill, active DMA,
    /// halted idle, instruction execution. Pending external bus waits drain
    /// across cycles even while suspended or halted.
    #[must_use]
    pub fn step_cycle(&mut self, bus: &mut impl Bus) -> CycleResult {
        let mut result = CycleResult::default();
        if self.fault_lock() {
            // Fault-locked until host writes $7F53; external waits still drain below.
        } else if self.suspended() {
            if self.suspend_cycles > 0 {
                self.suspend_cycles -= 1;
                if self.suspend_cycles == 0 {
                    self.set_ctrl(CTRL_SUSPENDED, false);
                }
            }
        } else if self.cache_filling() {
            self.step_cache_fill(bus);
        } else if self.dma_active() {
            self.step_dma(bus);
        } else if !self.halted() {
            result = self.step_execution(bus);
        }
        self.drain_ext_wait(bus);
        result
    }

    fn step_cache_fill(&mut self, bus: &mut impl Bus) {
        let page = usize::from(self.cache_flags & CF_FILL_PAGE != 0);
        if self.fill_wait == 0 && self.fill_index < 512 {
            let addr = self.fill_tag.wrapping_add(u32::from(self.fill_index)) & MASK_24;
            let byte = bus.read_bus(addr);
            let cost = self.byte_wait(bus.classify_bus(addr));
            let cache_off = page * CACHE_PAGE_BYTES + usize::from(self.fill_index);
            bus.write_cache(cache_off, byte);
            self.fill_index += 1;
            self.fill_wait = cost.saturating_sub(1);
        } else if self.fill_wait > 0 {
            self.fill_wait -= 1;
        }
        if self.fill_index >= 512 && self.fill_wait == 0 {
            self.cache_tag[page] = self.fill_tag;
            self.set_cache_valid(page, true);
            self.cache_flags &= !CF_FILLING;
        }
    }

    fn step_dma(&mut self, bus: &mut impl Bus) {
        if self.dma_phase == DMA_START_BYTE {
            if self.dma_len == 0 {
                self.dma_phase = DMA_IDLE;
                return;
            }
            let src_kind = bus.classify_bus(self.dma_src);
            let dst_kind = bus.classify_bus(self.dma_dst);
            if src_kind == BusKind::Unmapped
                || dst_kind == BusKind::Unmapped
                || dst_kind == BusKind::Rom
                || src_kind == dst_kind
            {
                self.dma_phase = DMA_IDLE;
                self.set_ctrl(CTRL_FAULT_LOCK, true);
                self.set_halted(true);
                return;
            }
            self.dma_wait = self.byte_wait(src_kind);
            self.dma_dst_cost = self.byte_wait(dst_kind);
            self.dma_phase = DMA_SOURCE_WAIT;
        }

        if self.dma_phase == DMA_SOURCE_WAIT {
            self.dma_wait = self.dma_wait.saturating_sub(1);
            if self.dma_wait == 0 {
                self.dma_byte = bus.read_bus(self.dma_src);
                self.dma_src = self.dma_src.wrapping_add(1) & MASK_24;
                self.dma_wait = self.dma_dst_cost;
                self.dma_phase = DMA_DEST_WAIT;
            }
            return;
        }

        if self.dma_phase == DMA_DEST_WAIT {
            self.dma_wait = self.dma_wait.saturating_sub(1);
            if self.dma_wait == 0 {
                bus.write_bus(self.dma_dst, self.dma_byte);
                self.dma_dst = self.dma_dst.wrapping_add(1) & MASK_24;
                self.dma_len = self.dma_len.saturating_sub(1);
                self.dma_phase = if self.dma_len == 0 {
                    DMA_IDLE
                } else {
                    DMA_START_BYTE
                };
            }
        }
    }

    fn drain_ext_wait(&mut self, bus: &mut impl Bus) {
        if self.ext_state == EXT_IDLE {
            return;
        }
        if self.ext_wait > 0 {
            self.ext_wait -= 1;
        }
        if self.ext_wait == 0 {
            if self.ext_state == EXT_WRITE {
                bus.write_bus(self.ext_addr, self.mdr.to_le_bytes()[0]);
            } else {
                self.mdr = u32::from(bus.read_bus(self.ext_addr));
            }
            self.ext_state = EXT_IDLE;
        }
    }

    fn step_execution(&mut self, bus: &mut impl Bus) -> CycleResult {
        if self.waiting_ext() {
            if self.ext_state == EXT_IDLE {
                self.set_waiting_ext(false);
                return CycleResult {
                    retired_pc: Some(self.active_pc),
                };
            }
            return CycleResult::default();
        }
        if self.exec_wait > 0 {
            self.exec_wait -= 1;
            return CycleResult {
                retired_pc: (self.exec_wait == 0).then_some(self.active_pc),
            };
        }

        let fetched_pc = self.logical_pc();
        let word = self.fetch_word(bus);
        self.advance_pc_with_wrap();

        if word & 0xFC00 == 0x1C00 {
            // WAIT drains any pending external transfer before its base cycle.
            if self.ext_state != EXT_IDLE {
                self.active_pc = fetched_pc;
                self.set_waiting_ext(true);
                return CycleResult::default();
            }
            return CycleResult {
                retired_pc: Some(fetched_pc),
            };
        }

        let extra_cycles = self.execute_word(bus, word);
        if extra_cycles == 0 {
            CycleResult {
                retired_pc: Some(fetched_pc),
            }
        } else {
            self.active_pc = fetched_pc;
            self.exec_wait = extra_cycles;
            CycleResult::default()
        }
    }

    fn fetch_word(&self, bus: &impl ReadBus) -> u16 {
        let page = usize::from(self.cache_page());
        let off = page * CACHE_PAGE_BYTES + usize::from(self.pc) * 2;
        u16::from_le_bytes([bus.read_cache(off), bus.read_cache(off + 1)])
    }

    fn advance_pc_with_wrap(&mut self) {
        let wrapped = self.pc == 0xFF;
        self.pc = self.pc.wrapping_add(1);
        if !wrapped {
            return;
        }
        if !self.cache_page() && !self.page_locked(1) {
            self.set_cache_page(true);
            self.pb = self.p;
            self.change_page();
        } else {
            self.set_halted(true);
        }
    }

    fn change_page(&mut self) {
        let target_tag = self.page_tag(self.pb);
        let cur = usize::from(self.cache_page());
        let other = cur ^ 1;
        if self.cache_valid(cur) && self.cache_tag[cur] == target_tag {
            return;
        }
        if self.cache_valid(other) && self.cache_tag[other] == target_tag {
            self.set_cache_page(other != 0);
            return;
        }
        if !self.page_locked(other) {
            self.set_cache_page(other != 0);
            self.start_cache_fill(other, target_tag);
        } else if !self.page_locked(cur) {
            self.start_cache_fill(cur, target_tag);
        } else {
            self.set_halted(true);
        }
    }

    fn start_cache_fill(&mut self, page: usize, tag: u32) {
        self.fill_tag = tag & MASK_24;
        self.fill_index = 0;
        self.fill_wait = 0;
        if page != 0 {
            self.cache_flags |= CF_FILL_PAGE | CF_FILLING;
        } else {
            self.cache_flags = (self.cache_flags & !CF_FILL_PAGE) | CF_FILLING;
        }
    }

    fn execute_word(&mut self, bus: &mut impl Bus, word: u16) -> u8 {
        let family = word & 0xFC00;
        let [imm8, hi] = word.to_le_bytes();
        let sub = hi & 0x03;
        let reg = imm8 & 0x7F;
        match family {
            0x0800..=0x3C00 => self.exec_control(family, sub, imm8),
            0x4000 => {
                self.bus_addr = self.bus_addr.wrapping_add(1) & MASK_24;
                0
            }
            0x4800..=0x5800 => {
                self.exec_cmp_sext(family, sub, imm8, reg);
                0
            }
            0x6000..=0x7C00 => {
                self.exec_load_read(bus, word, family, sub, imm8, reg);
                0
            }
            0x8000..=0xDC00 => {
                self.exec_alu_shift(family, sub, imm8, reg);
                0
            }
            0xE000..=0xFC00 => {
                self.exec_store_misc(bus, family, sub, imm8, reg);
                0
            }
            _ => 0,
        }
    }

    fn exec_control(&mut self, family: u16, sub: u8, imm8: u8) -> u8 {
        let flags = Flags::from_bits(self.flags);
        match family {
            0x0800 => self.do_jump(sub, imm8),
            0x0C00 => {
                if flags.zero() {
                    self.do_jump(sub, imm8)
                } else {
                    0
                }
            }
            0x1000 => {
                if flags.carry() {
                    self.do_jump(sub, imm8)
                } else {
                    0
                }
            }
            0x1400 => {
                if flags.negative() {
                    self.do_jump(sub, imm8)
                } else {
                    0
                }
            }
            0x1800 => {
                if flags.overflow() {
                    self.do_jump(sub, imm8)
                } else {
                    0
                }
            }
            0x2400 => {
                let expected = imm8 & 1 != 0;
                if flags.by_skip_subform(sub) == expected {
                    self.advance_pc_with_wrap();
                    1
                } else {
                    0
                }
            }
            0x2800 => self.do_call(sub, imm8),
            0x2C00 => {
                if flags.zero() {
                    self.do_call(sub, imm8)
                } else {
                    0
                }
            }
            0x3000 => {
                if flags.carry() {
                    self.do_call(sub, imm8)
                } else {
                    0
                }
            }
            0x3400 => {
                if flags.negative() {
                    self.do_call(sub, imm8)
                } else {
                    0
                }
            }
            0x3800 => {
                if flags.overflow() {
                    self.do_call(sub, imm8)
                } else {
                    0
                }
            }
            0x3C00 => {
                self.sp = self.sp.wrapping_sub(1) & 7;
                let slot = usize::from(self.sp);
                self.pb = self.stack_pb[slot];
                self.pc = self.stack_pc[slot];
                self.change_page();
                2
            }
            _ => 0,
        }
    }

    fn do_jump(&mut self, sub: u8, target: u8) -> u8 {
        self.pc = target;
        if sub != 0 {
            self.pb = self.p;
            self.change_page();
        }
        2
    }

    fn do_call(&mut self, sub: u8, target: u8) -> u8 {
        let slot = usize::from(self.sp & 7);
        self.stack_pb[slot] = self.pb;
        self.stack_pc[slot] = self.pc;
        self.sp = (self.sp + 1) & 7;
        self.do_jump(sub, target)
    }

    fn exec_cmp_sext(&mut self, family: u16, sub: u8, imm8: u8, reg: u8) {
        let mut flags = Flags::from_bits(self.flags);
        match family {
            0x4800 | 0x4C00 => {
                let rhs = preshift_a(self.a, sub);
                let lhs = self.operand(family == 0x4C00, imm8, reg);
                let _ = alu::sub(lhs, rhs, &mut flags);
            }
            0x5000 | 0x5400 => {
                let lhs = preshift_a(self.a, sub);
                let rhs = self.operand(family == 0x5400, imm8, reg);
                let _ = alu::sub(lhs, rhs, &mut flags);
            }
            0x5800 => match sub {
                1 => {
                    self.a = sign_extend_byte(self.a);
                    flags.set_zn(self.a);
                }
                2 => {
                    self.a = sign_extend_word(self.a);
                    flags.set_zn(self.a);
                }
                _ => {}
            },
            _ => {}
        }
        self.flags = flags.bits();
    }

    fn exec_load_read(
        &mut self,
        bus: &impl ReadBus,
        word: u16,
        family: u16,
        sub: u8,
        imm8: u8,
        reg: u8,
    ) {
        match family {
            0x6000 | 0x6400 => {
                let val = self.operand(family == 0x6400, imm8, reg);
                match sub {
                    0 => self.a = val & MASK_24,
                    1 => self.mdr = val & MASK_24,
                    2 => self.bus_addr = val & MASK_24,
                    _ => {
                        let [lo, hi, ..] = val.to_le_bytes();
                        self.p = u16::from_le_bytes([lo, hi & 0x7F]);
                    }
                }
            }
            0x6800 | 0x6C00 => {
                if sub < 3 {
                    let raw = if family == 0x6800 {
                        self.a
                    } else {
                        self.ram_dp.wrapping_add(u32::from(imm8))
                    };
                    let byte = bus.read_ram(fold_internal_ram(raw));
                    set_lane_24(&mut self.ram_latch, usize::from(sub), byte);
                }
            }
            0x7000 => {
                let [lo, hi, ..] = self.a.to_le_bytes();
                let index = u16::from_le_bytes([lo, hi & 0x03]);
                self.rom_latch = bus.read_data_rom(index) & MASK_24;
            }
            0x7400 => {
                self.rom_latch = bus.read_data_rom(word & 0x03FF) & MASK_24;
            }
            0x7C00 => match sub {
                0 => set_lane_16(&mut self.p, 0, imm8),
                1 => set_lane_16(&mut self.p, 1, imm8 & 0x7F),
                _ => {}
            },
            _ => {}
        }
    }

    fn exec_alu_shift(&mut self, family: u16, sub: u8, imm8: u8, reg: u8) {
        let is_imm = family & 0x0400 != 0;
        let op = self.operand(is_imm, imm8, reg);
        let mut flags = Flags::from_bits(self.flags);
        match family & 0xF800 {
            0x8000 => {
                self.a = add(preshift_a(self.a, sub), op, &mut flags);
            }
            0x8800 => {
                self.a = alu::sub(op, preshift_a(self.a, sub), &mut flags);
            }
            0x9000 => {
                self.a = alu::sub(preshift_a(self.a, sub), op, &mut flags);
            }
            0x9800 => {
                let (hi, lo) = multiply_signed_24(self.a, op);
                self.mul_hi = hi;
                self.mul_lo = lo;
                return;
            }
            0xA000 => {
                self.a = (!(preshift_a(self.a, sub) ^ op)) & MASK_24;
                flags.set_zn(self.a);
            }
            0xA800 => {
                self.a = (preshift_a(self.a, sub) ^ op) & MASK_24;
                flags.set_zn(self.a);
            }
            0xB000 => {
                self.a = (preshift_a(self.a, sub) & op) & MASK_24;
                flags.set_zn(self.a);
            }
            0xB800 => {
                self.a = (preshift_a(self.a, sub) | op) & MASK_24;
                flags.set_zn(self.a);
            }
            0xC000 => self.a = shift_right_logical(self.a, op, &mut flags),
            0xC800 => self.a = shift_right_arith(self.a, op, &mut flags),
            0xD000 => self.a = rotate_right(self.a, op, &mut flags),
            0xD800 => self.a = shift_left_logical(self.a, op, &mut flags),
            _ => return,
        }
        self.flags = flags.bits();
    }

    fn exec_store_misc(&mut self, bus: &mut impl Bus, family: u16, sub: u8, imm8: u8, reg: u8) {
        match family {
            0xE000 => match sub {
                0 => self.write_selector(reg, self.a),
                1 => self.write_selector(reg, self.mdr),
                _ => {}
            },
            0xE800 | 0xEC00 => {
                if sub < 3 {
                    let raw = if family == 0xE800 {
                        self.a
                    } else {
                        self.ram_dp.wrapping_add(u32::from(imm8))
                    };
                    let byte = self.ram_latch.to_le_bytes()[usize::from(sub)];
                    bus.write_ram(fold_internal_ram(raw), byte);
                }
            }
            0xF000 => {
                let idx = usize::from(imm8 & 0x0F);
                core::mem::swap(&mut self.a, &mut self.r[idx]);
            }
            0xFC00 => {
                self.set_halted(true);
                if !self.irq_disable() {
                    self.set_ctrl(CTRL_IRQ_LATCH, true);
                    self.set_ctrl(CTRL_IRQ_LINE, true);
                }
            }
            _ => {}
        }
    }

    fn operand(&mut self, is_imm: bool, imm8: u8, reg: u8) -> u32 {
        if is_imm {
            u32::from(imm8)
        } else {
            self.read_selector(reg)
        }
    }

    fn read_selector(&mut self, sel: u8) -> u32 {
        match sel & 0x7F {
            0x00 => self.a,
            0x01 => self.mul_hi,
            0x02 => self.mul_lo,
            0x03 => self.mdr,
            0x08 => self.rom_latch,
            0x0C => self.ram_latch,
            0x13 => self.bus_addr,
            0x1C => self.ram_dp,
            0x20 => u32::from(self.pc),
            0x28 => u32::from(self.p),
            0x2E => {
                self.start_ext_transfer(false, self.rom_wait);
                0
            }
            0x2F => {
                self.start_ext_transfer(false, self.ram_wait);
                0
            }
            s @ 0x50..=0x5F => CONSTANTS[usize::from(s - 0x50)],
            s @ 0x60..=0x7F => self.r[usize::from(s & 0x0F)],
            _ => 0,
        }
    }

    fn write_selector(&mut self, sel: u8, value: u32) {
        let masked = value & MASK_24;
        match sel & 0x7F {
            0x01 => self.mul_hi = masked,
            0x02 => self.mul_lo = masked,
            0x03 => self.mdr = masked,
            0x08 => self.rom_latch = masked,
            0x0C => self.ram_latch = masked,
            0x13 => self.bus_addr = masked,
            0x1C => self.ram_dp = masked,
            0x20 => self.pc = masked.to_le_bytes()[0],
            0x28 => {
                let [lo, hi, ..] = masked.to_le_bytes();
                self.p = u16::from_le_bytes([lo, hi & 0x7F]);
            }
            0x2E => self.start_ext_transfer(true, self.rom_wait),
            0x2F => self.start_ext_transfer(true, self.ram_wait),
            s @ 0x60..=0x7F => self.r[usize::from(s & 0x0F)] = masked,
            _ => {}
        }
    }

    const fn start_ext_transfer(&mut self, write: bool, wait: u8) {
        self.ext_addr = self.bus_addr & MASK_24;
        self.ext_wait = wait & 7;
        self.ext_state = if write { EXT_WRITE } else { EXT_READ };
    }

    const fn byte_wait(&self, kind: BusKind) -> u8 {
        match kind {
            BusKind::Rom => 1 + (self.rom_wait & 7),
            BusKind::SaveRam => 1 + (self.ram_wait & 7),
            BusKind::InternalRam | BusKind::Unmapped => 1,
        }
    }

    const fn irq_disable(&self) -> bool {
        self.control & CTRL_IRQ_DISABLE != 0
    }

    const fn single_rom(&self) -> bool {
        self.control & CTRL_SINGLE_ROM != 0
    }

    const fn waiting_ext(&self) -> bool {
        self.control & CTRL_WAITING_EXT != 0
    }

    const fn set_halted(&mut self, v: bool) {
        self.set_ctrl(CTRL_HALTED, v);
    }

    const fn set_waiting_ext(&mut self, v: bool) {
        self.set_ctrl(CTRL_WAITING_EXT, v);
    }

    const fn set_ctrl(&mut self, bit: u8, v: bool) {
        if v {
            self.control |= bit;
        } else {
            self.control &= !bit;
        }
    }

    const fn set_cache_page(&mut self, page1: bool) {
        if page1 {
            self.cache_flags |= CF_PAGE;
        } else {
            self.cache_flags &= !CF_PAGE;
        }
    }

    const fn set_cache_valid(&mut self, page: usize, valid: bool) {
        let mask = if page == 0 { CF_VALID0 } else { CF_VALID1 };
        if valid {
            self.cache_flags |= mask;
        } else {
            self.cache_flags &= !mask;
        }
    }

    const fn set_page_lock(&mut self, page: usize, locked: bool) {
        let mask = if page == 0 { CF_LOCK0 } else { CF_LOCK1 };
        if locked {
            self.cache_flags |= mask;
        } else {
            self.cache_flags &= !mask;
        }
    }
}

const fn set_lane_24(target: &mut u32, lane: usize, value: u8) {
    let mut bytes = target.to_le_bytes();
    if lane < 3 {
        bytes[lane] = value;
    }
    bytes[3] = 0;
    *target = u32::from_le_bytes(bytes);
}

const fn set_lane_16(target: &mut u16, lane: usize, value: u8) {
    let mut bytes = target.to_le_bytes();
    if lane < 2 {
        bytes[lane] = value;
    }
    *target = u16::from_le_bytes(bytes);
}
