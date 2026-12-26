// SPDX-License-Identifier: MPL-2.0
//! Register model of the `PowerPC` 603 (crate header, "Register map").
//!
//! Masks are written as `u32` values with the manuals' bit 0 at
//! `0x8000_0000`.

use top_state::Pod;

/// Machine state register bits \[1] ch. 2, \[2] ch. 2.
pub mod msr {
    /// Power management enable (603). \[1] table 2-1.
    pub const POW: u32 = 0x0004_0000;
    /// Temporary GPR remapping: TGPR0-3 replace GPR0-3 (603). \[1] table 2-1.
    pub const TGPR: u32 = 0x0002_0000;
    /// Exception little-endian mode: copied to `LE` on exception entry. \[1] table 2-1.
    pub const ILE: u32 = 0x0001_0000;
    /// System management, external interrupt and decrementer enable. \[1] table 2-1.
    pub const EE: u32 = 0x0000_8000;
    /// Problem state (user level) when set. \[1] table 2-1.
    pub const PR: u32 = 0x0000_4000;
    /// Floating point available. \[1] table 2-1.
    pub const FP: u32 = 0x0000_2000;
    /// Machine check enable. \[1] table 2-1.
    pub const ME: u32 = 0x0000_1000;
    /// Floating-point exception mode 0. \[1] table 2-1.
    pub const FE0: u32 = 0x0000_0800;
    /// Single-step trace enable. \[1] table 2-1.
    pub const SE: u32 = 0x0000_0400;
    /// Branch trace enable. \[1] table 2-1.
    pub const BE: u32 = 0x0000_0200;
    /// Floating-point exception mode 1. \[1] table 2-1.
    pub const FE1: u32 = 0x0000_0100;
    /// Exception prefix: vectors at `0xFFFn_nnnn` when set. \[1] table 2-1.
    pub const IP: u32 = 0x0000_0040;
    /// Instruction address translation. \[1] table 2-1.
    pub const IR: u32 = 0x0000_0020;
    /// Data address translation. \[1] table 2-1.
    pub const DR: u32 = 0x0000_0010;
    /// Recoverable exception. \[1] table 2-1.
    pub const RI: u32 = 0x0000_0002;
    /// Little-endian mode. \[1] table 2-1.
    pub const LE: u32 = 0x0000_0001;

    /// Bits the 603 implements. Reserved bits read as zero. \[1] table 2-1.
    pub const IMPLEMENTED: u32 =
        POW | TGPR | ILE | EE | PR | FP | ME | FE0 | SE | BE | FE1 | IP | IR | DR | RI | LE;
    /// Bits copied from `MSR` to `SRR1` on exception entry and back by
    /// `rfi` (manual bits 16-23, 25-27 and 30-31) \[2] ch. 6.
    pub const SAVED: u32 = 0x0000_FF73;
    /// Value after hard reset: only `IP` set. \[1] p. 4-19.
    pub const RESET: u32 = IP;
}

/// Fixed-point exception register bits.
pub mod xer {
    /// Summary overflow (sticky). \[2] p. 2-10, table 2-6.
    pub const SO: u32 = 0x8000_0000;
    /// Overflow. \[2] p. 2-10, table 2-6.
    pub const OV: u32 = 0x4000_0000;
    /// Carry. \[2] p. 2-10, table 2-6.
    pub const CA: u32 = 0x2000_0000;
    /// Byte count for the string instructions (manual bits 25-31). \[2] p. 2-10, table 2-6.
    pub const COUNT: u32 = 0x0000_007F;
    /// Implemented bits. \[2] p. 2-10, table 2-6.
    pub const IMPLEMENTED: u32 = SO | OV | CA | COUNT;
}

/// One 4-bit condition register field.
pub mod cr {
    /// Negative / less than. \[2] p. 2-5, table 2-1.
    pub const LT: u32 = 8;
    /// Positive / greater than. \[2] p. 2-5, table 2-1.
    pub const GT: u32 = 4;
    /// Zero / equal. \[2] p. 2-5, table 2-1.
    pub const EQ: u32 = 2;
    /// Summary overflow copy. \[2] p. 2-5, table 2-1.
    pub const SO: u32 = 1;
}

/// Special-purpose register numbers, as the 10-bit value after the two
/// 5-bit halves of the instruction field are swapped.
pub mod spr {
    /// \[1] fig. 2-1, \[4].
    pub const XER: u32 = 1;
    /// \[1] fig. 2-1, \[4].
    pub const LR: u32 = 8;
    /// \[1] fig. 2-1, \[4].
    pub const CTR: u32 = 9;
    /// \[1] fig. 2-1, \[4].
    pub const DSISR: u32 = 18;
    /// \[1] fig. 2-1, \[4].
    pub const DAR: u32 = 19;
    /// \[1] fig. 2-1, \[4].
    pub const DEC: u32 = 22;
    /// \[1] fig. 2-1, \[4].
    pub const SDR1: u32 = 25;
    /// \[1] fig. 2-1, \[4].
    pub const SRR0: u32 = 26;
    /// \[1] fig. 2-1, \[4].
    pub const SRR1: u32 = 27;
    /// Time base lower, read with `mftb`. \[1] fig. 2-1, \[4].
    pub const TBL_READ: u32 = 268;
    /// Time base upper, read with `mftb`. \[1] fig. 2-1, \[4].
    pub const TBU_READ: u32 = 269;
    /// \[1] fig. 2-1, \[4].
    pub const SPRG0: u32 = 272;
    /// \[1] fig. 2-1, \[4].
    pub const SPRG3: u32 = 275;
    /// \[1] fig. 2-1, \[4].
    pub const EAR: u32 = 282;
    /// Time base lower, written with `mtspr`. \[1] fig. 2-1, \[4].
    pub const TBL_WRITE: u32 = 284;
    /// Time base upper, written with `mtspr`. \[1] fig. 2-1, \[4].
    pub const TBU_WRITE: u32 = 285;
    /// \[1] fig. 2-1, \[4].
    pub const PVR: u32 = 287;
    /// `IBAT0U`; the eight instruction BAT registers are 528..=535 in
    /// `0U, 0L, 1U, 1L, ...` order. \[1] fig. 2-1, \[4].
    pub const IBAT0U: u32 = 528;
    /// The eight data BAT registers start at `DBAT0U` (536..=543). \[1] fig. 2-1, \[4].
    pub const DBAT0U: u32 = 536;
    /// \[1] fig. 2-1, \[4].
    pub const DMISS: u32 = 976;
    /// \[1] fig. 2-1, \[4].
    pub const DCMP: u32 = 977;
    /// \[1] fig. 2-1, \[4].
    pub const HASH1: u32 = 978;
    /// \[1] fig. 2-1, \[4].
    pub const HASH2: u32 = 979;
    /// \[1] fig. 2-1, \[4].
    pub const IMISS: u32 = 980;
    /// \[1] fig. 2-1, \[4].
    pub const ICMP: u32 = 981;
    /// \[1] fig. 2-1, \[4].
    pub const RPA: u32 = 982;
    /// \[1] fig. 2-1, \[4].
    pub const HID0: u32 = 1008;
    /// \[1] fig. 2-1, \[4].
    pub const IABR: u32 = 1010;
}

/// Implemented bits of the external access register: enable (bit 0) and
/// four of the six device bits \[1] p. 2-6.
pub const EAR_IMPLEMENTED: u32 = 0x8000_000F;

/// Bits of `HID0` that this core reads.
pub mod hid0 {
    /// Instruction cache enable, cleared by soft reset \[8] tables 2-2 and 4-10.
    pub const ICE: u32 = 0x0000_8000;
    /// Data cache lock \[1] table 2-2.
    pub const DLOCK: u32 = 0x0000_1000;
}

/// Fields of the instruction address breakpoint register \[1] p. 2-11.
pub mod iabr {
    /// Word address the breakpoint matches. \[1] p. 2-11.
    pub const ADDRESS: u32 = 0xFFFF_FFFC;
    /// The breakpoint is on. The bit below it is ignored \[1] p. 4-35.
    pub const ENABLE: u32 = 0x0000_0002;
}

/// `FPSCR` bits (`fpu` header).
pub mod fpscr {
    /// Some exception bit changed from 0 to 1. \[2] table 2-4.
    pub const FX: u32 = 0x8000_0000;
    /// Some enabled exception bit is set. \[2] table 2-4.
    pub const FEX: u32 = 0x4000_0000;
    /// Some `VX*` bit is set. \[2] table 2-4.
    pub const VX: u32 = 0x2000_0000;
    /// \[2] table 2-4.
    pub const OX: u32 = 0x1000_0000;
    /// \[2] table 2-4.
    pub const UX: u32 = 0x0800_0000;
    /// \[2] table 2-4.
    pub const ZX: u32 = 0x0400_0000;
    /// \[2] table 2-4.
    pub const XX: u32 = 0x0200_0000;
    /// \[2] table 2-4.
    pub const VXSNAN: u32 = 0x0100_0000;
    /// \[2] table 2-4.
    pub const VXISI: u32 = 0x0080_0000;
    /// \[2] table 2-4.
    pub const VXIDI: u32 = 0x0040_0000;
    /// \[2] table 2-4.
    pub const VXZDZ: u32 = 0x0020_0000;
    /// \[2] table 2-4.
    pub const VXIMZ: u32 = 0x0010_0000;
    /// \[2] table 2-4.
    pub const VXVC: u32 = 0x0008_0000;
    /// The last rounding increased the magnitude. \[2] table 2-4.
    pub const FR: u32 = 0x0004_0000;
    /// The last result was inexact. \[2] table 2-4.
    pub const FI: u32 = 0x0002_0000;
    /// Class of the last result. \[2] table 2-4.
    pub const FPRF: u32 = 0x0001_F000;
    /// The part of `FPRF` a compare writes. \[2] p. 2-10, table 2-5.
    pub const FPCC: u32 = 0x0000_F000;
    /// \[2] table 2-4.
    pub const VXSOFT: u32 = 0x0000_0400;
    /// \[2] table 2-4.
    pub const VXSQRT: u32 = 0x0000_0200;
    /// \[2] table 2-4.
    pub const VXCVI: u32 = 0x0000_0100;
    /// \[2] table 2-4.
    pub const VE: u32 = 0x0000_0080;
    /// \[2] table 2-4.
    pub const OE: u32 = 0x0000_0040;
    /// \[2] table 2-4.
    pub const UE: u32 = 0x0000_0020;
    /// \[2] table 2-4.
    pub const ZE: u32 = 0x0000_0010;
    /// \[2] table 2-4.
    pub const XE: u32 = 0x0000_0008;
    /// \[2] table 2-4.
    pub const NI: u32 = 0x0000_0004;
    /// Rounding: 0 nearest, 1 toward zero, 2 up, 3 down. \[2] table 2-4.
    pub const RN: u32 = 0x0000_0003;

    /// Every reason of an invalid operation. \[2] table 2-4.
    pub const ANY_VX: u32 = VXSNAN | VXISI | VXIDI | VXZDZ | VXIMZ | VXVC | VXSOFT | VXSQRT | VXCVI;
    /// The sticky exception bits. \[2] table 2-4.
    pub const EXCEPTIONS: u32 = OX | UX | ZX | XX | ANY_VX;
    /// \[2] table 2-4.
    pub const ENABLES: u32 = VE | OE | UE | ZE | XE;
    /// Software-writable bits. The core computes `FEX` and `VX` and treats
    /// bit 20 as reserved. \[2] table 2-4.
    pub const IMPLEMENTED: u32 = FX | EXCEPTIONS | FR | FI | FPRF | ENABLES | NI | RN;
}

/// Upper half of the processor version register for the 603 \[1] p. 4-19.
pub const PVR_603_VERSION: u32 = 0x0003_0000;

/// Address of the first instruction after a hard reset: the system reset
/// vector under the `0xFFF` prefix \[1] p. 4-19.
pub const RESET_PC: u32 = 0xFFF0_0100;

/// Bus clocks per step of the time base and the decrementer \[1] p. 2-6.
pub const BUS_CLOCKS_PER_TIMEBASE_TICK: u32 = 4;

/// Architectural registers. Everything a savestate needs for the
/// processor at an instruction boundary, apart from the TLBs (`mmu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    /// GPR0-31 as the running program sees them. While `MSR[TGPR]` is set
    /// entries 0-3 hold TGPR0-3 and `shadow` holds the hidden GPR0-3.
    #[id(1)]
    pub gpr: [u32; 32],
    /// FPR0-31 as raw 64-bit patterns.
    #[id(2)]
    pub fpr: [u64; 32],
    /// Address of the next instruction to execute.
    #[id(3)]
    pub pc: u32,
    #[id(4)]
    pub cr: u32,
    #[id(5)]
    pub xer: u32,
    #[id(6)]
    pub lr: u32,
    #[id(7)]
    pub ctr: u32,
    #[id(8)]
    pub msr: u32,
    #[id(9)]
    pub fpscr: u32,
    #[id(10)]
    pub srr0: u32,
    #[id(11)]
    pub srr1: u32,
    #[id(12)]
    pub sprg: [u32; 4],
    #[id(13)]
    pub dsisr: u32,
    #[id(14)]
    pub dar: u32,
    #[id(15)]
    pub sdr1: u32,
    #[id(16)]
    pub dec: u32,
    /// Time base, upper half in bits 63:32.
    #[id(17)]
    pub tb: u64,
    #[id(18)]
    pub ear: u32,
    /// Instruction BAT pairs, `[upper, lower]`.
    #[id(19)]
    pub ibat: [[u32; 2]; 4],
    /// Data BAT pairs, `[upper, lower]`.
    #[id(20)]
    pub dbat: [[u32; 2]; 4],
    /// Segment registers.
    #[id(21)]
    pub sr: [u32; 16],
    #[id(22)]
    pub hid0: u32,
    #[id(23)]
    pub iabr: u32,
    #[id(24)]
    pub dmiss: u32,
    #[id(25)]
    pub dcmp: u32,
    #[id(26)]
    pub hash1: u32,
    #[id(27)]
    pub hash2: u32,
    #[id(28)]
    pub imiss: u32,
    #[id(29)]
    pub icmp: u32,
    #[id(30)]
    pub rpa: u32,
    /// The four registers hidden by the current `MSR[TGPR]` value: TGPR0-3
    /// while it is clear, GPR0-3 while it is set.
    #[id(31)]
    pub shadow: [u32; 4],
    /// Physical address of the 32-byte block that `lwarx` reserved.
    #[id(32)]
    pub reserve_address: u32,
    #[id(33)]
    pub reserve_valid: bool,
}

impl Registers {
    /// Hard reset follows the register defaults in \[1] section 4.5.1.1,
    /// including the high reset vector and the decrementer set to all
    /// ones. The emulator zeroes the unspecified GPRs, FPRs, segment
    /// registers and BATs for deterministic startup.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            gpr: [0; 32],
            fpr: [0; 32],
            pc: RESET_PC,
            cr: 0,
            xer: 0,
            lr: 0,
            ctr: 0,
            msr: msr::RESET,
            fpscr: 0,
            srr0: 0,
            srr1: 0,
            sprg: [0; 4],
            dsisr: 0,
            dar: 0,
            sdr1: 0,
            dec: u32::MAX,
            tb: 0,
            ear: 0,
            ibat: [[0; 2]; 4],
            dbat: [[0; 2]; 4],
            sr: [0; 16],
            hid0: 0,
            iabr: 0,
            dmiss: 0,
            dcmp: 0,
            hash1: 0,
            hash2: 0,
            imiss: 0,
            icmp: 0,
            rpa: 0,
            shadow: [0; 4],
            reserve_address: 0,
            reserve_valid: false,
        }
    }

    /// Write `MSR`, keeping only implemented bits and swapping GPR0-3 with
    /// the shadow set when `TGPR` changes (crate header, note 1).
    pub fn set_msr(&mut self, value: u32) {
        let value = value & msr::IMPLEMENTED;
        if (self.msr ^ value) & msr::TGPR != 0 {
            self.gpr[..4].swap_with_slice(&mut self.shadow);
        }
        self.msr = value;
    }

    /// Replace one 4-bit condition register field (`field` 0 is CR0).
    pub fn set_cr_field(&mut self, field: u32, value: u32) {
        let shift = 28 - 4 * (field & 7);
        self.cr = (self.cr & !(0xF << shift)) | ((value & 0xF) << shift);
    }

    /// Read one condition register bit (`bit` 0 is the most significant).
    #[must_use]
    pub const fn cr_bit(&self, bit: u32) -> bool {
        (self.cr >> (31 - (bit & 31))) & 1 != 0
    }

    /// Record a signed result in CR0, as the record forms do.
    pub fn record(&mut self, result: u32) {
        let order = match result as i32 {
            n if n < 0 => cr::LT,
            0 => cr::EQ,
            _ => cr::GT,
        };
        let so = u32::from(self.xer & xer::SO != 0);
        self.set_cr_field(0, order | so);
    }

    /// Carry input bit of `XER`.
    #[must_use]
    pub const fn carry(&self) -> u32 {
        (self.xer >> 29) & 1
    }

    /// Set or clear `XER[CA]`.
    pub fn set_carry(&mut self, carry: bool) {
        self.xer = (self.xer & !xer::CA) | if carry { xer::CA } else { 0 };
    }

    /// Set `XER[OV]` and, when set, the sticky `XER[SO]`.
    pub fn set_overflow(&mut self, overflow: bool) {
        self.xer &= !xer::OV;
        if overflow {
            self.xer |= xer::OV | xer::SO;
        }
    }

    /// True in supervisor state.
    #[must_use]
    pub const fn supervisor(&self) -> bool {
        self.msr & msr::PR == 0
    }
}
