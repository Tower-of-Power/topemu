// SPDX-License-Identifier: MPL-2.0
//! Always-compiled ARM64 (A64) fixed-32-bit instruction encoder and IR-to-ARM64
//! recompiler back-end (`K-05`, ADR-0095 §5.4).
//!
//! Targets AAPCS64 (Linux/Windows ARM64) and Apple Darwin ARM64 (Apple Silicon)
//! with strict 16-byte stack alignment and platform register `x18` left
//! completely untouched. Compiled unconditionally on every host architecture so
//! x86-64 CI builds and tests all ARM64 encoding, register allocation, and
//! branch-fixup logic.
//!
//! # ABI & Register Contract
//!
//! - `x18` = platform-reserved (never read or written)
//! - `x19` = pinned `BlockContext*`
//! - `x20` = pinned `remaining_cycles`
//! - `x29` (FP), `x30` (LR), `sp` = saved frame record and 16-byte aligned SP
//! - `x9`, `x10`, `x11`, `x16`, `x17` = dedicated emitter scratch registers
//! - `FPCR` is never modified (ADR-0068 §1.3, ADR-0095 §5.4).

use std::collections::BTreeMap;

use crate::backend::{CompiledCode, EmitError};
use crate::context::{
    CTX_OFF_CYCLES_CONSUMED, CTX_OFF_EXIT_AUX, CTX_OFF_EXIT_CODE, CTX_OFF_GUEST_STATE,
    CTX_OFF_HELPERS, CTX_OFF_INSTRUCTIONS_RETIRED, CTX_OFF_NEXT_PC, CTX_OFF_REMAINING_CYCLES,
    ExitKind,
};
use crate::ir::{Cond, IrBlock, IrOp, LabelId, VReg, Width};
use crate::regalloc::{
    HostLocation, RegAllocPlan, TargetArch, TargetRegConfig, allocate_registers,
};

/// ARM64 general-purpose hardware register (`0..=30`, plus `31` = `ZR`/`SP`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum A64Reg {
    X0 = 0,
    X1 = 1,
    X2 = 2,
    X3 = 3,
    X4 = 4,
    X5 = 5,
    X6 = 6,
    X7 = 7,
    X8 = 8,
    X9 = 9,
    X10 = 10,
    X11 = 11,
    X12 = 12,
    X13 = 13,
    X14 = 14,
    X15 = 15,
    X16 = 16,
    X17 = 17,
    X18 = 18,
    X19 = 19,
    X20 = 20,
    X21 = 21,
    X22 = 22,
    X23 = 23,
    X24 = 24,
    X25 = 25,
    X26 = 26,
    X27 = 27,
    X28 = 28,
    X29 = 29,
    X30 = 30,
    /// Encodes `SP` in base/stack-arithmetic instructions and `XZR`/`WZR` in
    /// register-data-processing instructions.
    SpOrZr = 31,
}

impl A64Reg {
    /// Converts a raw GPR index (`0..=30`) into [`A64Reg`].
    #[must_use]
    pub const fn from_gpr(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::X0),
            1 => Some(Self::X1),
            2 => Some(Self::X2),
            3 => Some(Self::X3),
            4 => Some(Self::X4),
            5 => Some(Self::X5),
            6 => Some(Self::X6),
            7 => Some(Self::X7),
            8 => Some(Self::X8),
            9 => Some(Self::X9),
            10 => Some(Self::X10),
            11 => Some(Self::X11),
            12 => Some(Self::X12),
            13 => Some(Self::X13),
            14 => Some(Self::X14),
            15 => Some(Self::X15),
            16 => Some(Self::X16),
            17 => Some(Self::X17),
            18 => Some(Self::X18),
            19 => Some(Self::X19),
            20 => Some(Self::X20),
            21 => Some(Self::X21),
            22 => Some(Self::X22),
            23 => Some(Self::X23),
            24 => Some(Self::X24),
            25 => Some(Self::X25),
            26 => Some(Self::X26),
            27 => Some(Self::X27),
            28 => Some(Self::X28),
            29 => Some(Self::X29),
            30 => Some(Self::X30),
            _ => None,
        }
    }

    #[must_use]
    pub const fn enc(self) -> u32 {
        (self as u32) & 0x1F
    }
}

/// ARM64 4-bit condition code for `B.cond`, `CSEL`, and `CSET`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum A64Cond {
    /// Equal (`EQ`)
    Eq = 0x0,
    /// Not equal (`NE`)
    Ne = 0x1,
    /// Unsigned `>=` (`CS`/`HS`)
    Cs = 0x2,
    /// Unsigned `<` (`CC`/`LO`)
    Cc = 0x3,
    /// Unsigned `>` (`HI`)
    Hi = 0x8,
    /// Unsigned `<=` (`LS`)
    Ls = 0x9,
    /// Signed `>=` (`GE`)
    Ge = 0xA,
    /// Signed `<` (`LT`)
    Lt = 0xB,
    /// Signed `>` (`GT`)
    Gt = 0xC,
    /// Signed `<=` (`LE`)
    Le = 0xD,
}

impl A64Cond {
    /// Inverts this condition code (flips bit 0 per ARMv8-A encoding).
    #[must_use]
    pub const fn invert_bits(self) -> u32 {
        ((self as u32) ^ 1) & 0xF
    }
}

impl From<Cond> for A64Cond {
    fn from(cond: Cond) -> Self {
        match cond {
            Cond::Eq => Self::Eq,
            Cond::Ne => Self::Ne,
            Cond::Ult => Self::Cc,
            Cond::Ule => Self::Ls,
            Cond::Ugt => Self::Hi,
            Cond::Uge => Self::Cs,
            Cond::Slt => Self::Lt,
            Cond::Sle => Self::Le,
            Cond::Sgt => Self::Gt,
            Cond::Sge => Self::Ge,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum A64BranchKind {
    Unconditional,
    Conditional(A64Cond),
}

#[derive(Clone, Copy, Debug)]
struct A64Fixup {
    /// Index in `words` (each entry is one 32-bit A64 instruction).
    word_index: usize,
    kind: A64BranchKind,
    target: LabelId,
}

const fn sf_bit(width: Width) -> u32 {
    match width {
        Width::W32 => 0,
        Width::W64 => 1,
    }
}

/// Deterministic ARM64 (A64) fixed-32-bit instruction assembler with branch
/// label fixups.
#[derive(Clone, Debug, Default)]
pub struct A64Assembler {
    words: Vec<u32>,
    labels: BTreeMap<LabelId, usize>,
    fixups: Vec<A64Fixup>,
}

impl A64Assembler {
    /// Creates an empty A64 assembler buffer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            words: Vec::new(),
            labels: BTreeMap::new(),
            fixups: Vec::new(),
        }
    }

    /// Current emitted instruction word count (byte offset = `word_pos() * 4`).
    #[must_use]
    pub fn word_pos(&self) -> usize {
        self.words.len()
    }

    fn emit(&mut self, insn: u32) {
        self.words.push(insn);
    }

    /// Binds `label` at the current instruction index.
    ///
    /// # Errors
    /// Returns [`EmitError::DuplicateLabel`] if `label` was already bound.
    pub fn bind_label(&mut self, label: LabelId) -> Result<(), EmitError> {
        if self.labels.contains_key(&label) {
            return Err(EmitError::DuplicateLabel(label));
        }
        self.labels.insert(label, self.words.len());
        Ok(())
    }

    /// Resolves all recorded `B` / `B.cond` branch fixups and returns little-
    /// endian A64 machine-code bytes.
    ///
    /// # Errors
    /// Returns [`EmitError::UndefinedLabel`] or [`EmitError::BranchOutOfRange`].
    pub fn finish(mut self) -> Result<Vec<u8>, EmitError> {
        for fixup in &self.fixups {
            let Some(&target_word) = self.labels.get(&fixup.target) else {
                return Err(EmitError::UndefinedLabel(fixup.target));
            };
            let delta = i64::try_from(target_word)
                .ok()
                .zip(i64::try_from(fixup.word_index).ok())
                .map_or(i64::MAX, |(t, s)| t - s);

            match fixup.kind {
                A64BranchKind::Unconditional => {
                    const MIN_IMM26: i64 = -(1 << 25);
                    const MAX_IMM26: i64 = (1 << 25) - 1;
                    if !(MIN_IMM26..=MAX_IMM26).contains(&delta) {
                        return Err(EmitError::BranchOutOfRange {
                            label: fixup.target,
                            offset: delta * 4,
                        });
                    }
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "delta range-checked to signed 26-bit two's complement"
                    )]
                    let imm26 = (delta as u32) & 0x03FF_FFFF;
                    self.words[fixup.word_index] = 0x1400_0000 | imm26;
                }
                A64BranchKind::Conditional(cond) => {
                    const MIN_IMM19: i64 = -(1 << 18);
                    const MAX_IMM19: i64 = (1 << 18) - 1;
                    if !(MIN_IMM19..=MAX_IMM19).contains(&delta) {
                        return Err(EmitError::BranchOutOfRange {
                            label: fixup.target,
                            offset: delta * 4,
                        });
                    }
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "delta range-checked to signed 19-bit two's complement"
                    )]
                    let imm19 = (delta as u32) & 0x0007_FFFF;
                    self.words[fixup.word_index] = 0x5400_0000 | (imm19 << 5) | (cond as u32);
                }
            }
        }

        let mut bytes = Vec::with_capacity(self.words.len().saturating_mul(4));
        for w in self.words {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        Ok(bytes)
    }

    /// `MOVZ rd, #imm16, LSL #(hw * 16)`
    pub fn movz(&mut self, width: Width, rd: A64Reg, imm16: u16, hw: u8) {
        let sf = sf_bit(width);
        let hw_bits = u32::from(hw & 3);
        self.emit(
            (sf << 31)
                | (0b10 << 29)
                | (0b10_0101 << 23)
                | (hw_bits << 21)
                | (u32::from(imm16) << 5)
                | rd.enc(),
        );
    }

    /// `MOVK rd, #imm16, LSL #(hw * 16)`
    pub fn movk(&mut self, width: Width, rd: A64Reg, imm16: u16, hw: u8) {
        let sf = sf_bit(width);
        let hw_bits = u32::from(hw & 3);
        self.emit(
            (sf << 31)
                | (0b11 << 29)
                | (0b10_0101 << 23)
                | (hw_bits << 21)
                | (u32::from(imm16) << 5)
                | rd.enc(),
        );
    }

    /// `MOVN rd, #imm16, LSL #(hw * 16)`
    pub fn movn(&mut self, width: Width, rd: A64Reg, imm16: u16, hw: u8) {
        let sf = sf_bit(width);
        let hw_bits = u32::from(hw & 3);
        self.emit(
            (sf << 31) | (0b10_0101 << 23) | (hw_bits << 21) | (u32::from(imm16) << 5) | rd.enc(),
        );
    }

    /// Materializes an arbitrary 64-bit constant into `rd` using at most four
    /// `MOVZ`/`MOVK` instructions (or one `MOVN` for `u64::MAX`).
    pub fn mov_imm64(&mut self, rd: A64Reg, value: u64) {
        if value == u64::MAX {
            self.movn(Width::W64, rd, 0, 0);
            return;
        }
        let mut first = true;
        for hw in 0..4u8 {
            let chunk = ((value >> (u32::from(hw) * 16)) & 0xFFFF) as u16;
            if chunk != 0 {
                if first {
                    self.movz(Width::W64, rd, chunk, hw);
                    first = false;
                } else {
                    self.movk(Width::W64, rd, chunk, hw);
                }
            }
        }
        if first {
            self.movz(Width::W64, rd, 0, 0);
        }
    }

    /// `MOV rd, rm` (`ORR rd, XZR/WZR, rm`). For `Width::W32`, zero-extends to 64.
    pub fn mov_rr(&mut self, width: Width, rd: A64Reg, rm: A64Reg) {
        self.orr_rr(width, rd, A64Reg::SpOrZr, rm);
    }

    /// `MOV rd, SP` (`ADD rd, SP, #0`).
    pub fn mov_from_sp(&mut self, rd: A64Reg) {
        self.emit(0x9100_0000 | (A64Reg::SpOrZr.enc() << 5) | rd.enc());
    }

    /// `ADD rd, rn, rm`
    pub fn add_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b000_1011 << 24)
                | (rm.enc() << 16)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `SUB rd, rn, rm`
    pub fn sub_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b100_1011 << 24)
                | (rm.enc() << 16)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `CMP rn, rm` (`SUBS XZR/WZR, rn, rm`)
    pub fn cmp_rr(&mut self, width: Width, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31) | (0b110_1011 << 24) | (rm.enc() << 16) | (rn.enc() << 5) | 31,
        );
    }

    /// `NEG rd, rm` (`SUB rd, XZR/WZR, rm`)
    pub fn neg(&mut self, width: Width, rd: A64Reg, rm: A64Reg) {
        self.sub_rr(width, rd, A64Reg::SpOrZr, rm);
    }

    /// `MUL rd, rn, rm` (`MADD rd, rn, rm, XZR/WZR`)
    pub fn mul_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b00_1101_1000 << 21)
                | (rm.enc() << 16)
                | (31 << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `ADD rd, rn, #imm12` (valid with `SP` as `rn`/`rd`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `imm12 > 0xFFF`.
    pub fn add_imm12(
        &mut self,
        width: Width,
        rd: A64Reg,
        rn: A64Reg,
        imm12: u16,
    ) -> Result<(), EmitError> {
        if imm12 > 0xFFF {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(imm12),
            });
        }
        self.emit(
            (sf_bit(width) << 31)
                | (0b0010_0010 << 23)
                | (u32::from(imm12) << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
        Ok(())
    }

    /// `SUB rd, rn, #imm12` (valid with `SP` as `rn`/`rd`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `imm12 > 0xFFF`.
    pub fn sub_imm12(
        &mut self,
        width: Width,
        rd: A64Reg,
        rn: A64Reg,
        imm12: u16,
    ) -> Result<(), EmitError> {
        if imm12 > 0xFFF {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(imm12),
            });
        }
        self.emit(
            (sf_bit(width) << 31)
                | (0b1010_0010 << 23)
                | (u32::from(imm12) << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
        Ok(())
    }

    /// `CMP rn, #imm12` (`SUBS XZR/WZR, rn, #imm12`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `imm12 > 0xFFF`.
    pub fn cmp_imm12(&mut self, width: Width, rn: A64Reg, imm12: u16) -> Result<(), EmitError> {
        if imm12 > 0xFFF {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(imm12),
            });
        }
        self.emit(
            (sf_bit(width) << 31)
                | (0b1110_0010 << 23)
                | (u32::from(imm12) << 10)
                | (rn.enc() << 5)
                | 31,
        );
        Ok(())
    }

    /// `ADD Xd|SP, Xn|SP, Xm, UXTX #0` (extended register, supports `SP`).
    pub fn add_ext_x(&mut self, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(0x8B20_6000 | (rm.enc() << 16) | (rn.enc() << 5) | rd.enc());
    }

    /// `SUB Xd|SP, Xn|SP, Xm, UXTX #0` (extended register, supports `SP`).
    pub fn sub_ext_x(&mut self, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(0xCB20_6000 | (rm.enc() << 16) | (rn.enc() << 5) | rd.enc());
    }

    /// `AND rd, rn, rm`
    pub fn and_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b000_1010 << 24)
                | (rm.enc() << 16)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `ORR rd, rn, rm`
    pub fn orr_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b010_1010 << 24)
                | (rm.enc() << 16)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `EOR rd, rn, rm`
    pub fn eor_rr(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b100_1010 << 24)
                | (rm.enc() << 16)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `MVN rd, rm` (`ORN rd, XZR/WZR, rm`)
    pub fn mvn(&mut self, width: Width, rd: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b010_1010 << 24)
                | (1 << 21)
                | (rm.enc() << 16)
                | (31 << 5)
                | rd.enc(),
        );
    }

    /// `LSLV rd, rn, rm`
    pub fn lslv(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b00_1101_0110 << 21)
                | (rm.enc() << 16)
                | (0b00_1000 << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `LSRV rd, rn, rm`
    pub fn lsrv(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b00_1101_0110 << 21)
                | (rm.enc() << 16)
                | (0b00_1001 << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `ASRV rd, rn, rm`
    pub fn asrv(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rm: A64Reg) {
        self.emit(
            (sf_bit(width) << 31)
                | (0b00_1101_0110 << 21)
                | (rm.enc() << 16)
                | (0b00_1010 << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `UBFM rd, rn, #rotate, #width_bits`
    pub fn ubfm(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rotate: u8, width_bits: u8) {
        let sf = sf_bit(width);
        self.emit(
            (sf << 31)
                | (0b1010_0110 << 23)
                | (sf << 22)
                | (u32::from(rotate & 0x3F) << 16)
                | (u32::from(width_bits & 0x3F) << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `SBFM rd, rn, #rotate, #width_bits`
    pub fn sbfm(&mut self, width: Width, rd: A64Reg, rn: A64Reg, rotate: u8, width_bits: u8) {
        let sf = sf_bit(width);
        self.emit(
            (sf << 31)
                | (0b0010_0110 << 23)
                | (sf << 22)
                | (u32::from(rotate & 0x3F) << 16)
                | (u32::from(width_bits & 0x3F) << 10)
                | (rn.enc() << 5)
                | rd.enc(),
        );
    }

    /// `LSL rd, rn, #imm` (masked by `width`).
    pub fn lsl_imm(&mut self, width: Width, rd: A64Reg, rn: A64Reg, amount: u8) {
        let mask = width.shift_mask();
        let amt = amount & mask;
        if amt == 0 {
            self.mov_rr(width, rd, rn);
        } else {
            let bits = mask + 1;
            self.ubfm(width, rd, rn, (bits - amt) & mask, mask - amt);
        }
    }

    /// `LSR rd, rn, #imm` (masked by `width`).
    pub fn lsr_imm(&mut self, width: Width, rd: A64Reg, rn: A64Reg, amount: u8) {
        let mask = width.shift_mask();
        let amt = amount & mask;
        if amt == 0 {
            self.mov_rr(width, rd, rn);
        } else {
            self.ubfm(width, rd, rn, amt, mask);
        }
    }

    /// `ASR rd, rn, #imm` (masked by `width`).
    pub fn asr_imm(&mut self, width: Width, rd: A64Reg, rn: A64Reg, amount: u8) {
        let mask = width.shift_mask();
        let amt = amount & mask;
        if amt == 0 {
            self.mov_rr(width, rd, rn);
        } else {
            self.sbfm(width, rd, rn, amt, mask);
        }
    }

    /// `UXTB Wd, Wn` (zero-extends low 8 bits to 64).
    pub fn uxtb(&mut self, rd: A64Reg, rn: A64Reg) {
        self.ubfm(Width::W32, rd, rn, 0, 7);
    }

    /// `UXTH Wd, Wn` (zero-extends low 16 bits to 64).
    pub fn uxth(&mut self, rd: A64Reg, rn: A64Reg) {
        self.ubfm(Width::W32, rd, rn, 0, 15);
    }

    /// `SXTB rd, rn` (`W32` zero-extends upper 32 bits; `W64` sign-extends to 64).
    pub fn sxtb(&mut self, width: Width, rd: A64Reg, rn: A64Reg) {
        self.sbfm(width, rd, rn, 0, 7);
    }

    /// `SXTH rd, rn`
    pub fn sxth(&mut self, width: Width, rd: A64Reg, rn: A64Reg) {
        self.sbfm(width, rd, rn, 0, 15);
    }

    /// `SXTW Xd, Wn` (sign-extends low 32 bits to 64).
    pub fn sxtw(&mut self, rd: A64Reg, rn: A64Reg) {
        self.sbfm(Width::W64, rd, rn, 0, 31);
    }

    /// `CSET Xd, cond` (`CSINC Xd, XZR, XZR, invert(cond)`).
    pub fn cset(&mut self, rd: A64Reg, cond: A64Cond) {
        self.emit(
            0x9A80_0000
                | (31 << 16)
                | (cond.invert_bits() << 12)
                | (0b01 << 10)
                | (31 << 5)
                | rd.enc(),
        );
    }

    /// `CSEL Xd, Xn, Xm, cond`
    pub fn csel_x(&mut self, rd: A64Reg, rn: A64Reg, rm: A64Reg, cond: A64Cond) {
        self.emit(
            0x9A80_0000 | (rm.enc() << 16) | ((cond as u32) << 12) | (rn.enc() << 5) | rd.enc(),
        );
    }

    /// `LDR Xt/Wt, [Xn|SP, #pimm]` (`pimm` must be aligned to 4/8 and `<= 4095 * scale`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `byte_offset` is unaligned
    /// or exceeds the scaled 12-bit unsigned offset range.
    pub fn ldr_uoff(
        &mut self,
        width: Width,
        rt: A64Reg,
        rn: A64Reg,
        byte_offset: u32,
    ) -> Result<(), EmitError> {
        let (base, scale) = match width {
            Width::W32 => (0xB940_0000u32, 4u32),
            Width::W64 => (0xF940_0000u32, 8u32),
        };
        if byte_offset % scale != 0 || byte_offset / scale > 0xFFF {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(byte_offset),
            });
        }
        let imm12 = byte_offset / scale;
        self.emit(base | (imm12 << 10) | (rn.enc() << 5) | rt.enc());
        Ok(())
    }

    /// `STR Xt/Wt, [Xn|SP, #pimm]`
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `byte_offset` is unaligned
    /// or exceeds the scaled 12-bit unsigned offset range.
    pub fn str_uoff(
        &mut self,
        width: Width,
        rt: A64Reg,
        rn: A64Reg,
        byte_offset: u32,
    ) -> Result<(), EmitError> {
        let (base, scale) = match width {
            Width::W32 => (0xB900_0000u32, 4u32),
            Width::W64 => (0xF900_0000u32, 8u32),
        };
        if byte_offset % scale != 0 || byte_offset / scale > 0xFFF {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(byte_offset),
            });
        }
        let imm12 = byte_offset / scale;
        self.emit(base | (imm12 << 10) | (rn.enc() << 5) | rt.enc());
        Ok(())
    }

    /// `LDR Xt/Wt, [Xn|SP, Xm]` (unscaled register offset, `UXTX #0`).
    pub fn ldr_reg(&mut self, width: Width, rt: A64Reg, rn: A64Reg, rm: A64Reg) {
        let base = match width {
            Width::W32 => 0xB860_6800u32,
            Width::W64 => 0xF860_6800u32,
        };
        self.emit(base | (rm.enc() << 16) | (rn.enc() << 5) | rt.enc());
    }

    /// `STR Xt/Wt, [Xn|SP, Xm]` (unscaled register offset, `UXTX #0`).
    pub fn str_reg(&mut self, width: Width, rt: A64Reg, rn: A64Reg, rm: A64Reg) {
        let base = match width {
            Width::W32 => 0xB820_6800u32,
            Width::W64 => 0xF820_6800u32,
        };
        self.emit(base | (rm.enc() << 16) | (rn.enc() << 5) | rt.enc());
    }

    /// `STP Xt1, Xt2, [Xn|SP, #imm]` (`imm` must be a multiple of 8 in `-512..=504`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `byte_offset` is invalid.
    pub fn stp_x(
        &mut self,
        rt1: A64Reg,
        rt2: A64Reg,
        rn: A64Reg,
        byte_offset: i32,
    ) -> Result<(), EmitError> {
        if byte_offset % 8 != 0 || !(-512..=504).contains(&byte_offset) {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(byte_offset),
            });
        }
        #[expect(
            clippy::cast_sign_loss,
            reason = "signed 7-bit scaled offset masked to 7 bits"
        )]
        let imm7 = ((byte_offset / 8) as u32) & 0x7F;
        self.emit(0xA900_0000 | (imm7 << 15) | (rt2.enc() << 10) | (rn.enc() << 5) | rt1.enc());
        Ok(())
    }

    /// `LDP Xt1, Xt2, [Xn|SP, #imm]` (`imm` must be a multiple of 8 in `-512..=504`).
    ///
    /// # Errors
    /// Returns [`EmitError::ImmediateOutOfRange`] if `byte_offset` is invalid.
    pub fn ldp_x(
        &mut self,
        rt1: A64Reg,
        rt2: A64Reg,
        rn: A64Reg,
        byte_offset: i32,
    ) -> Result<(), EmitError> {
        if byte_offset % 8 != 0 || !(-512..=504).contains(&byte_offset) {
            return Err(EmitError::ImmediateOutOfRange {
                value: i64::from(byte_offset),
            });
        }
        #[expect(
            clippy::cast_sign_loss,
            reason = "signed 7-bit scaled offset masked to 7 bits"
        )]
        let imm7 = ((byte_offset / 8) as u32) & 0x7F;
        self.emit(0xA940_0000 | (imm7 << 15) | (rt2.enc() << 10) | (rn.enc() << 5) | rt1.enc());
        Ok(())
    }

    /// `B label`
    pub fn b(&mut self, target: LabelId) {
        let word_index = self.words.len();
        self.emit(0x1400_0000);
        self.fixups.push(A64Fixup {
            word_index,
            kind: A64BranchKind::Unconditional,
            target,
        });
    }

    /// `B.cond label`
    pub fn b_cond(&mut self, cond: A64Cond, target: LabelId) {
        let word_index = self.words.len();
        self.emit(0x5400_0000 | (cond as u32));
        self.fixups.push(A64Fixup {
            word_index,
            kind: A64BranchKind::Conditional(cond),
            target,
        });
    }

    /// `BLR Xn`
    pub fn blr(&mut self, target: A64Reg) {
        self.emit(0xD63F_0000 | (target.enc() << 5));
    }

    /// `RET` (`RET X30`)
    pub fn ret(&mut self) {
        self.emit(0xD65F_03C0);
    }

    /// `BRK #0`
    pub fn brk0(&mut self) {
        self.emit(0xD420_0000);
    }
}

/// Pinned & scratch registers for ARM64 lowering (ADR-0095 §5.4).
const CTX_REG: A64Reg = A64Reg::X19;
const CYCLES_REG: A64Reg = A64Reg::X20;
const SCRATCH0: A64Reg = A64Reg::X9;
const SCRATCH1: A64Reg = A64Reg::X10;
const SCRATCH2: A64Reg = A64Reg::X11;
const SCRATCH3: A64Reg = A64Reg::X16;
const SCRATCH4: A64Reg = A64Reg::X17;

struct A64Lowerer<'a> {
    asm: A64Assembler,
    plan: &'a RegAllocPlan,
    spill_base_bytes: u64,
    epilogue_label: LabelId,
    next_internal_label: u32,
    budget_stubs: Vec<(LabelId, u64)>,
}

impl<'a> A64Lowerer<'a> {
    fn new(plan: &'a RegAllocPlan, spill_base_bytes: u64, user_label_count: u32) -> Self {
        Self {
            asm: A64Assembler::new(),
            plan,
            spill_base_bytes,
            epilogue_label: LabelId(user_label_count),
            next_internal_label: user_label_count.saturating_add(1),
            budget_stubs: Vec::new(),
        }
    }

    fn alloc_internal_label(&mut self) -> Result<LabelId, EmitError> {
        let id = self.next_internal_label;
        self.next_internal_label = self
            .next_internal_label
            .checked_add(1)
            .ok_or(EmitError::CodeTooLarge)?;
        Ok(LabelId(id))
    }

    fn spill_byte_offset(&self, slot: u32) -> Result<u64, EmitError> {
        u64::from(slot)
            .checked_mul(8)
            .and_then(|v| v.checked_add(self.spill_base_bytes))
            .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })
    }

    fn load_spill(&mut self, dst: A64Reg, slot: u32) -> Result<(), EmitError> {
        let off = self.spill_byte_offset(slot)?;
        match u32::try_from(off) {
            Ok(off32) if off32 <= 4095 * 8 => {
                self.asm.ldr_uoff(Width::W64, dst, A64Reg::SpOrZr, off32)?;
            }
            _ => {
                self.asm.mov_imm64(SCRATCH4, off);
                self.asm.add_ext_x(SCRATCH4, A64Reg::SpOrZr, SCRATCH4);
                self.asm.ldr_uoff(Width::W64, dst, SCRATCH4, 0)?;
            }
        }
        Ok(())
    }

    fn store_spill(&mut self, slot: u32, src: A64Reg) -> Result<(), EmitError> {
        let off = self.spill_byte_offset(slot)?;
        match u32::try_from(off) {
            Ok(off32) if off32 <= 4095 * 8 => {
                self.asm.str_uoff(Width::W64, src, A64Reg::SpOrZr, off32)?;
            }
            _ => {
                self.asm.mov_imm64(SCRATCH4, off);
                self.asm.add_ext_x(SCRATCH4, A64Reg::SpOrZr, SCRATCH4);
                self.asm.str_uoff(Width::W64, src, SCRATCH4, 0)?;
            }
        }
        Ok(())
    }

    fn load_vreg(&mut self, dst: A64Reg, vreg: VReg) -> Result<(), EmitError> {
        let loc = self.plan.location(vreg).unwrap_or(HostLocation::Reg(0));
        match loc {
            HostLocation::Reg(r) => {
                let src = A64Reg::from_gpr(r).ok_or(EmitError::CodeTooLarge)?;
                if dst != src {
                    self.asm.mov_rr(Width::W64, dst, src);
                }
            }
            HostLocation::Spill(slot) => {
                self.load_spill(dst, slot)?;
            }
        }
        Ok(())
    }

    fn store_vreg(&mut self, vreg: VReg, src: A64Reg) -> Result<(), EmitError> {
        let Some(loc) = self.plan.location(vreg) else {
            return Ok(());
        };
        match loc {
            HostLocation::Reg(r) => {
                let dst = A64Reg::from_gpr(r).ok_or(EmitError::CodeTooLarge)?;
                if dst != src {
                    self.asm.mov_rr(Width::W64, dst, src);
                }
            }
            HostLocation::Spill(slot) => {
                self.store_spill(slot, src)?;
            }
        }
        Ok(())
    }

    fn emit_guest_load(&mut self, width: Width, dst: A64Reg, offset: u32) -> Result<(), EmitError> {
        self.asm
            .ldr_uoff(Width::W64, SCRATCH3, CTX_REG, CTX_OFF_GUEST_STATE)?;
        let scale = match width {
            Width::W32 => 4u32,
            Width::W64 => 8u32,
        };
        if offset % scale == 0 && offset / scale <= 0xFFF {
            self.asm.ldr_uoff(width, dst, SCRATCH3, offset)?;
        } else {
            self.asm.mov_imm64(SCRATCH4, u64::from(offset));
            self.asm.ldr_reg(width, dst, SCRATCH3, SCRATCH4);
        }
        Ok(())
    }

    fn emit_guest_store(
        &mut self,
        width: Width,
        offset: u32,
        src: A64Reg,
    ) -> Result<(), EmitError> {
        self.asm
            .ldr_uoff(Width::W64, SCRATCH3, CTX_REG, CTX_OFF_GUEST_STATE)?;
        let scale = match width {
            Width::W32 => 4u32,
            Width::W64 => 8u32,
        };
        if offset % scale == 0 && offset / scale <= 0xFFF {
            self.asm.str_uoff(width, src, SCRATCH3, offset)?;
        } else {
            self.asm.mov_imm64(SCRATCH4, u64::from(offset));
            self.asm.str_reg(width, src, SCRATCH3, SCRATCH4);
        }
        Ok(())
    }

    fn emit_exit_sequence(&mut self, kind: ExitKind, aux: u64) -> Result<(), EmitError> {
        // Expects `next_pc` already loaded in SCRATCH2 (X11).
        self.asm
            .str_uoff(Width::W64, CYCLES_REG, CTX_REG, CTX_OFF_REMAINING_CYCLES)?;
        self.asm
            .str_uoff(Width::W64, SCRATCH2, CTX_REG, CTX_OFF_NEXT_PC)?;
        self.asm.mov_imm64(SCRATCH3, aux);
        self.asm
            .str_uoff(Width::W64, SCRATCH3, CTX_REG, CTX_OFF_EXIT_AUX)?;
        self.asm.mov_imm64(A64Reg::X0, u64::from(kind.as_u32()));
        self.asm
            .str_uoff(Width::W32, A64Reg::X0, CTX_REG, CTX_OFF_EXIT_CODE)?;
        self.asm.b(self.epilogue_label);
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "lowering all IR ops in one cohesive switch keeps scratch-register invariants clear"
    )]
    fn lower_op(&mut self, op: IrOp) -> Result<(), EmitError> {
        match op {
            IrOp::MovImm { dst, value } => {
                self.asm.mov_imm64(SCRATCH0, value);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Mov { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                if width == Width::W32 {
                    self.asm.mov_rr(Width::W32, SCRATCH0, SCRATCH0);
                }
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Add {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.add_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sub {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.sub_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Mul {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.mul_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Neg { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.neg(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::And {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.and_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Or {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.orr_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Xor {
                width,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.eor_rr(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Not { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.mvn(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Shl {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(SCRATCH1, amount)?;
                self.asm.lslv(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Lsr {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(SCRATCH1, amount)?;
                self.asm.lsrv(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Asr {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(SCRATCH1, amount)?;
                self.asm.asrv(width, SCRATCH0, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::ShlImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.lsl_imm(width, SCRATCH0, SCRATCH0, amount);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::LsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.lsr_imm(width, SCRATCH0, SCRATCH0, amount);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::AsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.asr_imm(width, SCRATCH0, SCRATCH0, amount);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext8 { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.sxtb(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext16 { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.sxth(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext32 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.sxtw(SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Zext8 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.uxtb(SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Zext16 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.uxth(SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Zext32 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.mov_rr(Width::W32, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Cmp {
                width,
                cond,
                dst,
                lhs,
                rhs,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.cmp_rr(width, SCRATCH0, SCRATCH1);
                self.asm.cset(SCRATCH0, A64Cond::from(cond));
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Select {
                width,
                cond,
                dst,
                lhs,
                rhs,
                if_true,
                if_false,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.cmp_rr(width, SCRATCH0, SCRATCH1);
                // Neither MOV nor LDR modifies NZCV condition flags on A64.
                self.load_vreg(SCRATCH0, if_true)?;
                self.load_vreg(SCRATCH1, if_false)?;
                self.asm
                    .csel_x(SCRATCH2, SCRATCH0, SCRATCH1, A64Cond::from(cond));
                self.store_vreg(dst, SCRATCH2)?;
            }
            IrOp::Label(label) => {
                self.asm.bind_label(label)?;
            }
            IrOp::Jump { target } => {
                self.asm.b(target);
            }
            IrOp::CondBranch {
                width,
                cond,
                lhs,
                rhs,
                target,
            } => {
                self.load_vreg(SCRATCH0, lhs)?;
                self.load_vreg(SCRATCH1, rhs)?;
                self.asm.cmp_rr(width, SCRATCH0, SCRATCH1);
                self.asm.b_cond(A64Cond::from(cond), target);
            }
            IrOp::LoadGuest32 { dst, offset } => {
                self.emit_guest_load(Width::W32, SCRATCH0, offset)?;
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::LoadGuest64 { dst, offset } => {
                self.emit_guest_load(Width::W64, SCRATCH0, offset)?;
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::StoreGuest32 { offset, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.emit_guest_store(Width::W32, offset, SCRATCH0)?;
            }
            IrOp::StoreGuest64 { offset, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.emit_guest_store(Width::W64, offset, SCRATCH0)?;
            }
            IrOp::SubCycles {
                cycles,
                instructions,
            } => {
                if cycles > 0 {
                    match u16::try_from(cycles) {
                        Ok(c12) if c12 <= 0xFFF => {
                            self.asm
                                .sub_imm12(Width::W64, CYCLES_REG, CYCLES_REG, c12)?;
                            self.asm.ldr_uoff(
                                Width::W64,
                                SCRATCH0,
                                CTX_REG,
                                CTX_OFF_CYCLES_CONSUMED,
                            )?;
                            self.asm.add_imm12(Width::W64, SCRATCH0, SCRATCH0, c12)?;
                            self.asm.str_uoff(
                                Width::W64,
                                SCRATCH0,
                                CTX_REG,
                                CTX_OFF_CYCLES_CONSUMED,
                            )?;
                        }
                        _ => {
                            self.asm.mov_imm64(SCRATCH1, u64::from(cycles));
                            self.asm
                                .sub_rr(Width::W64, CYCLES_REG, CYCLES_REG, SCRATCH1);
                            self.asm.ldr_uoff(
                                Width::W64,
                                SCRATCH0,
                                CTX_REG,
                                CTX_OFF_CYCLES_CONSUMED,
                            )?;
                            self.asm.add_rr(Width::W64, SCRATCH0, SCRATCH0, SCRATCH1);
                            self.asm.str_uoff(
                                Width::W64,
                                SCRATCH0,
                                CTX_REG,
                                CTX_OFF_CYCLES_CONSUMED,
                            )?;
                        }
                    }
                }
                if instructions > 0 {
                    self.asm.ldr_uoff(
                        Width::W32,
                        SCRATCH0,
                        CTX_REG,
                        CTX_OFF_INSTRUCTIONS_RETIRED,
                    )?;
                    match u16::try_from(instructions) {
                        Ok(i12) if i12 <= 0xFFF => {
                            self.asm.add_imm12(Width::W32, SCRATCH0, SCRATCH0, i12)?;
                        }
                        _ => {
                            self.asm.mov_imm64(SCRATCH1, u64::from(instructions));
                            self.asm.add_rr(Width::W32, SCRATCH0, SCRATCH0, SCRATCH1);
                        }
                    }
                    self.asm.str_uoff(
                        Width::W32,
                        SCRATCH0,
                        CTX_REG,
                        CTX_OFF_INSTRUCTIONS_RETIRED,
                    )?;
                }
            }
            IrOp::CheckBudget {
                min_cycles,
                exit_pc,
            } => {
                let stub_label = self.alloc_internal_label()?;
                match u16::try_from(min_cycles) {
                    Ok(m12) if m12 <= 0xFFF => {
                        self.asm.cmp_imm12(Width::W64, CYCLES_REG, m12)?;
                    }
                    _ => {
                        self.asm.mov_imm64(SCRATCH0, u64::from(min_cycles));
                        self.asm.cmp_rr(Width::W64, CYCLES_REG, SCRATCH0);
                    }
                }
                self.asm.b_cond(A64Cond::Cc, stub_label);
                self.budget_stubs.push((stub_label, exit_pc));
            }
            IrOp::CallHelper { helper, dst, args } => {
                // `x0..x3` are never allocated to vregs, so loading args into
                // `x1..x3` and `ctx` into `x0` has zero parallel-move hazards.
                self.load_vreg(A64Reg::X1, args[0])?;
                self.load_vreg(A64Reg::X2, args[1])?;
                self.load_vreg(A64Reg::X3, args[2])?;
                self.asm.mov_rr(Width::W64, A64Reg::X0, CTX_REG);

                self.asm
                    .str_uoff(Width::W64, CYCLES_REG, CTX_REG, CTX_OFF_REMAINING_CYCLES)?;

                self.asm
                    .ldr_uoff(Width::W64, SCRATCH3, CTX_REG, CTX_OFF_HELPERS)?;
                self.asm
                    .ldr_uoff(Width::W64, SCRATCH3, SCRATCH3, helper.table_byte_offset())?;
                self.asm.blr(SCRATCH3);

                self.asm
                    .ldr_uoff(Width::W64, CYCLES_REG, CTX_REG, CTX_OFF_REMAINING_CYCLES)?;

                if let Some(d) = dst {
                    self.store_vreg(d, A64Reg::X0)?;
                }
            }
            IrOp::Exit { kind, next_pc, aux } => {
                self.asm.mov_imm64(SCRATCH2, next_pc);
                self.emit_exit_sequence(kind, aux)?;
            }
            IrOp::ExitDynamic { kind, next_pc, aux } => {
                self.load_vreg(SCRATCH2, next_pc)?;
                self.emit_exit_sequence(kind, aux)?;
            }
        }
        Ok(())
    }
}

fn build_save_pairs(plan: &RegAllocPlan) -> Result<Vec<(A64Reg, A64Reg)>, EmitError> {
    let mut save_pairs: Vec<(A64Reg, A64Reg)> =
        vec![(A64Reg::X29, A64Reg::X30), (CTX_REG, CYCLES_REG)];
    let mut extra_regs: Vec<A64Reg> = Vec::with_capacity(plan.used_callee_saved.len());
    for &r in &plan.used_callee_saved {
        let reg = A64Reg::from_gpr(r).ok_or(EmitError::CodeTooLarge)?;
        extra_regs.push(reg);
    }
    let mut idx = 0;
    while idx < extra_regs.len() {
        let a = extra_regs[idx];
        let b = if idx + 1 < extra_regs.len() {
            extra_regs[idx + 1]
        } else {
            // Pair an odd trailing register with XZR so `STP` stays 16-byte aligned.
            A64Reg::SpOrZr
        };
        save_pairs.push((a, b));
        idx += 2;
    }
    Ok(save_pairs)
}

/// Maximum single-instruction stack frame size allowed without OS stack
/// guard-page probing (one 4 KiB Windows ARM64 stack guard page).
pub const MAX_STACK_FRAME_BYTES: u64 = 4096;

/// Compiles `block` into deterministic ARM64 (A64) machine code (`K-05`).
///
/// # Errors
/// Returns [`EmitError`] if IR validation, register allocation, frame layout,
/// or branch fixup fails.
pub fn compile_aarch64(block: &IrBlock) -> Result<CompiledCode, EmitError> {
    block.validate()?;
    let config = TargetRegConfig::aarch64();
    let plan = allocate_registers(block, config)?;
    let save_pairs = build_save_pairs(&plan)?;

    let save_bytes = u64::try_from(save_pairs.len())
        .map_err(|_| EmitError::FrameTooLarge { bytes: u64::MAX })?
        .checked_mul(16)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let raw_spill_bytes = u64::from(plan.spill_slots)
        .checked_mul(8)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let spill_bytes = raw_spill_bytes
        .checked_add(15)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?
        & !15u64;
    let frame_size = save_bytes
        .checked_add(spill_bytes)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    if frame_size > MAX_STACK_FRAME_BYTES {
        return Err(EmitError::FrameTooLarge { bytes: frame_size });
    }

    let mut lower = A64Lowerer::new(&plan, save_bytes, block.label_count());

    // --- Prologue ---
    match u16::try_from(frame_size) {
        Ok(f12) if f12 <= 0xFFF => {
            lower
                .asm
                .sub_imm12(Width::W64, A64Reg::SpOrZr, A64Reg::SpOrZr, f12)?;
        }
        _ => {
            lower.asm.mov_imm64(SCRATCH4, frame_size);
            lower
                .asm
                .sub_ext_x(A64Reg::SpOrZr, A64Reg::SpOrZr, SCRATCH4);
        }
    }

    for (pair_idx, &(r1, r2)) in save_pairs.iter().enumerate() {
        let off = i32::try_from(pair_idx * 16)
            .map_err(|_| EmitError::FrameTooLarge { bytes: frame_size })?;
        lower.asm.stp_x(r1, r2, A64Reg::SpOrZr, off)?;
    }
    // Canonical frame pointer pointing at saved (x29, x30) at [sp + 0].
    lower.asm.mov_from_sp(A64Reg::X29);

    // Pin incoming BlockContext* (`x0`) into `x19` and load `remaining_cycles` into `x20`.
    lower.asm.mov_rr(Width::W64, CTX_REG, A64Reg::X0);
    lower
        .asm
        .ldr_uoff(Width::W64, CYCLES_REG, CTX_REG, CTX_OFF_REMAINING_CYCLES)?;

    // --- Body ---
    for &op in block.ops() {
        lower.lower_op(op)?;
    }

    // --- Cold CheckBudget exit stubs ---
    let stubs = core::mem::take(&mut lower.budget_stubs);
    for (stub_label, exit_pc) in stubs {
        lower.asm.bind_label(stub_label)?;
        lower.asm.mov_imm64(SCRATCH2, exit_pc);
        lower.emit_exit_sequence(ExitKind::BudgetExhausted, 0)?;
    }

    // --- Shared Epilogue ---
    lower.asm.bind_label(lower.epilogue_label)?;
    for (pair_idx, &(r1, r2)) in save_pairs.iter().enumerate().rev() {
        let off = i32::try_from(pair_idx * 16)
            .map_err(|_| EmitError::FrameTooLarge { bytes: frame_size })?;
        if r2 == A64Reg::SpOrZr {
            // Restore only `r1` when paired with dummy `XZR` (don't write XZR via LDP).
            let off_u32 =
                u32::try_from(off).map_err(|_| EmitError::FrameTooLarge { bytes: frame_size })?;
            lower
                .asm
                .ldr_uoff(Width::W64, r1, A64Reg::SpOrZr, off_u32)?;
        } else {
            lower.asm.ldp_x(r1, r2, A64Reg::SpOrZr, off)?;
        }
    }
    match u16::try_from(frame_size) {
        Ok(f12) if f12 <= 0xFFF => {
            lower
                .asm
                .add_imm12(Width::W64, A64Reg::SpOrZr, A64Reg::SpOrZr, f12)?;
        }
        _ => {
            lower.asm.mov_imm64(SCRATCH4, frame_size);
            lower
                .asm
                .add_ext_x(A64Reg::SpOrZr, A64Reg::SpOrZr, SCRATCH4);
        }
    }
    lower.asm.ret();

    let bytes = lower.asm.finish()?;
    Ok(CompiledCode {
        arch: TargetArch::AArch64,
        bytes,
        plan,
    })
}
