// SPDX-License-Identifier: MPL-2.0
//! Always-compiled x86-64 instruction encoder and IR-to-x86-64 recompiler
//! back-end (`K-04`, ADR-0095 §5.4).
//!
//! Supports both System V AMD64 (Linux, BSD, macOS x86-64) and Microsoft x64
//! (Windows x86-64 with 32-byte shadow space and Win64 callee-saved registers).
//! Compiled unconditionally on every host architecture so CI validates encoding,
//! register allocation, and label fixups on both x86-64 and ARM64 machines.
//!
//! # ABI & Register Contract
//!
//! - `r12` = pinned `BlockContext*`
//! - `r13` = pinned `remaining_cycles`
//! - `rbp` / `rsp` = 16-byte aligned frame/stack pointer
//! - `rax`, `rcx`, `rdx`, `r10`, `r11` = dedicated emitter scratch registers
//! - `MXCSR` is never modified (ADR-0068 §1.3, ADR-0095 §5.4).

use std::collections::BTreeMap;

use crate::backend::{CompiledCode, EmitError};
use crate::context::{
    CTX_OFF_CYCLES_CONSUMED, CTX_OFF_EXIT_AUX, CTX_OFF_EXIT_CODE, CTX_OFF_GUEST_STATE,
    CTX_OFF_HELPERS, CTX_OFF_INSTRUCTIONS_RETIRED, CTX_OFF_NEXT_PC, CTX_OFF_REMAINING_CYCLES,
    ExitKind,
};
use crate::ir::{Cond, IrBlock, IrOp, LabelId, VReg, Width};
use crate::regalloc::{
    HostLocation, RegAllocPlan, TargetArch, TargetRegConfig, X64Abi, allocate_registers,
};

/// 64-bit x86-64 general-purpose hardware register.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum X64Reg {
    Rax = 0,
    Rcx = 1,
    Rdx = 2,
    Rbx = 3,
    Rsp = 4,
    Rbp = 5,
    Rsi = 6,
    Rdi = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
}

impl X64Reg {
    /// Converts a raw hardware register number (`0..=15`) into [`X64Reg`].
    #[must_use]
    pub const fn from_u8(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Rax),
            1 => Some(Self::Rcx),
            2 => Some(Self::Rdx),
            3 => Some(Self::Rbx),
            4 => Some(Self::Rsp),
            5 => Some(Self::Rbp),
            6 => Some(Self::Rsi),
            7 => Some(Self::Rdi),
            8 => Some(Self::R8),
            9 => Some(Self::R9),
            10 => Some(Self::R10),
            11 => Some(Self::R11),
            12 => Some(Self::R12),
            13 => Some(Self::R13),
            14 => Some(Self::R14),
            15 => Some(Self::R15),
            _ => None,
        }
    }

    #[must_use]
    pub const fn enc(self) -> u8 {
        self as u8
    }

    #[must_use]
    const fn low3(self) -> u8 {
        (self as u8) & 7
    }

    #[must_use]
    const fn hi(self) -> u8 {
        ((self as u8) >> 3) & 1
    }
}

/// x86-64 4-bit condition code (`cc` nibble for `Jcc`, `SETcc`, `CMOVcc`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum X64Cond {
    /// Unsigned `<` (`B`/`C`)
    B = 0x2,
    /// Unsigned `>=` (`AE`/`NC`)
    Ae = 0x3,
    /// Equal (`E`/`Z`)
    E = 0x4,
    /// Not equal (`NE`/`NZ`)
    Ne = 0x5,
    /// Unsigned `<=` (`BE`)
    Be = 0x6,
    /// Unsigned `>` (`A`)
    A = 0x7,
    /// Signed `<` (`L`)
    L = 0xC,
    /// Signed `>=` (`GE`)
    Ge = 0xD,
    /// Signed `<=` (`LE`)
    Le = 0xE,
    /// Signed `>` (`G`)
    G = 0xF,
}

impl From<Cond> for X64Cond {
    fn from(cond: Cond) -> Self {
        match cond {
            Cond::Eq => Self::E,
            Cond::Ne => Self::Ne,
            Cond::Ult => Self::B,
            Cond::Ule => Self::Be,
            Cond::Ugt => Self::A,
            Cond::Uge => Self::Ae,
            Cond::Slt => Self::L,
            Cond::Sle => Self::Le,
            Cond::Sgt => Self::G,
            Cond::Sge => Self::Ge,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Rel32Fixup {
    /// Byte offset of the 4-byte `rel32` immediate in `code`.
    disp_offset: usize,
    /// Byte offset immediately following the branch instruction.
    next_ip: usize,
    target: LabelId,
}

/// Deterministic x86-64 machine-code assembler with `rel32` label fixups.
#[derive(Clone, Debug, Default)]
pub struct X64Assembler {
    code: Vec<u8>,
    labels: BTreeMap<LabelId, usize>,
    fixups: Vec<Rel32Fixup>,
}

impl X64Assembler {
    /// Creates an empty assembler buffer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: BTreeMap::new(),
            fixups: Vec::new(),
        }
    }

    /// Current emitted byte offset.
    #[must_use]
    pub fn pos(&self) -> usize {
        self.code.len()
    }

    /// Binds `label` at the current byte offset.
    ///
    /// # Errors
    /// Returns [`EmitError::DuplicateLabel`] if `label` was already bound.
    pub fn bind_label(&mut self, label: LabelId) -> Result<(), EmitError> {
        if self.labels.contains_key(&label) {
            return Err(EmitError::DuplicateLabel(label));
        }
        self.labels.insert(label, self.code.len());
        Ok(())
    }

    /// Resolves all recorded `rel32` branch fixups and returns the finalized
    /// byte buffer.
    ///
    /// # Errors
    /// Returns [`EmitError::UndefinedLabel`] or [`EmitError::BranchOutOfRange`].
    pub fn finish(mut self) -> Result<Vec<u8>, EmitError> {
        if i32::try_from(self.code.len()).is_err() {
            return Err(EmitError::CodeTooLarge);
        }
        for fixup in &self.fixups {
            let Some(&target_off) = self.labels.get(&fixup.target) else {
                return Err(EmitError::UndefinedLabel(fixup.target));
            };
            let delta = i64::try_from(target_off)
                .ok()
                .zip(i64::try_from(fixup.next_ip).ok())
                .map_or(i64::MAX, |(t, n)| t - n);
            let rel32 = i32::try_from(delta).map_err(|_| EmitError::BranchOutOfRange {
                label: fixup.target,
                offset: delta,
            })?;
            let bytes = rel32.to_le_bytes();
            self.code[fixup.disp_offset..fixup.disp_offset + 4].copy_from_slice(&bytes);
        }
        Ok(self.code)
    }

    fn emit_u8(&mut self, b: u8) {
        self.code.push(b);
    }

    fn emit_i32(&mut self, v: i32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_u64(&mut self, v: u64) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_rex(&mut self, w: bool, r: u8, x: u8, b: u8, force: bool) {
        let rex = 0x40 | (u8::from(w) << 3) | ((r & 1) << 2) | ((x & 1) << 1) | (b & 1);
        if force || rex != 0x40 {
            self.emit_u8(rex);
        }
    }

    fn emit_modrm_reg(&mut self, reg: u8, rm: X64Reg) {
        self.emit_u8(0xC0 | ((reg & 7) << 3) | rm.low3());
    }

    /// Emits `ModRM` + optional SIB (`rsp`/`r12`) + displacement for `[base + disp]`.
    fn emit_modrm_mem(&mut self, reg_low3: u8, base: X64Reg, disp: i32) {
        let rm = base.low3();
        let (mod_bits, disp_mode) = if disp == 0 && rm != 5 {
            (0b00u8, 0u8)
        } else if i8::try_from(disp).is_ok() {
            (0b01u8, 1u8)
        } else {
            (0b10u8, 4u8)
        };
        self.emit_u8((mod_bits << 6) | ((reg_low3 & 7) << 3) | rm);
        if rm == 4 {
            // SIB: scale=0, index=4 (none), base=4 (rsp/r12).
            self.emit_u8(0x24);
        }
        match disp_mode {
            1 => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "disp verified to fit in i8 above"
                )]
                let d8 = (disp as i8) as u8;
                self.emit_u8(d8);
            }
            4 => self.emit_i32(disp),
            _ => {}
        }
    }

    /// `push r64`
    pub fn push(&mut self, reg: X64Reg) {
        self.emit_rex(false, 0, 0, reg.hi(), false);
        self.emit_u8(0x50 + reg.low3());
    }

    /// `pop r64`
    pub fn pop(&mut self, reg: X64Reg) {
        self.emit_rex(false, 0, 0, reg.hi(), false);
        self.emit_u8(0x58 + reg.low3());
    }

    /// `ret`
    pub fn ret(&mut self) {
        self.emit_u8(0xC3);
    }

    /// `int3` (`0xCC`)
    pub fn int3(&mut self) {
        self.emit_u8(0xCC);
    }

    /// `mov dst, src` (`W32` zero-extends into 64-bit `dst`).
    pub fn mov_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.emit_rex(width == Width::W64, src.hi(), 0, dst.hi(), false);
        self.emit_u8(0x89);
        self.emit_modrm_reg(src.low3(), dst);
    }

    /// Loads an arbitrary 64-bit constant into `dst` using the shortest exact
    /// x86-64 encoding (`xor r32,r32`, `mov r32,imm32`, `mov r64,imm32`, or
    /// `movabs r64,imm64`).
    pub fn mov_imm64(&mut self, dst: X64Reg, value: u64) {
        if value == 0 {
            self.xor_rr(Width::W32, dst, dst);
        } else if let Ok(v32) = u32::try_from(value) {
            self.emit_rex(false, 0, 0, dst.hi(), false);
            self.emit_u8(0xB8 + dst.low3());
            self.emit_u32(v32);
        } else if let Ok(s32) = {
            #[expect(
                clippy::cast_possible_wrap,
                reason = "checking whether u64 bit pattern is a sign-extended i32"
            )]
            let s64 = value as i64;
            i32::try_from(s64)
        } {
            self.emit_rex(true, 0, 0, dst.hi(), false);
            self.emit_u8(0xC7);
            self.emit_modrm_reg(0, dst);
            self.emit_i32(s32);
        } else {
            self.emit_rex(true, 0, 0, dst.hi(), false);
            self.emit_u8(0xB8 + dst.low3());
            self.emit_u64(value);
        }
    }

    /// `mov dst, [base + disp]` (`W32` zero-extends into 64-bit `dst`).
    pub fn load_mem(&mut self, width: Width, dst: X64Reg, base: X64Reg, disp: i32) {
        self.emit_rex(width == Width::W64, dst.hi(), 0, base.hi(), false);
        self.emit_u8(0x8B);
        self.emit_modrm_mem(dst.low3(), base, disp);
    }

    /// `mov [base + disp], src`
    pub fn store_mem(&mut self, width: Width, base: X64Reg, disp: i32, src: X64Reg) {
        self.emit_rex(width == Width::W64, src.hi(), 0, base.hi(), false);
        self.emit_u8(0x89);
        self.emit_modrm_mem(src.low3(), base, disp);
    }

    fn alu_rr(&mut self, opcode: u8, width: Width, dst: X64Reg, src: X64Reg) {
        self.emit_rex(width == Width::W64, src.hi(), 0, dst.hi(), false);
        self.emit_u8(opcode);
        self.emit_modrm_reg(src.low3(), dst);
    }

    /// `add dst, src`
    pub fn add_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.alu_rr(0x01, width, dst, src);
    }

    /// `sub dst, src`
    pub fn sub_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.alu_rr(0x29, width, dst, src);
    }

    /// `and dst, src`
    pub fn and_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.alu_rr(0x21, width, dst, src);
    }

    /// `or dst, src`
    pub fn or_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.alu_rr(0x09, width, dst, src);
    }

    /// `xor dst, src`
    pub fn xor_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.alu_rr(0x31, width, dst, src);
    }

    /// `cmp lhs, rhs` (computes `lhs - rhs` and sets `RFLAGS`).
    pub fn cmp_rr(&mut self, width: Width, lhs: X64Reg, rhs: X64Reg) {
        self.alu_rr(0x39, width, lhs, rhs);
    }

    /// `imul dst, src`
    pub fn imul_rr(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.emit_rex(width == Width::W64, dst.hi(), 0, src.hi(), false);
        self.emit_u8(0x0F);
        self.emit_u8(0xAF);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `neg dst`
    pub fn neg(&mut self, width: Width, dst: X64Reg) {
        self.emit_rex(width == Width::W64, 0, 0, dst.hi(), false);
        self.emit_u8(0xF7);
        self.emit_modrm_reg(3, dst);
    }

    /// `not dst`
    pub fn not(&mut self, width: Width, dst: X64Reg) {
        self.emit_rex(width == Width::W64, 0, 0, dst.hi(), false);
        self.emit_u8(0xF7);
        self.emit_modrm_reg(2, dst);
    }

    fn alu_r_imm32(&mut self, ext: u8, width: Width, dst: X64Reg, imm: i32) {
        self.emit_rex(width == Width::W64, 0, 0, dst.hi(), false);
        if let Ok(imm8) = i8::try_from(imm) {
            self.emit_u8(0x83);
            self.emit_modrm_reg(ext, dst);
            #[expect(clippy::cast_sign_loss, reason = "encoding two's-complement imm8 byte")]
            self.emit_u8(imm8 as u8);
        } else {
            self.emit_u8(0x81);
            self.emit_modrm_reg(ext, dst);
            self.emit_i32(imm);
        }
    }

    /// `add dst, imm32` (sign-extended for `W64`).
    pub fn add_ri(&mut self, width: Width, dst: X64Reg, imm: i32) {
        self.alu_r_imm32(0, width, dst, imm);
    }

    /// `sub dst, imm32` (sign-extended for `W64`).
    pub fn sub_ri(&mut self, width: Width, dst: X64Reg, imm: i32) {
        self.alu_r_imm32(5, width, dst, imm);
    }

    /// `cmp lhs, imm32` (sign-extended for `W64`).
    pub fn cmp_ri(&mut self, width: Width, lhs: X64Reg, imm: i32) {
        self.alu_r_imm32(7, width, lhs, imm);
    }

    /// `shl/shr/sar dst, cl` (`ext`: 4=shl, 5=shr, 7=sar).
    fn shift_cl(&mut self, ext: u8, width: Width, dst: X64Reg) {
        self.emit_rex(width == Width::W64, 0, 0, dst.hi(), false);
        self.emit_u8(0xD3);
        self.emit_modrm_reg(ext, dst);
    }

    pub fn shl_cl(&mut self, width: Width, dst: X64Reg) {
        self.shift_cl(4, width, dst);
    }

    pub fn shr_cl(&mut self, width: Width, dst: X64Reg) {
        self.shift_cl(5, width, dst);
    }

    pub fn sar_cl(&mut self, width: Width, dst: X64Reg) {
        self.shift_cl(7, width, dst);
    }

    /// `shl/shr/sar dst, imm8` (`ext`: 4=shl, 5=shr, 7=sar).
    fn shift_imm(&mut self, ext: u8, width: Width, dst: X64Reg, imm: u8) {
        self.emit_rex(width == Width::W64, 0, 0, dst.hi(), false);
        self.emit_u8(0xC1);
        self.emit_modrm_reg(ext, dst);
        self.emit_u8(imm & width.shift_mask());
    }

    pub fn shl_imm(&mut self, width: Width, dst: X64Reg, imm: u8) {
        self.shift_imm(4, width, dst, imm);
    }

    pub fn shr_imm(&mut self, width: Width, dst: X64Reg, imm: u8) {
        self.shift_imm(5, width, dst, imm);
    }

    pub fn sar_imm(&mut self, width: Width, dst: X64Reg, imm: u8) {
        self.shift_imm(7, width, dst, imm);
    }

    /// `movzx dst32, src8` (zero-extends low 8 bits to 64 bits).
    pub fn movzx_r32_r8(&mut self, dst: X64Reg, src: X64Reg) {
        // REX is mandatory when src is spl/bpl/sil/dil (encodings 4..=7).
        self.emit_rex(false, dst.hi(), 0, src.hi(), src.enc() >= 4);
        self.emit_u8(0x0F);
        self.emit_u8(0xB6);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `movzx dst32, src16` (zero-extends low 16 bits to 64 bits).
    pub fn movzx_r32_r16(&mut self, dst: X64Reg, src: X64Reg) {
        self.emit_rex(false, dst.hi(), 0, src.hi(), false);
        self.emit_u8(0x0F);
        self.emit_u8(0xB7);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `movsx dst, src8` (`W32` zero-extends upper 32 bits; `W64` sign-extends to 64).
    pub fn movsx_r_r8(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.emit_rex(width == Width::W64, dst.hi(), 0, src.hi(), src.enc() >= 4);
        self.emit_u8(0x0F);
        self.emit_u8(0xBE);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `movsx dst, src16`
    pub fn movsx_r_r16(&mut self, width: Width, dst: X64Reg, src: X64Reg) {
        self.emit_rex(width == Width::W64, dst.hi(), 0, src.hi(), false);
        self.emit_u8(0x0F);
        self.emit_u8(0xBF);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `movsxd dst64, src32`
    pub fn movsxd(&mut self, dst: X64Reg, src: X64Reg) {
        self.emit_rex(true, dst.hi(), 0, src.hi(), false);
        self.emit_u8(0x63);
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `setcc dst8`
    pub fn setcc(&mut self, cond: X64Cond, dst: X64Reg) {
        self.emit_rex(false, 0, 0, dst.hi(), dst.enc() >= 4);
        self.emit_u8(0x0F);
        self.emit_u8(0x90 | (cond as u8));
        self.emit_modrm_reg(0, dst);
    }

    /// `cmovcc dst64, src64`
    pub fn cmovcc_r64(&mut self, cond: X64Cond, dst: X64Reg, src: X64Reg) {
        self.emit_rex(true, dst.hi(), 0, src.hi(), false);
        self.emit_u8(0x0F);
        self.emit_u8(0x40 | (cond as u8));
        self.emit_modrm_reg(dst.low3(), src);
    }

    /// `jmp rel32` to `target`.
    pub fn jmp(&mut self, target: LabelId) {
        self.emit_u8(0xE9);
        let disp_offset = self.code.len();
        self.emit_i32(0);
        let next_ip = self.code.len();
        self.fixups.push(Rel32Fixup {
            disp_offset,
            next_ip,
            target,
        });
    }

    /// `jcc rel32` to `target`.
    pub fn jcc(&mut self, cond: X64Cond, target: LabelId) {
        self.emit_u8(0x0F);
        self.emit_u8(0x80 | (cond as u8));
        let disp_offset = self.code.len();
        self.emit_i32(0);
        let next_ip = self.code.len();
        self.fixups.push(Rel32Fixup {
            disp_offset,
            next_ip,
            target,
        });
    }

    /// `call reg` (indirect C-ABI call).
    pub fn call_reg(&mut self, target: X64Reg) {
        self.emit_rex(false, 0, 0, target.hi(), false);
        self.emit_u8(0xFF);
        self.emit_modrm_reg(2, target);
    }
}

/// Converts small constant `BlockContext`/`HelperTable` byte offsets (`<= 96`)
/// into signed x86-64 displacements (MSRV 1.85 compatible).
const fn ctx_disp(offset: u32) -> i32 {
    #[expect(
        clippy::cast_possible_wrap,
        reason = "BlockContext and HelperTable field offsets are small compile-time constants (<= 96)"
    )]
    {
        offset as i32
    }
}

/// Pinned registers for x86-64 lowering (ADR-0095 §5.4).
const CTX_REG: X64Reg = X64Reg::R12;
const CYCLES_REG: X64Reg = X64Reg::R13;
const SCRATCH0: X64Reg = X64Reg::Rax;
const SCRATCH1: X64Reg = X64Reg::Rdx;
const SCRATCH2: X64Reg = X64Reg::R10;
const SCRATCH3: X64Reg = X64Reg::R11;

struct X64Lowerer<'a> {
    asm: X64Assembler,
    abi: X64Abi,
    plan: &'a RegAllocPlan,
    shadow_bytes: i32,
    epilogue_label: LabelId,
    next_internal_label: u32,
    budget_stubs: Vec<(LabelId, u64)>,
}

impl<'a> X64Lowerer<'a> {
    fn new(abi: X64Abi, plan: &'a RegAllocPlan, user_label_count: u32) -> Self {
        let epilogue_label = LabelId(user_label_count);
        let shadow_bytes = match abi {
            X64Abi::SysV => 0,
            X64Abi::Win64 => 32,
        };
        Self {
            asm: X64Assembler::new(),
            abi,
            plan,
            shadow_bytes,
            epilogue_label,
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

    fn spill_offset(&self, slot: u32) -> Result<i32, EmitError> {
        let byte_off = u64::from(slot)
            .checked_mul(8)
            .and_then(|v| v.checked_add(u64::from(self.shadow_bytes.unsigned_abs())))
            .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
        i32::try_from(byte_off).map_err(|_| EmitError::FrameTooLarge { bytes: byte_off })
    }

    fn load_vreg(&mut self, dst: X64Reg, vreg: VReg) -> Result<(), EmitError> {
        let loc = self.plan.location(vreg).unwrap_or(HostLocation::Reg(0));
        match loc {
            HostLocation::Reg(r) => {
                let src = X64Reg::from_u8(r).ok_or(EmitError::CodeTooLarge)?;
                if dst != src {
                    self.asm.mov_rr(Width::W64, dst, src);
                }
            }
            HostLocation::Spill(slot) => {
                let off = self.spill_offset(slot)?;
                self.asm.load_mem(Width::W64, dst, X64Reg::Rsp, off);
            }
        }
        Ok(())
    }

    fn store_vreg(&mut self, vreg: VReg, src: X64Reg) -> Result<(), EmitError> {
        let Some(loc) = self.plan.location(vreg) else {
            return Ok(());
        };
        match loc {
            HostLocation::Reg(r) => {
                let dst = X64Reg::from_u8(r).ok_or(EmitError::CodeTooLarge)?;
                if dst != src {
                    self.asm.mov_rr(Width::W64, dst, src);
                }
            }
            HostLocation::Spill(slot) => {
                let off = self.spill_offset(slot)?;
                self.asm.store_mem(Width::W64, X64Reg::Rsp, off, src);
            }
        }
        Ok(())
    }

    fn emit_exit_sequence(&mut self, kind: ExitKind, aux: u64) {
        // Expects `next_pc` already loaded in SCRATCH2 (R10).
        self.asm.store_mem(
            Width::W64,
            CTX_REG,
            ctx_disp(CTX_OFF_REMAINING_CYCLES),
            CYCLES_REG,
        );
        self.asm
            .store_mem(Width::W64, CTX_REG, ctx_disp(CTX_OFF_NEXT_PC), SCRATCH2);
        self.asm.mov_imm64(SCRATCH3, aux);
        self.asm
            .store_mem(Width::W64, CTX_REG, ctx_disp(CTX_OFF_EXIT_AUX), SCRATCH3);
        self.asm.mov_imm64(SCRATCH0, u64::from(kind.as_u32()));
        self.asm
            .store_mem(Width::W32, CTX_REG, ctx_disp(CTX_OFF_EXIT_CODE), SCRATCH0);
        self.asm.jmp(self.epilogue_label);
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
                self.asm.add_rr(width, SCRATCH0, SCRATCH1);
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
                self.asm.sub_rr(width, SCRATCH0, SCRATCH1);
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
                self.asm.imul_rr(width, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Neg { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.neg(width, SCRATCH0);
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
                self.asm.and_rr(width, SCRATCH0, SCRATCH1);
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
                self.asm.or_rr(width, SCRATCH0, SCRATCH1);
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
                self.asm.xor_rr(width, SCRATCH0, SCRATCH1);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Not { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.not(width, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Shl {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(X64Reg::Rcx, amount)?;
                self.asm.shl_cl(width, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Lsr {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(X64Reg::Rcx, amount)?;
                self.asm.shr_cl(width, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Asr {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                self.load_vreg(X64Reg::Rcx, amount)?;
                self.asm.sar_cl(width, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::ShlImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                let amt = amount & width.shift_mask();
                if amt == 0 {
                    if width == Width::W32 {
                        self.asm.mov_rr(Width::W32, SCRATCH0, SCRATCH0);
                    }
                } else {
                    self.asm.shl_imm(width, SCRATCH0, amt);
                }
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::LsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                let amt = amount & width.shift_mask();
                if amt == 0 {
                    if width == Width::W32 {
                        self.asm.mov_rr(Width::W32, SCRATCH0, SCRATCH0);
                    }
                } else {
                    self.asm.shr_imm(width, SCRATCH0, amt);
                }
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::AsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                self.load_vreg(SCRATCH0, src)?;
                let amt = amount & width.shift_mask();
                if amt == 0 {
                    if width == Width::W32 {
                        self.asm.mov_rr(Width::W32, SCRATCH0, SCRATCH0);
                    }
                } else {
                    self.asm.sar_imm(width, SCRATCH0, amt);
                }
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext8 { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.movsx_r_r8(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext16 { width, dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.movsx_r_r16(width, SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Sext32 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.movsxd(SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Zext8 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.movzx_r32_r8(SCRATCH0, SCRATCH0);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::Zext16 { dst, src } => {
                self.load_vreg(SCRATCH0, src)?;
                self.asm.movzx_r32_r16(SCRATCH0, SCRATCH0);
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
                self.asm.setcc(X64Cond::from(cond), SCRATCH0);
                self.asm.movzx_r32_r8(SCRATCH0, SCRATCH0);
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
                // `mov` preserves RFLAGS on x86-64.
                self.load_vreg(SCRATCH2, if_false)?;
                self.load_vreg(SCRATCH3, if_true)?;
                self.asm.cmovcc_r64(X64Cond::from(cond), SCRATCH2, SCRATCH3);
                self.store_vreg(dst, SCRATCH2)?;
            }
            IrOp::Label(label) => {
                self.asm.bind_label(label)?;
            }
            IrOp::Jump { target } => {
                self.asm.jmp(target);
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
                self.asm.jcc(X64Cond::from(cond), target);
            }
            IrOp::LoadGuest32 { dst, offset } => {
                let off = i32::try_from(offset).map_err(|_| EmitError::ImmediateOutOfRange {
                    value: i64::from(offset),
                })?;
                self.asm
                    .load_mem(Width::W64, SCRATCH2, CTX_REG, ctx_disp(CTX_OFF_GUEST_STATE));
                self.asm.load_mem(Width::W32, SCRATCH0, SCRATCH2, off);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::LoadGuest64 { dst, offset } => {
                let off = i32::try_from(offset).map_err(|_| EmitError::ImmediateOutOfRange {
                    value: i64::from(offset),
                })?;
                self.asm
                    .load_mem(Width::W64, SCRATCH2, CTX_REG, ctx_disp(CTX_OFF_GUEST_STATE));
                self.asm.load_mem(Width::W64, SCRATCH0, SCRATCH2, off);
                self.store_vreg(dst, SCRATCH0)?;
            }
            IrOp::StoreGuest32 { offset, src } => {
                let off = i32::try_from(offset).map_err(|_| EmitError::ImmediateOutOfRange {
                    value: i64::from(offset),
                })?;
                self.asm
                    .load_mem(Width::W64, SCRATCH2, CTX_REG, ctx_disp(CTX_OFF_GUEST_STATE));
                self.load_vreg(SCRATCH0, src)?;
                self.asm.store_mem(Width::W32, SCRATCH2, off, SCRATCH0);
            }
            IrOp::StoreGuest64 { offset, src } => {
                let off = i32::try_from(offset).map_err(|_| EmitError::ImmediateOutOfRange {
                    value: i64::from(offset),
                })?;
                self.asm
                    .load_mem(Width::W64, SCRATCH2, CTX_REG, ctx_disp(CTX_OFF_GUEST_STATE));
                self.load_vreg(SCRATCH0, src)?;
                self.asm.store_mem(Width::W64, SCRATCH2, off, SCRATCH0);
            }
            IrOp::SubCycles {
                cycles,
                instructions,
            } => {
                if cycles > 0 {
                    if let Ok(c32) = i32::try_from(cycles) {
                        self.asm.sub_ri(Width::W64, CYCLES_REG, c32);
                        self.asm.load_mem(
                            Width::W64,
                            SCRATCH0,
                            CTX_REG,
                            ctx_disp(CTX_OFF_CYCLES_CONSUMED),
                        );
                        self.asm.add_ri(Width::W64, SCRATCH0, c32);
                        self.asm.store_mem(
                            Width::W64,
                            CTX_REG,
                            ctx_disp(CTX_OFF_CYCLES_CONSUMED),
                            SCRATCH0,
                        );
                    } else {
                        self.asm.mov_imm64(SCRATCH1, u64::from(cycles));
                        self.asm.sub_rr(Width::W64, CYCLES_REG, SCRATCH1);
                        self.asm.load_mem(
                            Width::W64,
                            SCRATCH0,
                            CTX_REG,
                            ctx_disp(CTX_OFF_CYCLES_CONSUMED),
                        );
                        self.asm.add_rr(Width::W64, SCRATCH0, SCRATCH1);
                        self.asm.store_mem(
                            Width::W64,
                            CTX_REG,
                            ctx_disp(CTX_OFF_CYCLES_CONSUMED),
                            SCRATCH0,
                        );
                    }
                }
                if instructions > 0 {
                    self.asm.load_mem(
                        Width::W32,
                        SCRATCH0,
                        CTX_REG,
                        ctx_disp(CTX_OFF_INSTRUCTIONS_RETIRED),
                    );
                    self.asm.mov_imm64(SCRATCH1, u64::from(instructions));
                    self.asm.add_rr(Width::W32, SCRATCH0, SCRATCH1);
                    self.asm.store_mem(
                        Width::W32,
                        CTX_REG,
                        ctx_disp(CTX_OFF_INSTRUCTIONS_RETIRED),
                        SCRATCH0,
                    );
                }
            }
            IrOp::CheckBudget {
                min_cycles,
                exit_pc,
            } => {
                let stub_label = self.alloc_internal_label()?;
                if let Ok(m32) = i32::try_from(min_cycles) {
                    self.asm.cmp_ri(Width::W64, CYCLES_REG, m32);
                } else {
                    self.asm.mov_imm64(SCRATCH0, u64::from(min_cycles));
                    self.asm.cmp_rr(Width::W64, CYCLES_REG, SCRATCH0);
                }
                self.asm.jcc(X64Cond::B, stub_label);
                self.budget_stubs.push((stub_label, exit_pc));
            }
            IrOp::CallHelper { helper, dst, args } => {
                // Stage all three arguments into non-argument scratch regs
                // (rax, r10, r11) before populating ABI argument registers so
                // there are zero parallel-move hazards under either SysV or Win64.
                self.load_vreg(SCRATCH0, args[0])?;
                self.load_vreg(SCRATCH2, args[1])?;
                self.load_vreg(SCRATCH3, args[2])?;

                match self.abi {
                    X64Abi::SysV => {
                        self.asm.mov_rr(Width::W64, X64Reg::Rdi, CTX_REG);
                        self.asm.mov_rr(Width::W64, X64Reg::Rsi, SCRATCH0);
                        self.asm.mov_rr(Width::W64, X64Reg::Rdx, SCRATCH2);
                        self.asm.mov_rr(Width::W64, X64Reg::Rcx, SCRATCH3);
                    }
                    X64Abi::Win64 => {
                        self.asm.mov_rr(Width::W64, X64Reg::Rcx, CTX_REG);
                        self.asm.mov_rr(Width::W64, X64Reg::Rdx, SCRATCH0);
                        self.asm.mov_rr(Width::W64, X64Reg::R8, SCRATCH2);
                        self.asm.mov_rr(Width::W64, X64Reg::R9, SCRATCH3);
                    }
                }

                // Flush pinned remaining_cycles so the helper sees exact budget.
                self.asm.store_mem(
                    Width::W64,
                    CTX_REG,
                    ctx_disp(CTX_OFF_REMAINING_CYCLES),
                    CYCLES_REG,
                );

                // Load helper function pointer from `ctx.helpers->entries[helper]`.
                self.asm
                    .load_mem(Width::W64, SCRATCH0, CTX_REG, ctx_disp(CTX_OFF_HELPERS));
                self.asm.load_mem(
                    Width::W64,
                    SCRATCH0,
                    SCRATCH0,
                    ctx_disp(helper.table_byte_offset()),
                );
                self.asm.call_reg(SCRATCH0);

                // Reload remaining_cycles in case the helper adjusted wait-states.
                self.asm.load_mem(
                    Width::W64,
                    CYCLES_REG,
                    CTX_REG,
                    ctx_disp(CTX_OFF_REMAINING_CYCLES),
                );

                if let Some(d) = dst {
                    self.store_vreg(d, SCRATCH0)?;
                }
            }
            IrOp::Exit { kind, next_pc, aux } => {
                self.asm.mov_imm64(SCRATCH2, next_pc);
                self.emit_exit_sequence(kind, aux);
            }
            IrOp::ExitDynamic { kind, next_pc, aux } => {
                self.load_vreg(SCRATCH2, next_pc)?;
                self.emit_exit_sequence(kind, aux);
            }
        }
        Ok(())
    }
}

/// Maximum single-instruction stack allocation (`sub rsp, N`) allowed without
/// OS stack guard-page probing (one 4 KiB Windows stack guard page).
pub const MAX_STACK_FRAME_BYTES: u64 = 4096;

/// Compiles `block` into deterministic x86-64 machine code for `abi` (`K-04`).
///
/// # Errors
/// Returns [`EmitError`] if IR validation, register allocation, frame layout,
/// or branch fixup fails.
pub fn compile_x86_64(block: &IrBlock, abi: X64Abi) -> Result<CompiledCode, EmitError> {
    block.validate()?;
    let config = TargetRegConfig::x86_64(abi);
    let plan = allocate_registers(block, config)?;

    let mut lower = X64Lowerer::new(abi, &plan, block.label_count());

    // Resolve saved extra callee-saved registers in deterministic order.
    let mut saved_extra: Vec<X64Reg> = Vec::with_capacity(plan.used_callee_saved.len());
    for &r in &plan.used_callee_saved {
        let reg = X64Reg::from_u8(r).ok_or(EmitError::CodeTooLarge)?;
        saved_extra.push(reg);
    }

    // Frame layout and 16-byte ABI stack alignment:
    // - On function entry, `call` pushed an 8-byte return address, so `rsp % 16 == 8`.
    // - Prologue pushes `rbp`, `r12`, `r13`, and `saved_extra` (`3 + saved_extra.len()` pushes).
    // - Total bytes decremented from caller's 16-byte-aligned `rsp` before `sub rsp` is
    //   `entry_and_pushes = (1 + 3 + saved_extra.len()) * 8`.
    let pushed_bytes = u64::try_from(3usize + saved_extra.len())
        .map_err(|_| EmitError::FrameTooLarge { bytes: u64::MAX })?
        .checked_mul(8)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let entry_and_pushes = 8u64
        .checked_add(pushed_bytes)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let spill_bytes = u64::from(plan.spill_slots)
        .checked_mul(8)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let shadow_bytes = match abi {
        X64Abi::SysV => 0u64,
        X64Abi::Win64 => 32u64,
    };
    let min_sub = spill_bytes
        .checked_add(shadow_bytes)
        .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?;
    let rem = (entry_and_pushes + min_sub) % 16;
    let sub_rsp_u64 = if rem == 0 {
        min_sub
    } else {
        min_sub
            .checked_add(16 - rem)
            .ok_or(EmitError::FrameTooLarge { bytes: u64::MAX })?
    };
    debug_assert_eq!((entry_and_pushes + sub_rsp_u64) % 16, 0);
    if sub_rsp_u64 > MAX_STACK_FRAME_BYTES {
        return Err(EmitError::FrameTooLarge { bytes: sub_rsp_u64 });
    }
    let sub_rsp =
        i32::try_from(sub_rsp_u64).map_err(|_| EmitError::FrameTooLarge { bytes: sub_rsp_u64 })?;

    // --- Prologue ---
    lower.asm.push(X64Reg::Rbp);
    lower.asm.mov_rr(Width::W64, X64Reg::Rbp, X64Reg::Rsp);
    lower.asm.push(CTX_REG);
    lower.asm.push(CYCLES_REG);
    for &reg in &saved_extra {
        lower.asm.push(reg);
    }
    if sub_rsp > 0 {
        lower.asm.sub_ri(Width::W64, X64Reg::Rsp, sub_rsp);
    }

    // Pin incoming BlockContext* (`rdi` on SysV, `rcx` on Win64) into `r12`.
    let arg0 = match abi {
        X64Abi::SysV => X64Reg::Rdi,
        X64Abi::Win64 => X64Reg::Rcx,
    };
    lower.asm.mov_rr(Width::W64, CTX_REG, arg0);
    lower.asm.load_mem(
        Width::W64,
        CYCLES_REG,
        CTX_REG,
        ctx_disp(CTX_OFF_REMAINING_CYCLES),
    );

    // --- Body ---
    for &op in block.ops() {
        lower.lower_op(op)?;
    }

    // --- Cold CheckBudget exit stubs ---
    let stubs = core::mem::take(&mut lower.budget_stubs);
    for (stub_label, exit_pc) in stubs {
        lower.asm.bind_label(stub_label)?;
        lower.asm.mov_imm64(SCRATCH2, exit_pc);
        lower.emit_exit_sequence(ExitKind::BudgetExhausted, 0);
    }

    // --- Shared Epilogue ---
    lower.asm.bind_label(lower.epilogue_label)?;
    if sub_rsp > 0 {
        lower.asm.add_ri(Width::W64, X64Reg::Rsp, sub_rsp);
    }
    for &reg in saved_extra.iter().rev() {
        lower.asm.pop(reg);
    }
    lower.asm.pop(CYCLES_REG);
    lower.asm.pop(CTX_REG);
    lower.asm.pop(X64Reg::Rbp);
    lower.asm.ret();

    let bytes = lower.asm.finish()?;
    Ok(CompiledCode {
        arch: TargetArch::X86_64,
        bytes,
        plan,
    })
}
