// SPDX-License-Identifier: MPL-2.0
//! Super FX execution engine. The hardware contract and provenance live in
//! `top-core/src/snes/chips/superfx.rs`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod instruction;
mod pixel;

pub use instruction::disassemble;
use top_state::pod_struct;

const Z: u16 = 0x02;
const CY: u16 = 0x04;
const S: u16 = 0x08;
const OV: u16 = 0x10;
const GO: u16 = 0x20;
const R: u16 = 0x40;
const ALT1: u16 = 0x100;
const ALT2: u16 = 0x200;
const B: u16 = 0x1000;
const IRQ: u16 = 0x8000;
const RON: u8 = 0x10;
const RAN: u8 = 0x08;

const START: u8 = 0;
const FETCH: u8 = 1;
const EXECUTE: u8 = 2;
const MULTIPLY: u8 = 3;
const STORE_HIGH: u8 = 4;
const PIXEL: u8 = 5;

/// Side-effect-free physical reads supplied by the cartridge board.
pub trait ReadBus {
    fn program_byte(&self, address: u32) -> u8;
    fn ram_byte(&self, offset: u32) -> u8;
    fn cache_byte(&self, offset: u16) -> u8;
}

/// Cartridge write strobes. RAM offsets include the bank bit and are folded
/// by the board to its installed extent.
pub trait Bus: ReadBus {
    fn write_ram(&mut self, offset: u32, value: u8);
    fn write_cache(&mut self, offset: u16, value: u8);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sliver {
    x: u8,
    y: u8,
    valid: u8,
    colors: [u8; 8],
}

pod_struct!(Sliver {
    1 => x: u8, 2 => y: u8, 3 => valid: u8, 4 => colors: [u8; 8],
});

/// Resumable chip state at the next master edge. Both memory blocks are
/// supplied separately by the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GsuScalars {
    r: [u16; 16],
    sfr: u16,
    sreg: u8,
    dreg: u8,
    pbr: u8,
    rombr: u8,
    rambr: u8,
    cbr: u16,
    valid_lines: u32,
    scbr: u8,
    scmr: u8,
    cfgr: u8,
    clsr: u8,
    bramr: u8,
    color: u8,
    por: u8,
    host_latch: u8,
    pipeline: u8,
    pipeline_pc: Option<u32>,
    rom_value: u8,
    rom_left: u8,
    ram_addr: u16,
    write_addr: u32,
    write_value: u8,
    write_left: u8,
    primary: Sliver,
    secondary: Sliver,
    phase: u8,
    clocks: u8,
    fill_byte: u8,
    opcode: u8,
    args: [u8; 2],
    arg_index: u8,
    store_high: u8,
    pixel_stage: u8,
    pixel_plane: u8,
    pixel_value: u8,
    pixel_mode: u8,
    pixel_read: bool,
    retired: u64,
    opcode_pc: Option<u32>,
    operand_pc: u32,
    pixel_old: u8,
}

pod_struct!(GsuScalars {
    1 => r: [u16; 16], 2 => sfr: u16, 3 => sreg: u8, 4 => dreg: u8,
    5 => pbr: u8, 6 => rombr: u8, 7 => rambr: u8, 8 => cbr: u16,
    9 => valid_lines: u32, 10 => scbr: u8, 11 => scmr: u8, 12 => cfgr: u8,
    13 => clsr: u8, 14 => bramr: u8, 15 => color: u8, 16 => por: u8,
    17 => host_latch: u8, 18 => pipeline: u8, 19 => pipeline_pc: Option<u32>,
    20 => rom_value: u8, 21 => rom_left: u8, 22 => ram_addr: u16,
    23 => write_addr: u32, 24 => write_value: u8, 25 => write_left: u8,
    26 => primary: Sliver, 27 => secondary: Sliver, 28 => phase: u8,
    29 => clocks: u8, 30 => fill_byte: u8, 31 => opcode: u8, 32 => args: [u8; 2],
    33 => arg_index: u8, 34 => store_high: u8, 35 => pixel_stage: u8,
    36 => pixel_plane: u8, 37 => pixel_value: u8, 38 => pixel_mode: u8,
    39 => pixel_read: bool, 40 => retired: u64,
    41 => opcode_pc: Option<u32>, 42 => operand_pc: u32, 43 => pixel_old: u8,
});

impl Default for GsuScalars {
    fn default() -> Self {
        Self {
            r: [0; 16],
            sfr: 0,
            sreg: 0,
            dreg: 0,
            pbr: 0,
            rombr: 0,
            rambr: 0,
            cbr: 0,
            valid_lines: 0,
            scbr: 0,
            scmr: 0,
            cfgr: 0,
            clsr: 0,
            bramr: 0,
            color: 0,
            por: 0,
            host_latch: 0,
            pipeline: 1,
            pipeline_pc: None,
            rom_value: 0,
            rom_left: 0,
            ram_addr: 0,
            write_addr: 0,
            write_value: 0,
            write_left: 0,
            primary: Sliver::default(),
            secondary: Sliver::default(),
            phase: START,
            clocks: 0,
            fill_byte: 0,
            opcode: 0,
            args: [0; 2],
            arg_index: 0,
            store_high: 0,
            pixel_stage: 0,
            pixel_plane: 0,
            pixel_value: 0,
            pixel_mode: 0,
            pixel_read: false,
            retired: 0,
            opcode_pc: None,
            operand_pc: 0,
            pixel_old: 0,
        }
    }
}

impl GsuScalars {
    /// Validate bounded microstate and relationships needed for continuation.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.sfr & !(Z | CY | S | OV | GO | R | ALT1 | ALT2 | B | IRQ) == 0
            && (!self.flag(B) || self.sreg == self.dreg)
            && self.sreg < 16
            && self.dreg < 16
            && self.pbr < 128
            && self.rombr < 128
            && self.rambr < 2
            && self.cbr.trailing_zeros() >= 4
            && self.scmr < 64
            && self.cfgr & !0xa0 == 0
            && self.clsr < 2
            && self.bramr < 2
            && self.por < 32
            && self.rom_left <= 6
            && self.flag(R) == (self.rom_left != 0)
            && self.write_left <= 6
            && self.write_addr < 0x2_0000
            && self.primary.x.trailing_zeros() >= 3
            && self.secondary.x.trailing_zeros() >= 3
            && self.primary.valid != u8::MAX
            && self.pipeline_pc.is_none_or(|pc| pc < 0x80_0000)
            && self.opcode_pc.is_none_or(|pc| pc < 0x80_0000)
            && self.operand_pc < 0x80_0000
            && self.arg_index <= instruction::operands(self.opcode)
            && self.pixel_mode < 16
            && self.pixel_stage <= 2
            && self.pixel_plane < 8
            && (self.running() || self.phase == START)
            && self.valid_phase()
    }

    fn valid_phase(&self) -> bool {
        let fetched = self.arg_index == instruction::operands(self.opcode)
            && self.pipeline_pc == Some(address(self.pbr, self.r[15]))
            && self.fill_byte == 0;
        match self.phase {
            START => self.clocks == 0 && self.fill_byte == 0,
            FETCH => {
                self.clocks < self.external_clocks()
                    && self.fill_byte < 16
                    && (self.fill_byte == 0 || self.r[15].wrapping_sub(self.cbr) < 512)
            }
            EXECUTE => fetched && self.clocks == 0,
            MULTIPLY => {
                fetched
                    && matches!(self.opcode, 0x80..=0x8f | 0x9f)
                    && (1..=self.multiply_clocks()).contains(&self.clocks)
            }
            STORE_HIGH => {
                fetched
                    && self.clocks == 0
                    && self.write_left != 0
                    && self.write_addr == self.ram_offset(self.ram_addr)
                    && matches!(self.opcode, 0x30..=0x3b | 0x90 | 0xa0..=0xaf | 0xf0..=0xff)
            }
            PIXEL => {
                fetched
                    && self.opcode == 0x4c
                    && self.clocks < 2 * self.external_clocks()
                    && self.pixel_plane < Self::bpp(self.pixel_mode)
                    && self.pixel_read == self.flag(ALT1)
                    && (self.pixel_read || self.pixel_stage == 0)
            }
            _ => false,
        }
    }

    /// Check the revision-specific multiplier control bit for this continuation.
    #[must_use]
    pub fn valid_for(&self, fast_multiplier: bool) -> bool {
        self.valid() && (fast_multiplier || self.cfgr & 0x20 == 0)
    }

    #[must_use]
    pub const fn registers(&self) -> [u16; 16] {
        self.r
    }

    #[must_use]
    pub const fn status(&self) -> u16 {
        self.sfr
    }

    #[must_use]
    pub const fn running(&self) -> bool {
        self.flag(GO)
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.flag(IRQ)
    }

    #[must_use]
    pub const fn rom_conflict(&self) -> bool {
        self.running() && self.scmr & RON != 0
    }

    #[must_use]
    pub const fn ram_conflict(&self) -> bool {
        self.running() && self.scmr & RAN != 0
    }

    #[must_use]
    pub const fn retired(&self) -> u64 {
        self.retired
    }

    /// The logical address of the prefetched instruction, including delay slots.
    #[must_use]
    pub const fn pc(&self) -> u32 {
        let pc = if self.phase == START {
            self.pipeline_pc
        } else {
            self.opcode_pc
        };
        match pc {
            Some(pc) => pc,
            None => address(self.pbr, self.r[15]),
        }
    }

    /// A breakable instruction boundary. The synthetic startup NOP has no
    /// program address and does not report a boundary.
    #[must_use]
    pub fn pending_pc(&self) -> Option<u32> {
        (self.running() && self.phase == START && self.fetch_available(1))
            .then_some(self.pipeline_pc)
            .flatten()
    }

    /// Peek the instruction stream with cache overlays and live delay-slot
    /// operands. Prefix flags come from the live chip at its current PC.
    ///
    /// # Panics
    /// The bus must expose all 512 instruction cache bytes.
    #[must_use]
    pub fn instruction_byte(&self, bus: &impl ReadBus, pc: u32, index: u16) -> u8 {
        if self.phase != START && self.opcode_pc == Some(pc) {
            if index == 0 {
                return self.opcode;
            }
            if let Some(&arg) = self
                .args
                .get(..usize::from(self.arg_index))
                .and_then(|args| args.get(usize::from(index - 1)))
            {
                return arg;
            }
            let [lo, hi, bank, _] = self.operand_pc.to_le_bytes();
            return self.logical_byte(
                bus,
                address(bank, u16::from_le_bytes([lo, hi]).wrapping_add(index - 1)),
            );
        }
        if self.phase == START && self.pipeline_pc == Some(pc) {
            if index == 0 {
                return self.pipeline;
            }
            return self.logical_byte(bus, address(self.pbr, self.r[15].wrapping_add(index - 1)));
        }
        let [lo, hi, bank, _] = pc.to_le_bytes();
        self.logical_byte(
            bus,
            address(bank, u16::from_le_bytes([lo, hi]).wrapping_add(index)),
        )
    }

    /// Read the logical program space through any valid instruction cache line.
    ///
    /// # Panics
    /// The bus must expose all 512 instruction cache bytes.
    #[inline]
    #[must_use]
    pub fn logical_byte(&self, bus: &impl ReadBus, pc: u32) -> u8 {
        let [lo, hi, bank, _] = pc.to_le_bytes();
        let delta = u16::from_le_bytes([lo, hi]).wrapping_sub(self.cbr);
        if bank == self.pbr && delta < 512 && self.valid_lines & (1 << (delta >> 4)) != 0 {
            bus.cache_byte(delta)
        } else {
            bus.program_byte(pc)
        }
    }

    /// Inspect a selected host register without acknowledging IRQ.
    ///
    /// # Panics
    /// The bus must expose all 512 instruction cache bytes.
    #[must_use]
    pub fn peek_host(&self, bus: &impl ReadBus, reg: u16, version: u8) -> u8 {
        if self.running() && !matches!(reg, 0x3030 | 0x3031 | 0x303b) {
            return 0;
        }
        match reg {
            0x3000..=0x301f => {
                self.r[usize::from((reg - 0x3000) / 2)].to_le_bytes()[usize::from(reg & 1)]
            }
            0x3030 | 0x3031 => self.sfr.to_le_bytes()[usize::from(reg & 1)],
            0x3034 => self.pbr,
            0x3036 => self.rombr,
            0x303b => version,
            0x303c => self.rambr,
            0x303e | 0x303f => self.cbr.to_le_bytes()[usize::from(reg & 1)],
            0x3100..=0x32ff => bus.cache_byte(self.host_cache_offset(reg)),
            _ => 0,
        }
    }

    pub fn ack_irq(&mut self) {
        self.sfr &= !IRQ;
    }

    /// Apply a host MMIO write after board decode.
    pub fn write_host(&mut self, bus: &mut impl Bus, reg: u16, data: u8, fast_multiplier: bool) {
        if self.running() && !matches!(reg, 0x3030 | 0x303a) {
            return;
        }
        match reg {
            0x3000..=0x301f if reg & 1 == 0 => self.host_latch = data,
            0x3000..=0x301f => {
                let index = u8::try_from((reg - 0x3000) / 2).unwrap_or_default();
                self.write_reg(index, u16::from_le_bytes([self.host_latch, data]));
                if index == 15 {
                    self.sfr |= GO;
                }
            }
            0x3030 => {
                if self.running() && u16::from(data) & GO == 0 {
                    self.cbr = 0;
                    self.valid_lines = 0;
                    self.phase = START;
                    self.clocks = 0;
                    self.fill_byte = 0;
                }
                self.sfr = (self.sfr & !(GO | OV | S | CY | Z))
                    | (u16::from(data) & (GO | OV | S | CY | Z));
            }
            0x3033 => self.bramr = data & 1,
            0x3034 => {
                self.pbr = data & 0x7f;
                self.valid_lines = 0;
            }
            0x3037 => self.cfgr = data & if fast_multiplier { 0xa0 } else { 0x80 },
            0x3038 => self.scbr = data,
            0x3039 => self.clsr = data & 1,
            0x303a => self.scmr = data & 0x3f,
            0x3100..=0x32ff => {
                let index = self.host_cache_offset(reg);
                bus.write_cache(index, data);
                if index & 15 == 15 {
                    self.valid_lines |= 1 << (index >> 4);
                }
            }
            _ => {}
        }
    }

    const fn host_cache_offset(&self, reg: u16) -> u16 {
        self.cbr.wrapping_add(reg - 0x3100) & 511
    }

    const fn flag(&self, flag: u16) -> bool {
        self.sfr & flag != 0
    }

    fn set(&mut self, flag: u16, value: bool) {
        if value {
            self.sfr |= flag;
        } else {
            self.sfr &= !flag;
        }
    }

    const fn external_clocks(&self) -> u8 {
        6 - self.clsr
    }

    fn write_reg(&mut self, index: u8, value: u16) {
        self.r[usize::from(index)] = value;
        if index == 14 {
            self.rom_left = self.external_clocks();
            self.sfr |= R;
        }
    }

    #[inline]
    fn tick_buffers(&mut self, bus: &mut impl Bus) {
        if self.rom_left != 0 && self.scmr & RON != 0 {
            self.rom_left -= 1;
            if self.rom_left == 0 {
                self.rom_value = bus.program_byte(address(self.rombr, self.r[14]));
                self.sfr &= !R;
            }
        }
        if self.write_left != 0 && self.scmr & RAN != 0 {
            self.write_left -= 1;
            if self.write_left == 0 {
                bus.write_ram(self.write_addr, self.write_value);
            }
        }
    }

    #[inline]
    fn fetch_available(&self, buffer_allowance: u8) -> bool {
        let delta = self.r[15].wrapping_sub(self.cbr);
        if delta < 512 && self.valid_lines & (1 << (delta >> 4)) != 0 {
            return true;
        }
        if self.pbr <= 0x5f {
            self.scmr & RON != 0 && self.rom_left <= buffer_allowance
        } else {
            self.scmr & RAN != 0 && self.write_left <= buffer_allowance
        }
    }

    /// Advance `count` master edges, returning immediately when the chip is
    /// stopped with no pending asynchronous ROM or RAM buffer transfers.
    ///
    /// # Panics
    /// Decoded scalars must pass validation before they can be stepped.
    #[inline]
    pub fn tick_n(&mut self, bus: &mut impl Bus, count: u64) {
        if count == 0 || (!self.running() && self.rom_left == 0 && self.write_left == 0) {
            return;
        }
        for _ in 0..count {
            self.tick(bus);
        }
    }

    /// Advance one master edge, including asynchronous buffers even while
    /// instruction dispatch is stopped. All bus effects occur on this edge.
    ///
    /// # Panics
    /// Decoded scalars must pass validation before they can be stepped.
    #[inline]
    pub fn tick(&mut self, bus: &mut impl Bus) {
        self.tick_buffers(bus);
        if !self.running() {
            return;
        }
        match self.phase {
            START | FETCH => self.fetch(bus),
            EXECUTE => self.execute(bus),
            MULTIPLY => {
                self.clocks -= 1;
                if self.clocks == 0 {
                    self.multiply();
                }
            }
            STORE_HIGH => {
                if self.write_left == 0 && self.scmr & RAN != 0 {
                    self.queue_write(self.ram_addr ^ 1, self.store_high);
                    self.finish(false, false);
                }
            }
            PIXEL => self.pixel_tick(bus),
            _ => unreachable!("validated GSU phase"),
        }
    }

    fn fetch(&mut self, bus: &mut impl Bus) {
        if !self.fetch_available(0) {
            return;
        }
        if self.phase == FETCH && self.clocks > 1 {
            self.clocks -= 1;
            return;
        }
        if self.phase == START {
            self.opcode = self.pipeline;
            self.opcode_pc = self.pipeline_pc;
            self.operand_pc = address(self.pbr, self.r[15]);
            self.arg_index = 0;
            self.phase = FETCH;
        }
        let pc = address(self.pbr, self.r[15]);
        let delta = self.r[15].wrapping_sub(self.cbr);
        let cached = delta < 512;
        let miss = cached && self.valid_lines & (1 << (delta >> 4)) == 0;
        if self.clocks == 0 {
            self.clocks = if cached && !miss {
                2 - self.clsr
            } else {
                self.external_clocks()
            };
        }
        self.clocks -= 1;
        if self.clocks != 0 {
            return;
        }
        if miss {
            let line = delta & !15;
            let index = line + u16::from(self.fill_byte);
            let addr = address(self.pbr, self.cbr) + u32::from(index);
            let byte = bus.program_byte(addr);
            bus.write_cache(index, byte);
            self.fill_byte += 1;
            if self.fill_byte == 16 {
                self.valid_lines |= 1 << (delta >> 4);
                self.fill_byte = 0;
            }
            return;
        }
        self.pipeline = if cached {
            bus.cache_byte(delta)
        } else {
            bus.program_byte(pc)
        };
        let operands = instruction::operands(self.opcode);
        if self.arg_index < operands {
            self.args[usize::from(self.arg_index)] = self.pipeline;
            self.arg_index += 1;
            self.r[15] = self.r[15].wrapping_add(1);
        } else {
            self.pipeline_pc = Some(pc);
            self.phase = EXECUTE;
            self.execute(bus);
        }
    }

    fn finish(&mut self, jumped: bool, keep_prefix: bool) {
        if !jumped {
            self.r[15] = self.r[15].wrapping_add(1);
        }
        if !keep_prefix {
            self.sreg = 0;
            self.dreg = 0;
            self.sfr &= !(B | ALT1 | ALT2);
        }
        self.phase = START;
        self.retired = self.retired.wrapping_add(1);
    }

    fn queue_write(&mut self, offset: u16, value: u8) {
        self.write_addr = self.ram_offset(offset);
        self.write_value = value;
        self.write_left = self.external_clocks();
    }

    const fn ram_offset(&self, offset: u16) -> u32 {
        address(self.rambr, offset)
    }
}

const fn address(bank: u8, offset: u16) -> u32 {
    let [lo, hi] = offset.to_le_bytes();
    u32::from_le_bytes([lo, hi, bank, 0])
}

#[cfg(test)]
mod tests;
