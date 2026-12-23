// SPDX-License-Identifier: MPL-2.0
//! SH-4 register model: general registers and their banks, control and
//! system registers, the FPU register banks, SR and FPSCR bit fields.
//!
//! # Register map
//!
//! | Register | Width | Access | Notes |
//! |---|---|---|---|
//! | R0–R7 (`R0_BANK0`–`R7_BANK0`, `R0_BANK1`–`R7_BANK1`) | 32 | user | banked, see quirk 1 |
//! | R8–R15 | 32 | user | R15 is the stack pointer by convention only |
//! | SR | 32 | privileged | fields below |
//! | SSR, SPC | 32 | privileged | SR and PC saved by exception entry |
//! | SGR | 32 | privileged, STC only | R15 saved by exception entry |
//! | GBR | 32 | user | |
//! | VBR | 32 | privileged | zero after reset |
//! | DBR | 32 | privileged | debug vector base |
//! | MACH, MACL, PR, PC | 32 | user | |
//! | FPSCR | 32 | user | fields below |
//! | FPUL | 32 | user | integer/float communication register |
//! | `FPR0_BANK0`–`FPR15_BANK0`, `FPR0_BANK1`–`FPR15_BANK1` | 32 | user | FR/XF, DR/XD views |
//!
//! SR (**Official · \[1] §2 status register; high**): T bit 0, S bit 1,
//! IMASK bits 7:4, Q bit 8, M bit 9, FD bit 15, BL bit 28, RB bit 29, MD bit
//! 30. Every other bit reads zero and ignores writes.
//!
//! FPSCR (**Official · \[1] §2 and FPU chapter; high**): RM bits 1:0 (00
//! nearest, 01 toward zero, others reserved), flag field bits 6:2, enable
//! field bits 11:7, cause field bits 17:12 (the cause field has the extra FPU
//! error bit E at bit 17), DN bit 18, PR bit 19, SZ bit 20, FR bit 21. Within
//! each five-bit field the order from the low bit is inexact, underflow,
//! overflow, division by zero, invalid operation. Bits 31:22 read zero.
//!
//! # Quirks
//!
//! 1. The bank the instructions see is bank 1 only when SR.MD = 1 and SR.RB =
//!    1 (**Official · \[1] §2; high**). This model keeps the visible bank in
//!    `r[0..8]` and the hidden one in `r_bank`, and swaps them when a write to
//!    SR changes the selection, so the hot path never tests RB.
//! 2. `fr` is the bank FPSCR.FR currently selects as FR0–FR15 and `xf` the
//!    other; a write that flips FPSCR.FR swaps the two arrays.
//! 3. A double is stored with its high word in the even register
//!    (**Official · \[1] FPU chapter, DR/XD description; high**).
//! 4. Reset leaves most registers undefined (**Official · \[1] §2 initial
//!    values; high**). [`Registers::power_on`] zeroes them: a deterministic
//!    choice, not a hardware claim.
//!
//! # Known unknowns
//!
//! - Whether a manual reset preserves the undefined registers exactly (the
//!   manual lists them as undefined in both resets). This model keeps them.
//!
//! # References
//!
//! See the crate root header: \[1] SH-4 Software Manual §2 (programming
//! model), \[2] SH7750 Series Hardware Manual (reset state tables).
#![allow(clippy::cast_possible_truncation, clippy::cast_lossless)]
use top_state::pod_struct;

/// SR bit fields.
pub mod sr {
    /// True/false condition, carry, borrow.
    pub const T: u32 = 1 << 0;
    /// Saturation of MAC.
    pub const S: u32 = 1 << 1;
    /// Interrupt mask level, four bits.
    pub const IMASK: u32 = 0xF << 4;
    /// Bit position of the interrupt mask field.
    pub const IMASK_SHIFT: u32 = 4;
    /// Divide step Q.
    pub const Q: u32 = 1 << 8;
    /// Divide step M.
    pub const M: u32 = 1 << 9;
    /// FPU disable.
    pub const FD: u32 = 1 << 15;
    /// Exception and interrupt block.
    pub const BL: u32 = 1 << 28;
    /// General register bank select (privileged mode only).
    pub const RB: u32 = 1 << 29;
    /// Processor mode: 1 privileged, 0 user.
    pub const MD: u32 = 1 << 30;
    /// Bits that exist; the rest read zero.
    pub const WRITABLE: u32 = T | S | IMASK | Q | M | FD | BL | RB | MD;
    /// Value after power-on and manual reset: MD, RB, BL set, IMASK 15.
    pub const RESET: u32 = MD | RB | BL | IMASK;
}

/// FPSCR bit fields.
pub mod fpscr {
    /// Rounding mode, two bits: 0 nearest, 1 toward zero.
    pub const RM: u32 = 0x3;
    /// Sticky flag field, five bits.
    pub const FLAG_SHIFT: u32 = 2;
    /// Trap enable field, five bits.
    pub const ENABLE_SHIFT: u32 = 7;
    /// Cause field, six bits (the sixth is the FPU error bit).
    pub const CAUSE_SHIFT: u32 = 12;
    /// Inexact, within a flag, enable or cause field.
    pub const INEXACT: u32 = 1 << 0;
    /// Underflow, within a field.
    pub const UNDERFLOW: u32 = 1 << 1;
    /// Overflow, within a field.
    pub const OVERFLOW: u32 = 1 << 2;
    /// Division by zero, within a field.
    pub const DIVIDE_BY_ZERO: u32 = 1 << 3;
    /// Invalid operation, within a field.
    pub const INVALID: u32 = 1 << 4;
    /// FPU error, cause field only.
    pub const FPU_ERROR: u32 = 1 << 5;
    /// Mask of the whole flag field in place.
    pub const FLAG_MASK: u32 = 0x1F << FLAG_SHIFT;
    /// Mask of the whole enable field in place.
    pub const ENABLE_MASK: u32 = 0x1F << ENABLE_SHIFT;
    /// Mask of the whole cause field in place.
    pub const CAUSE_MASK: u32 = 0x3F << CAUSE_SHIFT;
    /// Denormalization mode: 1 treats denormals as zero.
    pub const DN: u32 = 1 << 18;
    /// Precision: 1 double.
    pub const PR: u32 = 1 << 19;
    /// FMOV transfer size: 1 moves 64 bits.
    pub const SZ: u32 = 1 << 20;
    /// FPU register bank select.
    pub const FR: u32 = 1 << 21;
    /// Bits that exist.
    pub const WRITABLE: u32 = 0x003F_FFFF;
    /// Value after reset: DN set, round toward zero.
    pub const RESET: u32 = 0x0004_0001;
}

/// Program counter after power-on, manual and H-UDI reset.
pub const RESET_PC: u32 = 0xA000_0000;

/// The architectural register file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// R0–R15 as the instructions see them now (quirk 1).
    pub r: [u32; 16],
    /// The R0–R7 bank that `LDC/STC Rn_BANK` reach now.
    pub r_bank: [u32; 8],
    pub pc: u32,
    pub pr: u32,
    /// Status register; write it through [`Registers::set_sr`].
    pub sr: u32,
    pub ssr: u32,
    pub spc: u32,
    pub sgr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub dbr: u32,
    pub mach: u32,
    pub macl: u32,
    /// FPU status/control; write it through [`Registers::set_fpscr`].
    pub fpscr: u32,
    pub fpul: u32,
    /// FR0–FR15 as raw IEEE 754 single bit patterns (quirk 2).
    pub fr: [u32; 16],
    /// XF0–XF15, the bank not selected by FPSCR.FR.
    pub xf: [u32; 16],
}
pod_struct!(Registers {
    1 => r: [u32; 16],
    2 => r_bank: [u32; 8],
    3 => pc: u32,
    4 => pr: u32,
    5 => sr: u32,
    6 => ssr: u32,
    7 => spc: u32,
    8 => sgr: u32,
    9 => gbr: u32,
    10 => vbr: u32,
    11 => dbr: u32,
    12 => mach: u32,
    13 => macl: u32,
    14 => fpscr: u32,
    15 => fpul: u32,
    16 => fr: [u32; 16],
    17 => xf: [u32; 16],
});

impl Registers {
    /// State after power-on reset. Undefined registers are zeroed (quirk 4).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            r: [0; 16],
            r_bank: [0; 8],
            pc: RESET_PC,
            pr: 0,
            sr: sr::RESET,
            ssr: 0,
            spc: 0,
            sgr: 0,
            gbr: 0,
            vbr: 0,
            dbr: 0,
            mach: 0,
            macl: 0,
            fpscr: fpscr::RESET,
            fpul: 0,
            fr: [0; 16],
            xf: [0; 16],
        }
    }

    /// Manual reset: SR, VBR, PC and FPSCR take their reset values, every
    /// other register keeps its content. The bank swap that the SR write
    /// implies is applied.
    pub fn manual_reset(&mut self) {
        self.set_sr(sr::RESET);
        self.set_fpscr(fpscr::RESET);
        self.vbr = 0;
        self.pc = RESET_PC;
    }

    /// True when the instructions see bank 1 for a given SR value.
    #[must_use]
    pub const fn bank1_visible(sr_value: u32) -> bool {
        sr_value & (sr::MD | sr::RB) == (sr::MD | sr::RB)
    }

    /// Writes SR, keeping only the bits that exist, and swaps the R0–R7 banks
    /// when the visible bank changes.
    pub fn set_sr(&mut self, value: u32) {
        let value = value & sr::WRITABLE;
        if Self::bank1_visible(self.sr) != Self::bank1_visible(value) {
            self.r[..8].swap_with_slice(&mut self.r_bank);
        }
        self.sr = value;
    }

    /// Writes FPSCR, keeping only the bits that exist, and swaps the FPU
    /// banks when FR changes.
    pub fn set_fpscr(&mut self, value: u32) {
        let value = value & fpscr::WRITABLE;
        if (self.fpscr ^ value) & fpscr::FR != 0 {
            core::mem::swap(&mut self.fr, &mut self.xf);
        }
        self.fpscr = value;
    }

    /// True in privileged mode.
    #[must_use]
    pub const fn privileged(&self) -> bool {
        self.sr & sr::MD != 0
    }

    /// The interrupt mask level, 0 to 15.
    #[must_use]
    pub const fn imask(&self) -> u32 {
        (self.sr & sr::IMASK) >> sr::IMASK_SHIFT
    }

    /// DRn (n = 0..8) as a raw IEEE 754 double bit pattern.
    #[must_use]
    pub const fn dr(&self, n: usize) -> u64 {
        ((self.fr[2 * n] as u64) << 32) | self.fr[2 * n + 1] as u64
    }

    /// Writes DRn (n = 0..8) from a raw double bit pattern.
    pub const fn set_dr(&mut self, n: usize, bits: u64) {
        self.fr[2 * n] = (bits >> 32) as u32;
        self.fr[2 * n + 1] = bits as u32;
    }

    /// XDn (n = 0..8) as a raw IEEE 754 double bit pattern.
    #[must_use]
    pub const fn xd(&self, n: usize) -> u64 {
        ((self.xf[2 * n] as u64) << 32) | self.xf[2 * n + 1] as u64
    }

    /// Writes XDn (n = 0..8) from a raw double bit pattern.
    pub const fn set_xd(&mut self, n: usize, bits: u64) {
        self.xf[2 * n] = (bits >> 32) as u32;
        self.xf[2 * n + 1] = bits as u32;
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::power_on()
    }
}
