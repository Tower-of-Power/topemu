// SPDX-License-Identifier: MPL-2.0
//! NEC `uPD7725` (`uPD77C25`) and `uPD96050` fixed-point DSP core for TopEmu.
//!
//! Implements the clean-room hardware contract specified in
//! `crates/top-core/src/snes/chips/nec_dsp.rs` for SNES DSP-1/1A/1B/2/3/4
//! (`uPD7725`) and SETA ST010/ST011 (`uPD96050`) cartridges.
//!
//! - Zero `unsafe`, zero floating-point arithmetic, `#![no_std]` with `alloc`
//!   used only for disassembly strings.
//! - Separate accumulator flag banks (`A` and `B`), independent 16×16 signed
//!   multiply pipeline (`2 * K * L` -> `M:N`), circular return stack (depth 4
//!   on `uPD7725`, depth 8 on `uPD96050`), and shared-phase `DR`/`SR` host
//!   parallel interface.
//! - Canonical POD savestate encoding and validation via `top-state`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod alu;
pub mod disassemble;

#[cfg(test)]
mod tests;

use top_state::{pod_enum, pod_struct};

pub use alu::multiply_product;
pub use disassemble::{disassemble, disassemble_bytes, pack_program_word, unpack_program_word};

/// Status register bit 15: Request for Master (`RQM`).
pub const SR_RQM: u16 = 0x8000;
/// Status register bit 14: User Status Flag 1 (`USF1`).
pub const SR_USF1: u16 = 0x4000;
/// Status register bit 13: User Status Flag 0 (`USF0`).
pub const SR_USF0: u16 = 0x2000;
/// Status register bit 12: Data Register Status (`DRS`, high byte pending in 16-bit mode).
pub const SR_DRS: u16 = 0x1000;
/// Status register bit 11: Parallel port DMA mode latch (`DMA`).
pub const SR_DMA: u16 = 0x0800;
/// Status register bit 10: DR width (`DRC`: `0` = 16-bit, `1` = 8-bit).
pub const SR_DRC: u16 = 0x0400;
/// Status register bit 9: Serial output width (`SOC`).
pub const SR_SOC: u16 = 0x0200;
/// Status register bit 8: Serial input width (`SIC`).
pub const SR_SIC: u16 = 0x0100;
/// Status register bit 7: External interrupt enable (`EI`).
pub const SR_EI: u16 = 0x0080;
/// Status register bits 1:0: General-purpose outputs (`P1:P0`).
pub const SR_P_MASK: u16 = 0x0003;

/// Bits preserved by DSP writes to `SR`: `RQM` (15), `DRS` (12), reserved (6:2).
const SR_PRESERVED_MASK: u16 = 0x907C;
/// Bits writable by DSP writes to `SR`: `USF1:0`, `DMA`, `DRC`, `SOC:SIC`, `EI`, `P1:0`.
const SR_WRITABLE_MASK: u16 = !SR_PRESERVED_MASK;

/// Silicon geometry variant of the NEC fixed-point DSP core.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    /// NEC `uPD7725` (`uPD77C25`): 2048×24 prog, 1024×16 data ROM, 256×16 RAM, 4-entry stack.
    #[default]
    Upd7725 = 0,
    /// NEC `uPD96050`: 16384×24 prog, 2048×16 data ROM, 2048×16 RAM, 8-entry stack.
    Upd96050 = 1,
}

pod_enum!(Variant: u8 { Upd7725 = 0, Upd96050 = 1 });

impl Variant {
    /// Program ROM capacity in 24-bit instruction words.
    #[must_use]
    pub const fn prog_words(self) -> usize {
        match self {
            Self::Upd7725 => 2048,
            Self::Upd96050 => 16_384,
        }
    }

    /// Canonical packed little-endian program ROM size in bytes (`3` bytes/word).
    #[must_use]
    pub const fn prog_bytes(self) -> usize {
        self.prog_words() * 3
    }

    /// Data ROM capacity in 16-bit words.
    #[must_use]
    pub const fn data_rom_words(self) -> usize {
        match self {
            Self::Upd7725 => 1024,
            Self::Upd96050 => 2048,
        }
    }

    /// Canonical packed little-endian data ROM size in bytes (`2` bytes/word).
    #[must_use]
    pub const fn data_rom_bytes(self) -> usize {
        self.data_rom_words() * 2
    }

    /// Data RAM capacity in 16-bit words.
    #[must_use]
    pub const fn data_ram_words(self) -> usize {
        match self {
            Self::Upd7725 => 256,
            Self::Upd96050 => 2048,
        }
    }

    /// Data RAM size in bytes (`2` bytes/word).
    #[must_use]
    pub const fn data_ram_bytes(self) -> usize {
        self.data_ram_words() * 2
    }

    /// Mask applied to `PC` when fetching from instruction ROM.
    #[must_use]
    pub const fn prog_mask(self) -> u16 {
        match self {
            Self::Upd7725 => 0x07FF,
            Self::Upd96050 => 0x3FFF,
        }
    }

    /// Bit width of `PC` (`11` for `uPD7725`, `14` for `uPD96050`).
    #[must_use]
    pub const fn pc_bits(self) -> u8 {
        match self {
            Self::Upd7725 => 11,
            Self::Upd96050 => 14,
        }
    }

    /// Mask applied to `RP` when indexing data ROM.
    #[must_use]
    pub const fn data_rom_mask(self) -> u16 {
        match self {
            Self::Upd7725 => 0x03FF,
            Self::Upd96050 => 0x07FF,
        }
    }

    /// Mask applied to `DP` when indexing data RAM.
    #[must_use]
    pub const fn data_ram_mask(self) -> u16 {
        match self {
            Self::Upd7725 => 0x00FF,
            Self::Upd96050 => 0x07FF,
        }
    }

    /// Return stack entry count (`4` for `uPD7725`, `8` for `uPD96050`).
    #[must_use]
    pub const fn stack_depth(self) -> u8 {
        match self {
            Self::Upd7725 => 4,
            Self::Upd96050 => 8,
        }
    }

    /// Bitmask for circular stack pointer indexing (`3` or `7`).
    #[must_use]
    pub const fn stack_mask(self) -> u8 {
        self.stack_depth() - 1
    }
}

/// Six-bit ALU flag bank attached to accumulator `A` or `B`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags {
    bits: u8,
}

pod_struct!(Flags { 1 => bits: u8 });

impl Flags {
    pub const C: u8 = 0x01;
    pub const Z: u8 = 0x02;
    pub const OV0: u8 = 0x04;
    pub const OV1: u8 = 0x08;
    pub const S0: u8 = 0x10;
    pub const S1: u8 = 0x20;
    pub const MASK: u8 = 0x3F;

    /// Construct a flag bank from the six individual architectural flags.
    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // Models the six independent hardware ALU flag bits.
    pub const fn from_parts(c: bool, z: bool, ov0: bool, ov1: bool, s0: bool, s1: bool) -> Self {
        let mut bits = 0u8;
        if c {
            bits |= Self::C;
        }
        if z {
            bits |= Self::Z;
        }
        if ov0 {
            bits |= Self::OV0;
        }
        if ov1 {
            bits |= Self::OV1;
        }
        if s0 {
            bits |= Self::S0;
        }
        if s1 {
            bits |= Self::S1;
        }
        Self { bits }
    }

    /// Construct from a raw bitmask, masking out undefined upper bits.
    #[must_use]
    pub const fn from_bits_masked(bits: u8) -> Self {
        Self {
            bits: bits & Self::MASK,
        }
    }

    /// Raw packed 6-bit flag representation.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.bits
    }

    /// Whether no undefined upper bits are set.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.bits & !Self::MASK == 0
    }

    #[must_use]
    pub const fn c(self) -> bool {
        self.bits & Self::C != 0
    }

    #[must_use]
    pub const fn z(self) -> bool {
        self.bits & Self::Z != 0
    }

    #[must_use]
    pub const fn ov0(self) -> bool {
        self.bits & Self::OV0 != 0
    }

    #[must_use]
    pub const fn ov1(self) -> bool {
        self.bits & Self::OV1 != 0
    }

    #[must_use]
    pub const fn s0(self) -> bool {
        self.bits & Self::S0 != 0
    }

    #[must_use]
    pub const fn s1(self) -> bool {
        self.bits & Self::S1 != 0
    }
}

/// Architectural register snapshot exposed to debuggers and fixtures.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Registers {
    pub pc: u16,
    pub a: u16,
    pub b: u16,
    pub flags_a: Flags,
    pub flags_b: Flags,
    pub tr: u16,
    pub trb: u16,
    pub k: u16,
    pub l: u16,
    pub m: u16,
    pub n: u16,
    pub dp: u16,
    pub rp: u16,
    pub dr: u16,
    pub sr: u16,
    pub si: u16,
    pub so: u16,
    pub sp: u8,
}

/// Memory interface supplied by the cartridge board while stepping one
/// instruction.
pub trait Memory {
    /// Read one 24-bit instruction word at masked word index `word_addr`.
    fn read_prog(&self, word_addr: u16) -> u32;
    /// Read one 16-bit data ROM word at masked word index `word_addr`.
    fn read_data_rom(&self, word_addr: u16) -> u16;
    /// Read one 16-bit data RAM word at masked word index `word_addr`.
    fn read_ram(&self, word_addr: u16) -> u16;
    /// Write one 16-bit data RAM word at masked word index `word_addr`.
    fn write_ram(&mut self, word_addr: u16, value: u16);
}

/// Canonical POD execution state of a `uPD7725` or `uPD96050` core.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Core {
    pub pc: u16,
    pub a: u16,
    pub b: u16,
    pub flags_a: Flags,
    pub flags_b: Flags,
    pub tr: u16,
    pub trb: u16,
    pub k: u16,
    pub l: u16,
    pub m: u16,
    pub n: u16,
    pub dp: u16,
    pub rp: u16,
    pub dr: u16,
    pub sr: u16,
    pub si: u16,
    pub so: u16,
    pub stack: [u16; 8],
    pub sp: u8,
}

pod_struct!(Core {
    1 => pc: u16,
    2 => a: u16,
    3 => b: u16,
    4 => flags_a: Flags,
    5 => flags_b: Flags,
    6 => tr: u16,
    7 => trb: u16,
    8 => k: u16,
    9 => l: u16,
    10 => m: u16,
    11 => n: u16,
    12 => dp: u16,
    13 => rp: u16,
    14 => dr: u16,
    15 => sr: u16,
    16 => si: u16,
    17 => so: u16,
    18 => stack: [u16; 8],
    19 => sp: u8,
});

impl Core {
    /// Deterministic cold power-on state with zeroed registers, flags, and stack.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            pc: 0,
            a: 0,
            b: 0,
            flags_a: Flags { bits: 0 },
            flags_b: Flags { bits: 0 },
            tr: 0,
            trb: 0,
            k: 0,
            l: 0,
            m: 0,
            n: 0,
            dp: 0,
            rp: 0,
            dr: 0,
            sr: 0,
            si: 0,
            so: 0,
            stack: [0; 8],
            sp: 0,
        }
    }

    /// Console warm reset: clears architectural registers, flags, and `SP` while
    /// preserving the backing return stack array (spec note 8).
    pub const fn reset(&mut self) {
        self.pc = 0;
        self.a = 0;
        self.b = 0;
        self.flags_a = Flags { bits: 0 };
        self.flags_b = Flags { bits: 0 };
        self.tr = 0;
        self.trb = 0;
        self.k = 0;
        self.l = 0;
        self.m = 0;
        self.n = 0;
        self.dp = 0;
        self.rp = 0;
        self.dr = 0;
        self.sr = 0;
        self.si = 0;
        self.so = 0;
        self.sp = 0;
    }

    /// Validate POD scalar invariants for `variant` prior to restoring a snapshot.
    #[must_use]
    pub const fn valid(&self, variant: Variant) -> bool {
        let mask = variant.prog_mask();
        let depth = variant.stack_depth();
        if self.pc > mask
            || self.sp >= depth
            || !self.flags_a.valid()
            || !self.flags_b.valid()
            || (self.sr & 0x007C) != 0
        {
            return false;
        }
        let mut i = 0usize;
        while i < 8 {
            if self.stack[i] > mask {
                return false;
            }
            i += 1;
        }
        true
    }

    /// Snapshot the architectural registers.
    #[must_use]
    pub const fn registers(&self) -> Registers {
        Registers {
            pc: self.pc,
            a: self.a,
            b: self.b,
            flags_a: self.flags_a,
            flags_b: self.flags_b,
            tr: self.tr,
            trb: self.trb,
            k: self.k,
            l: self.l,
            m: self.m,
            n: self.n,
            dp: self.dp,
            rp: self.rp,
            dr: self.dr,
            sr: self.sr,
            si: self.si,
            so: self.so,
            sp: self.sp,
        }
    }

    /// Side-effect-free peek of the host-visible status register (`SR[15:8]`).
    #[must_use]
    pub const fn peek_sr(&self) -> u8 {
        self.sr.to_le_bytes()[1]
    }

    /// Host read of `SR`: returns `SR[15:8]` with no side effects (spec note 7).
    #[must_use]
    pub const fn read_sr(&self) -> u8 {
        self.peek_sr()
    }

    /// Host write to `SR`: ignored (spec note 7).
    pub const fn write_sr(&mut self, _value: u8) {}

    /// Side-effect-free peek of the byte the next host `DR` read would return.
    #[must_use]
    pub const fn peek_dr(&self) -> u8 {
        let [lo, hi] = self.dr.to_le_bytes();
        if self.sr & SR_DRC != 0 {
            lo
        } else if self.sr & SR_DRS == 0 {
            lo
        } else {
            hi
        }
    }

    /// Host byte read from `DR`, updating shared `DRS` phase and `RQM` (spec note 7).
    pub const fn read_dr(&mut self) -> u8 {
        let [lo, hi] = self.dr.to_le_bytes();
        if self.sr & SR_DRC != 0 {
            self.sr &= !SR_RQM;
            lo
        } else if self.sr & SR_DRS == 0 {
            self.sr |= SR_DRS;
            lo
        } else {
            self.sr &= !(SR_DRS | SR_RQM);
            hi
        }
    }

    /// Host byte write to `DR`, preserving the opposite byte lane and updating
    /// shared `DRS` phase and `RQM` (spec note 7).
    pub const fn write_dr(&mut self, value: u8) {
        let [lo, hi] = self.dr.to_le_bytes();
        if self.sr & SR_DRC != 0 {
            self.sr &= !SR_RQM;
            self.dr = u16::from_le_bytes([value, hi]);
        } else if self.sr & SR_DRS == 0 {
            self.sr |= SR_DRS;
            self.dr = u16::from_le_bytes([value, hi]);
        } else {
            self.sr &= !(SR_DRS | SR_RQM);
            self.dr = u16::from_le_bytes([lo, value]);
        }
    }

    /// Whether the next instruction at `self.pc` is a taken self-branch on `RQM`
    /// (`JNRQM` or `JRQM`) with an already-settled multiply pipeline, making
    /// repeated executions a pure no-op until a host `DR` access or reset
    /// (spec note 8).
    #[must_use]
    pub fn is_rqm_self_loop<M: Memory>(&self, variant: Variant, mem: &M) -> bool {
        let mask = variant.prog_mask();
        let pc = self.pc & mask;
        let op = mem.read_prog(pc) & 0x00FF_FFFF;
        if (op >> 22) != 2 {
            return false;
        }
        let brch = (op >> 13) & 0x1FF;
        let rqm = (self.sr & SR_RQM) != 0;
        let taken = match brch {
            0x0BC => !rqm,
            0x0BE => rqm,
            _ => return false,
        };
        if !taken {
            return false;
        }
        let advanced = pc.wrapping_add(1) & mask;
        let na = alu::low16((op >> 2) & 0x07FF);
        let bank = alu::low16((op & 0x03) << 11);
        let target = ((advanced & 0x2000) | bank | na) & mask;
        if target != pc {
            return false;
        }
        let (exp_m, exp_n) = multiply_product(self.k, self.l);
        self.m == exp_m && self.n == exp_n
    }

    /// Execute exactly one 24-bit instruction at `self.pc`.
    pub fn step<M: Memory>(&mut self, variant: Variant, mem: &mut M) {
        let prog_mask = variant.prog_mask();
        let fetch_pc = self.pc & prog_mask;
        let op = mem.read_prog(fetch_pc) & 0x00FF_FFFF;
        self.pc = fetch_pc.wrapping_add(1) & prog_mask;

        match (op >> 22) & 0x03 {
            0 => self.exec_op_rt(variant, mem, op, false),
            1 => self.exec_op_rt(variant, mem, op, true),
            2 => self.exec_jp(variant, op),
            _ => self.exec_ld(variant, mem, op),
        }

        let (m, n) = multiply_product(self.k, self.l);
        self.m = m;
        self.n = n;
    }

    fn exec_op_rt<M: Memory>(&mut self, variant: Variant, mem: &mut M, op: u32, is_rt: bool) {
        let p_sel = ((op >> 20) & 0x03).to_le_bytes()[0];
        let alu_op = ((op >> 16) & 0x0F).to_le_bytes()[0];
        let select_b = ((op >> 15) & 0x01) != 0;
        let dpl = ((op >> 13) & 0x03).to_le_bytes()[0];
        let dphm = ((op >> 9) & 0x0F).to_le_bytes()[0];
        let rpdcr = ((op >> 8) & 0x01) != 0;
        let src = ((op >> 4) & 0x0F).to_le_bytes()[0];
        let dst = (op & 0x0F).to_le_bytes()[0];

        // 1. Sample move source from pre-ALU state using old pointers (spec note 3).
        let idb = self.read_source(variant, mem, src);

        // 2. Select ALU right operand using old DP / previous M, N.
        let right = match p_sel {
            0 => mem.read_ram(self.dp & variant.data_ram_mask()),
            1 => idb,
            2 => self.m,
            _ => self.n,
        };

        // 3. Execute ALU operation on selected accumulator and its flag bank.
        if select_b {
            let (res, flags) = alu::execute(alu_op, self.b, right, self.flags_b, self.flags_a.c());
            self.b = res;
            self.flags_b = flags;
        } else {
            let (res, flags) = alu::execute(alu_op, self.a, right, self.flags_a, self.flags_b.c());
            self.a = res;
            self.flags_a = flags;
        }

        // 4. Write sampled word to move destination using old pointers.
        self.write_destination(variant, mem, dst, idb);

        // 5. Apply DP and RP pointer updates unless suppressed by destination.
        if dst != 0x4 {
            let xor_mask = u16::from(dphm) << 4;
            self.dp = match dpl {
                0 => self.dp ^ xor_mask,
                1 => {
                    let lo = self.dp.wrapping_add(1) & 0x000F;
                    let hi = (self.dp & 0x00F0) ^ xor_mask;
                    hi | lo
                }
                2 => {
                    let lo = self.dp.wrapping_sub(1) & 0x000F;
                    let hi = (self.dp & 0x00F0) ^ xor_mask;
                    hi | lo
                }
                _ => (self.dp & 0x00F0) ^ xor_mask,
            };
        }
        if dst != 0x5 && rpdcr {
            self.rp = self.rp.wrapping_sub(1);
        }

        // 6. For RT, retreat stack pointer then load return PC (spec note 6).
        if is_rt {
            let stack_mask = variant.stack_mask();
            self.sp = self.sp.wrapping_sub(1) & stack_mask;
            self.pc = self.stack[usize::from(self.sp)] & variant.prog_mask();
        }
    }

    fn exec_ld<M: Memory>(&mut self, variant: Variant, mem: &mut M, op: u32) {
        let imm = alu::low16(op >> 6);
        let dst = (op & 0x0F).to_le_bytes()[0];
        self.write_destination(variant, mem, dst, imm);
    }

    fn exec_jp(&mut self, variant: Variant, op: u32) {
        let brch = alu::low16((op >> 13) & 0x01FF);
        let na = alu::low16((op >> 2) & 0x07FF);
        let bank = alu::low16((op & 0x03) << 11);
        let prog_mask = variant.prog_mask();

        match brch {
            0x000 => {
                self.pc = self.so & prog_mask;
                return;
            }
            0x100 => {
                self.pc = (bank | na) & prog_mask;
                return;
            }
            0x101 => {
                self.pc = (0x2000 | bank | na) & prog_mask;
                return;
            }
            0x140 | 0x141 => {
                let stack_mask = variant.stack_mask();
                self.stack[usize::from(self.sp & stack_mask)] = self.pc;
                self.sp = self.sp.wrapping_add(1) & stack_mask;
                let high_half = if brch == 0x141 { 0x2000 } else { 0 };
                self.pc = (high_half | bank | na) & prog_mask;
                return;
            }
            _ => {}
        }

        let taken = match brch {
            0x080 => !self.flags_a.c(),
            0x082 => self.flags_a.c(),
            0x084 => !self.flags_b.c(),
            0x086 => self.flags_b.c(),
            0x088 => !self.flags_a.z(),
            0x08A => self.flags_a.z(),
            0x08C => !self.flags_b.z(),
            0x08E => self.flags_b.z(),
            0x090 => !self.flags_a.ov0(),
            0x092 => self.flags_a.ov0(),
            0x094 => !self.flags_b.ov0(),
            0x096 => self.flags_b.ov0(),
            0x098 => !self.flags_a.ov1(),
            0x09A => self.flags_a.ov1(),
            0x09C => !self.flags_b.ov1(),
            0x09E => self.flags_b.ov1(),
            0x0A0 => !self.flags_a.s0(),
            0x0A2 => self.flags_a.s0(),
            0x0A4 => !self.flags_b.s0(),
            0x0A6 => self.flags_b.s0(),
            0x0A8 => !self.flags_a.s1(),
            0x0AA => self.flags_a.s1(),
            0x0AC => !self.flags_b.s1(),
            0x0AE => self.flags_b.s1(),
            0x0B0 => (self.dp & 0x000F) == 0x0000,
            0x0B1 => (self.dp & 0x000F) != 0x0000,
            0x0B2 => (self.dp & 0x000F) == 0x000F,
            0x0B3 => (self.dp & 0x000F) != 0x000F,
            0x0B4 => (self.sr & SR_SIC) == 0,
            0x0B6 => (self.sr & SR_SIC) != 0,
            0x0B8 => (self.sr & SR_SOC) == 0,
            0x0BA => (self.sr & SR_SOC) != 0,
            0x0BC => (self.sr & SR_RQM) == 0,
            0x0BE => (self.sr & SR_RQM) != 0,
            _ => false,
        };

        if taken {
            self.pc = ((self.pc & 0x2000) | bank | na) & prog_mask;
        }
    }

    fn read_source<M: Memory>(&mut self, variant: Variant, mem: &M, src: u8) -> u16 {
        match src & 0x0F {
            0x0 => self.trb,
            0x1 => self.a,
            0x2 => self.b,
            0x3 => self.tr,
            0x4 => self.dp,
            0x5 => self.rp,
            0x6 => mem.read_data_rom(self.rp & variant.data_rom_mask()),
            0x7 => 0x8000_u16.wrapping_sub(u16::from(self.flags_a.s1())),
            0x8 => {
                self.sr |= SR_RQM;
                self.dr
            }
            0x9 => self.dr,
            0xA => self.sr,
            0xB | 0xC => self.si,
            0xD => self.k,
            0xE => self.l,
            _ => mem.read_ram(self.dp & variant.data_ram_mask()),
        }
    }

    fn write_destination<M: Memory>(&mut self, variant: Variant, mem: &mut M, dst: u8, value: u16) {
        match dst & 0x0F {
            0x0 => {}
            0x1 => self.a = value,
            0x2 => self.b = value,
            0x3 => self.tr = value,
            0x4 => self.dp = value,
            0x5 => self.rp = value,
            0x6 => {
                self.dr = value;
                self.sr |= SR_RQM;
            }
            0x7 => {
                self.sr = (self.sr & SR_PRESERVED_MASK) | (value & SR_WRITABLE_MASK);
            }
            0x8 | 0x9 => self.so = value,
            0xA => self.k = value,
            0xB => {
                self.k = value;
                self.l = mem.read_data_rom(self.rp & variant.data_rom_mask());
            }
            0xC => {
                self.l = value;
                self.k = mem.read_ram((self.dp | 0x0040) & variant.data_ram_mask());
            }
            0xD => self.l = value,
            0xE => self.trb = value,
            _ => mem.write_ram(self.dp & variant.data_ram_mask(), value),
        }
    }
}
