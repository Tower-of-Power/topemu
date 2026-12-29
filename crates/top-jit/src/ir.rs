// SPDX-License-Identifier: MPL-2.0
//! Processor-neutral block intermediate representation (IR) for Foundation B
//! recompilers (`PERF-05` SH-4, ARM, VR4300, ...).
//!
//! # Semantics
//!
//! - Every [`VReg`] holds a 64-bit unsigned value.
//! - Operations parameterized by [`Width::W32`] operate on the low 32 bits of
//!   their operands and **zero-extend** the 32-bit result into the 64-bit
//!   destination register. Both x86-64 32-bit instructions and ARM64 `W`
//!   instructions uphold this zero-extension natively with zero extra masking.
//! - Shift amounts are masked modulo operand bit-width (`& 31` for `W32`,
//!   `& 63` for `W64`), matching x86-64, ARM64, and Rust `wrapping_shl/shr`.
//! - `LoadGuest32/64` and `StoreGuest32/64` access little-endian values at a
//!   byte offset from `BlockContext::guest_state`.
//! - Every valid [`IrBlock`] ends with an unconditional terminator
//!   ([`IrOp::Exit`], [`IrOp::ExitDynamic`], or [`IrOp::Jump`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::context::{ExitKind, HelperId};

/// Virtual register identifier within an [`IrBlock`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct VReg(pub u16);

impl VReg {
    /// Returns the numeric index of this virtual register.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Block-local branch target label identifier.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LabelId(pub u32);

/// Integer operation width.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Width {
    /// 32-bit operation whose result is zero-extended into the 64-bit `VReg`.
    W32,
    /// Full 64-bit operation.
    W64,
}

impl Width {
    /// Shift mask for this width (`31` for `W32`, `63` for `W64`).
    #[must_use]
    pub const fn shift_mask(self) -> u8 {
        match self {
            Self::W32 => 31,
            Self::W64 => 63,
        }
    }
}

/// Integer comparison predicate shared by `Cmp`, `Select`, and `CondBranch`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Cond {
    /// `lhs == rhs`
    Eq,
    /// `lhs != rhs`
    Ne,
    /// Unsigned `lhs < rhs`
    Ult,
    /// Unsigned `lhs <= rhs`
    Ule,
    /// Unsigned `lhs > rhs`
    Ugt,
    /// Unsigned `lhs >= rhs`
    Uge,
    /// Signed `lhs < rhs`
    Slt,
    /// Signed `lhs <= rhs`
    Sle,
    /// Signed `lhs > rhs`
    Sgt,
    /// Signed `lhs >= rhs`
    Sge,
}

/// One instruction in an [`IrBlock`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrOp {
    /// Load a 64-bit constant into `dst`.
    MovImm { dst: VReg, value: u64 },
    /// Register-to-register move (`W32` zero-extends low 32 bits; `W64` copies all 64 bits).
    Mov { width: Width, dst: VReg, src: VReg },

    /// Wrapping integer addition.
    Add {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Wrapping integer subtraction (`lhs - rhs`).
    Sub {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Wrapping low-half integer multiplication (`lhs * rhs`).
    Mul {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Two's-complement negation (`0 - src`).
    Neg { width: Width, dst: VReg, src: VReg },

    /// Bitwise AND.
    And {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Bitwise OR.
    Or {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Bitwise XOR.
    Xor {
        width: Width,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Bitwise NOT (`!src`, zero-extended for `W32`).
    Not { width: Width, dst: VReg, src: VReg },

    /// Logical shift left by register amount (masked by width).
    Shl {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: VReg,
    },
    /// Logical shift right by register amount (masked by width).
    Lsr {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: VReg,
    },
    /// Arithmetic shift right by register amount (masked by width).
    Asr {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: VReg,
    },

    /// Logical shift left by immediate amount (masked by width).
    ShlImm {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: u8,
    },
    /// Logical shift right by immediate amount (masked by width).
    LsrImm {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: u8,
    },
    /// Arithmetic shift right by immediate amount (masked by width).
    AsrImm {
        width: Width,
        dst: VReg,
        src: VReg,
        amount: u8,
    },

    /// Sign-extend low 8 bits to `width` (`W32` zero-extends upper 32 bits).
    Sext8 { width: Width, dst: VReg, src: VReg },
    /// Sign-extend low 16 bits to `width` (`W32` zero-extends upper 32 bits).
    Sext16 { width: Width, dst: VReg, src: VReg },
    /// Sign-extend low 32 bits to 64 bits.
    Sext32 { dst: VReg, src: VReg },

    /// Zero-extend low 8 bits to 64 bits.
    Zext8 { dst: VReg, src: VReg },
    /// Zero-extend low 16 bits to 64 bits.
    Zext16 { dst: VReg, src: VReg },
    /// Zero-extend low 32 bits to 64 bits.
    Zext32 { dst: VReg, src: VReg },

    /// Compare `lhs` and `rhs` at `width`; sets `dst = 1` if `cond` holds, else `0`.
    Cmp {
        width: Width,
        cond: Cond,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// Compare `lhs` and `rhs` at `width`; sets `dst = if_true` if `cond` holds, else `if_false`.
    Select {
        width: Width,
        cond: Cond,
        dst: VReg,
        lhs: VReg,
        rhs: VReg,
        if_true: VReg,
        if_false: VReg,
    },

    /// Bind a local branch target label at the current position.
    Label(LabelId),
    /// Unconditional branch to `target`.
    Jump { target: LabelId },
    /// Conditional branch to `target` if `lhs <cond> rhs` at `width`.
    CondBranch {
        width: Width,
        cond: Cond,
        lhs: VReg,
        rhs: VReg,
        target: LabelId,
    },

    /// Load a 32-bit little-endian value from `BlockContext::guest_state + offset`,
    /// zero-extended into `dst`.
    LoadGuest32 { dst: VReg, offset: u32 },
    /// Load a 64-bit little-endian value from `BlockContext::guest_state + offset`.
    LoadGuest64 { dst: VReg, offset: u32 },
    /// Store the low 32 bits of `src` to `BlockContext::guest_state + offset`.
    StoreGuest32 { offset: u32, src: VReg },
    /// Store all 64 bits of `src` to `BlockContext::guest_state + offset`.
    StoreGuest64 { offset: u32, src: VReg },

    /// Subtract `cycles` from the pinned remaining-cycle counter and accumulate
    /// `cycles` into `cycles_consumed` and `instructions` into `instructions_retired`.
    SubCycles { cycles: u32, instructions: u32 },
    /// If the pinned remaining-cycle counter is strictly less than `min_cycles`,
    /// exit immediately with [`ExitKind::BudgetExhausted`] and `next_pc = exit_pc`.
    CheckBudget { min_cycles: u32, exit_pc: u64 },

    /// Invoke a C-ABI slow-path helper `helper(ctx, args[0], args[1], args[2])`.
    /// Flushes the pinned remaining-cycle register to `BlockContext` before the
    /// call and reloads it afterward.
    CallHelper {
        helper: HelperId,
        dst: Option<VReg>,
        args: [VReg; 3],
    },

    /// Terminate the block with a statically known `next_pc`.
    Exit {
        kind: ExitKind,
        next_pc: u64,
        aux: u64,
    },
    /// Terminate the block with a dynamically computed `next_pc` (for indirect
    /// branches such as `JMP @Rm`, `RTS`, `BX`, `JR`).
    ExitDynamic {
        kind: ExitKind,
        next_pc: VReg,
        aux: u64,
    },
}

impl IrOp {
    /// Returns the virtual register defined (written) by this instruction, if any.
    #[must_use]
    pub const fn def(&self) -> Option<VReg> {
        match *self {
            Self::MovImm { dst, .. }
            | Self::Mov { dst, .. }
            | Self::Add { dst, .. }
            | Self::Sub { dst, .. }
            | Self::Mul { dst, .. }
            | Self::Neg { dst, .. }
            | Self::And { dst, .. }
            | Self::Or { dst, .. }
            | Self::Xor { dst, .. }
            | Self::Not { dst, .. }
            | Self::Shl { dst, .. }
            | Self::Lsr { dst, .. }
            | Self::Asr { dst, .. }
            | Self::ShlImm { dst, .. }
            | Self::LsrImm { dst, .. }
            | Self::AsrImm { dst, .. }
            | Self::Sext8 { dst, .. }
            | Self::Sext16 { dst, .. }
            | Self::Sext32 { dst, .. }
            | Self::Zext8 { dst, .. }
            | Self::Zext16 { dst, .. }
            | Self::Zext32 { dst, .. }
            | Self::Cmp { dst, .. }
            | Self::Select { dst, .. }
            | Self::LoadGuest32 { dst, .. }
            | Self::LoadGuest64 { dst, .. } => Some(dst),
            Self::CallHelper { dst, .. } => dst,
            Self::Label(_)
            | Self::Jump { .. }
            | Self::CondBranch { .. }
            | Self::StoreGuest32 { .. }
            | Self::StoreGuest64 { .. }
            | Self::SubCycles { .. }
            | Self::CheckBudget { .. }
            | Self::Exit { .. }
            | Self::ExitDynamic { .. } => None,
        }
    }

    /// Calls `f` for every virtual register read by this instruction.
    pub fn for_each_use(&self, mut f: impl FnMut(VReg)) {
        match *self {
            Self::MovImm { .. }
            | Self::Label(_)
            | Self::Jump { .. }
            | Self::LoadGuest32 { .. }
            | Self::LoadGuest64 { .. }
            | Self::SubCycles { .. }
            | Self::CheckBudget { .. }
            | Self::Exit { .. } => {}
            Self::Mov { src, .. }
            | Self::Neg { src, .. }
            | Self::Not { src, .. }
            | Self::ShlImm { src, .. }
            | Self::LsrImm { src, .. }
            | Self::AsrImm { src, .. }
            | Self::Sext8 { src, .. }
            | Self::Sext16 { src, .. }
            | Self::Sext32 { src, .. }
            | Self::Zext8 { src, .. }
            | Self::Zext16 { src, .. }
            | Self::Zext32 { src, .. }
            | Self::StoreGuest32 { src, .. }
            | Self::StoreGuest64 { src, .. } => f(src),
            Self::ExitDynamic { next_pc, .. } => f(next_pc),
            Self::Add { lhs, rhs, .. }
            | Self::Sub { lhs, rhs, .. }
            | Self::Mul { lhs, rhs, .. }
            | Self::And { lhs, rhs, .. }
            | Self::Or { lhs, rhs, .. }
            | Self::Xor { lhs, rhs, .. }
            | Self::Cmp { lhs, rhs, .. }
            | Self::CondBranch { lhs, rhs, .. } => {
                f(lhs);
                f(rhs);
            }
            Self::Shl { src, amount, .. }
            | Self::Lsr { src, amount, .. }
            | Self::Asr { src, amount, .. } => {
                f(src);
                f(amount);
            }
            Self::Select {
                lhs,
                rhs,
                if_true,
                if_false,
                ..
            } => {
                f(lhs);
                f(rhs);
                f(if_true);
                f(if_false);
            }
            Self::CallHelper { args, .. } => {
                f(args[0]);
                f(args[1]);
                f(args[2]);
            }
        }
    }

    /// Returns `true` if control flow never falls through to the next op.
    #[must_use]
    pub const fn is_unconditional_terminator(&self) -> bool {
        matches!(
            self,
            Self::Exit { .. } | Self::ExitDynamic { .. } | Self::Jump { .. }
        )
    }
}

/// Structural validation failure on an [`IrBlock`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrValidateError {
    /// Block contains zero instructions.
    EmptyBlock,
    /// Block does not end with an unconditional terminator (`Exit`, `ExitDynamic`, `Jump`).
    MissingTerminator,
    /// Instruction references a `VReg` outside `0..vreg_count`.
    VRegOutOfRange { op_index: usize, reg: VReg },
    /// Instruction reads a `VReg` that is not definitely defined on all incoming paths.
    UndefinedVReg { op_index: usize, reg: VReg },
    /// Instruction references a `LabelId` outside `0..label_count`.
    LabelOutOfRange { op_index: usize, label: LabelId },
    /// Label was bound more than once.
    DuplicateLabel(LabelId),
    /// Branch references a label that is never bound in the block.
    UndefinedLabel { op_index: usize, label: LabelId },
    /// Guest state offset exceeds `i32::MAX as u32`.
    GuestOffsetOutOfRange { op_index: usize, offset: u32 },
}

impl fmt::Display for IrValidateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::EmptyBlock => write!(f, "IR block is empty"),
            Self::MissingTerminator => {
                write!(f, "IR block must end with Exit, ExitDynamic, or Jump")
            }
            Self::VRegOutOfRange { op_index, reg } => {
                write!(f, "op {op_index}: virtual register v{} out of range", reg.0)
            }
            Self::UndefinedVReg { op_index, reg } => {
                write!(
                    f,
                    "op {op_index}: virtual register v{} read before definite assignment",
                    reg.0
                )
            }
            Self::LabelOutOfRange { op_index, label } => {
                write!(f, "op {op_index}: label L{} out of range", label.0)
            }
            Self::DuplicateLabel(label) => write!(f, "duplicate label L{}", label.0),
            Self::UndefinedLabel { op_index, label } => {
                write!(f, "op {op_index}: undefined label L{}", label.0)
            }
            Self::GuestOffsetOutOfRange { op_index, offset } => {
                write!(
                    f,
                    "op {op_index}: guest state offset {offset:#x} exceeds i32::MAX"
                )
            }
        }
    }
}

impl std::error::Error for IrValidateError {}

/// A self-contained processor-neutral block of IR instructions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrBlock {
    ops: Vec<IrOp>,
    vreg_count: u16,
    label_count: u32,
}

impl IrBlock {
    /// Returns the instruction slice in deterministic emission order.
    #[must_use]
    pub fn ops(&self) -> &[IrOp] {
        &self.ops
    }

    /// Returns the number of allocated virtual registers (`0..vreg_count`).
    #[must_use]
    pub const fn vreg_count(&self) -> u16 {
        self.vreg_count
    }

    /// Returns the number of allocated labels (`0..label_count`).
    #[must_use]
    pub const fn label_count(&self) -> u32 {
        self.label_count
    }

    /// Validates all register indices, label definitions/references, guest
    /// state offsets, and block termination before register allocation or
    /// code generation.
    ///
    /// # Errors
    /// Returns [`IrValidateError`] on the first structural violation found.
    pub fn validate(&self) -> Result<(), IrValidateError> {
        let Some(last) = self.ops.last() else {
            return Err(IrValidateError::EmptyBlock);
        };
        if !last.is_unconditional_terminator() {
            return Err(IrValidateError::MissingTerminator);
        }

        let mut label_pos: BTreeMap<LabelId, usize> = BTreeMap::new();
        for (op_index, op) in self.ops.iter().enumerate() {
            if let Some(dst) = op.def() {
                if dst.0 >= self.vreg_count {
                    return Err(IrValidateError::VRegOutOfRange { op_index, reg: dst });
                }
            }
            let mut bad_use = None;
            op.for_each_use(|src| {
                if bad_use.is_none() && src.0 >= self.vreg_count {
                    bad_use = Some(src);
                }
            });
            if let Some(reg) = bad_use {
                return Err(IrValidateError::VRegOutOfRange { op_index, reg });
            }

            match *op {
                IrOp::Label(label) => {
                    if label.0 >= self.label_count {
                        return Err(IrValidateError::LabelOutOfRange { op_index, label });
                    }
                    if label_pos.insert(label, op_index).is_some() {
                        return Err(IrValidateError::DuplicateLabel(label));
                    }
                }
                IrOp::LoadGuest32 { offset, .. }
                | IrOp::LoadGuest64 { offset, .. }
                | IrOp::StoreGuest32 { offset, .. }
                | IrOp::StoreGuest64 { offset, .. }
                    if i32::try_from(offset).is_err() =>
                {
                    return Err(IrValidateError::GuestOffsetOutOfRange { op_index, offset });
                }
                _ => {}
            }
        }

        for (op_index, op) in self.ops.iter().enumerate() {
            match *op {
                IrOp::Jump { target } | IrOp::CondBranch { target, .. } => {
                    if target.0 >= self.label_count {
                        return Err(IrValidateError::LabelOutOfRange {
                            op_index,
                            label: target,
                        });
                    }
                    if !label_pos.contains_key(&target) {
                        return Err(IrValidateError::UndefinedLabel {
                            op_index,
                            label: target,
                        });
                    }
                }
                _ => {}
            }
        }

        self.validate_definite_assignment(&label_pos)?;
        Ok(())
    }

    fn collect_block_leaders(&self, label_pos: &BTreeMap<LabelId, usize>) -> Vec<usize> {
        let n = self.ops.len();
        let mut leader_set = BTreeSet::new();
        leader_set.insert(0usize);
        for &pos in label_pos.values() {
            leader_set.insert(pos);
        }
        for (i, op) in self.ops.iter().enumerate() {
            if matches!(
                op,
                IrOp::Jump { .. }
                    | IrOp::CondBranch { .. }
                    | IrOp::Exit { .. }
                    | IrOp::ExitDynamic { .. }
            ) && i + 1 < n
            {
                leader_set.insert(i + 1);
            }
        }
        leader_set.into_iter().collect()
    }

    /// Forward must-analysis using basic-block `u64` bitsets ensuring every
    /// reachable `VReg` read is definitely assigned on all incoming
    /// control-flow paths from entry in `O(B * (V / 64) + N)` space/time.
    fn validate_definite_assignment(
        &self,
        label_pos: &BTreeMap<LabelId, usize>,
    ) -> Result<(), IrValidateError> {
        let n = self.ops.len();
        let words = usize::from(self.vreg_count).div_ceil(64);
        let leaders = self.collect_block_leaders(label_pos);
        let num_blocks = leaders.len();

        let block_range = |b: usize| -> (usize, usize) {
            let start = leaders[b];
            let end = leaders.get(b + 1).copied().unwrap_or(n);
            (start, end)
        };
        let block_of_label = |target: LabelId| -> Option<usize> {
            let pos = label_pos.get(&target).copied()?;
            leaders.binary_search(&pos).ok()
        };

        let mut def_in: Vec<Option<Vec<u64>>> = vec![None; num_blocks];
        def_in[0] = Some(vec![0u64; words]);
        let mut work = vec![0u64; words];

        let mut changed = true;
        while changed {
            changed = false;
            for b in 0..num_blocks {
                let Some(in_bits) = def_in[b].as_deref() else {
                    continue;
                };
                work.copy_from_slice(in_bits);

                let (start, end) = block_range(b);
                for op in &self.ops[start..end] {
                    if let Some(def) = op.def() {
                        let idx = def.index();
                        work[idx / 64] |= 1u64 << (idx % 64);
                    }
                }

                let mut succs = [None, None];
                match self.ops[end - 1] {
                    IrOp::Exit { .. } | IrOp::ExitDynamic { .. } => {}
                    IrOp::Jump { target } => {
                        succs[0] = block_of_label(target);
                    }
                    IrOp::CondBranch { target, .. } => {
                        if b + 1 < num_blocks {
                            succs[0] = Some(b + 1);
                        }
                        succs[1] = block_of_label(target);
                    }
                    _ => {
                        if b + 1 < num_blocks {
                            succs[0] = Some(b + 1);
                        }
                    }
                }

                for s in succs.into_iter().flatten() {
                    match &mut def_in[s] {
                        None => {
                            def_in[s] = Some(work.clone());
                            changed = true;
                        }
                        Some(existing) => {
                            for (slot, &w) in existing.iter_mut().zip(work.iter()) {
                                let intersected = *slot & w;
                                if intersected != *slot {
                                    *slot = intersected;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        for (b, in_opt) in def_in.iter().enumerate() {
            let Some(in_bits) = in_opt.as_deref() else {
                continue;
            };
            work.copy_from_slice(in_bits);

            let (start, end) = block_range(b);
            for (op_index, op) in self.ops[start..end].iter().enumerate() {
                let abs_index = start + op_index;
                let mut undef = None;
                op.for_each_use(|reg| {
                    if undef.is_none() {
                        let idx = reg.index();
                        if (work[idx / 64] & (1u64 << (idx % 64))) == 0 {
                            undef = Some(reg);
                        }
                    }
                });
                if let Some(reg) = undef {
                    return Err(IrValidateError::UndefinedVReg {
                        op_index: abs_index,
                        reg,
                    });
                }
                if let Some(def) = op.def() {
                    let idx = def.index();
                    work[idx / 64] |= 1u64 << (idx % 64);
                }
            }
        }

        Ok(())
    }
}

/// Deterministic builder for constructing an [`IrBlock`].
#[derive(Clone, Debug, Default)]
pub struct IrBuilder {
    ops: Vec<IrOp>,
    next_vreg: u16,
    next_label: u32,
}

impl IrBuilder {
    /// Creates an empty IR block builder.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ops: Vec::new(),
            next_vreg: 0,
            next_label: 0,
        }
    }

    /// Allocates a fresh virtual register.
    ///
    /// # Panics
    /// Panics if more than `u16::MAX` virtual registers are allocated in one block.
    pub fn vreg(&mut self) -> VReg {
        let id = self.next_vreg;
        self.next_vreg = self
            .next_vreg
            .checked_add(1)
            .expect("IrBuilder virtual register limit (65535) exceeded");
        VReg(id)
    }

    /// Allocates a fresh block-local label.
    ///
    /// # Panics
    /// Panics if more than `u32::MAX` labels are allocated in one block.
    pub fn label(&mut self) -> LabelId {
        let id = self.next_label;
        self.next_label = self
            .next_label
            .checked_add(1)
            .expect("IrBuilder label limit exceeded");
        LabelId(id)
    }

    /// Appends one IR operation.
    pub fn push(&mut self, op: IrOp) -> &mut Self {
        self.ops.push(op);
        self
    }

    /// Binds `label` at the current instruction position.
    pub fn bind_label(&mut self, label: LabelId) -> &mut Self {
        self.push(IrOp::Label(label))
    }

    /// Convenience helper: emits `MovImm` into a freshly allocated `VReg`.
    pub fn const_u64(&mut self, value: u64) -> VReg {
        let dst = self.vreg();
        self.push(IrOp::MovImm { dst, value });
        dst
    }

    /// Convenience helper: emits `MovImm` with a 32-bit zero-extended constant.
    pub fn const_u32(&mut self, value: u32) -> VReg {
        self.const_u64(u64::from(value))
    }

    /// Finalizes the [`IrBlock`] without validating.
    #[must_use]
    pub fn build_unchecked(self) -> IrBlock {
        IrBlock {
            ops: self.ops,
            vreg_count: self.next_vreg,
            label_count: self.next_label,
        }
    }

    /// Finalizes and validates the [`IrBlock`].
    ///
    /// # Errors
    /// Returns [`IrValidateError`] if the block fails structural validation.
    pub fn build(self) -> Result<IrBlock, IrValidateError> {
        let block = self.build_unchecked();
        block.validate()?;
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_rejects_empty_and_unterminated_blocks() {
        assert_eq!(IrBuilder::new().build(), Err(IrValidateError::EmptyBlock));

        let mut b = IrBuilder::new();
        let _ = b.const_u32(7);
        assert_eq!(b.build(), Err(IrValidateError::MissingTerminator));
    }

    #[test]
    fn builder_rejects_duplicate_and_undefined_labels() {
        let mut b = IrBuilder::new();
        let l0 = b.label();
        b.bind_label(l0);
        b.bind_label(l0);
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        assert_eq!(b.build(), Err(IrValidateError::DuplicateLabel(l0)));

        let mut b2 = IrBuilder::new();
        let l1 = b2.label();
        b2.push(IrOp::Jump { target: l1 });
        assert_eq!(
            b2.build(),
            Err(IrValidateError::UndefinedLabel {
                op_index: 0,
                label: l1,
            })
        );
    }

    #[test]
    fn builder_rejects_unallocated_label_id() {
        let mut b = IrBuilder::new();
        b.bind_label(LabelId(0));
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        assert_eq!(
            b.build(),
            Err(IrValidateError::LabelOutOfRange {
                op_index: 0,
                label: LabelId(0),
            })
        );
    }

    #[test]
    fn builder_rejects_undefined_vreg_straight_line_and_partial_branch() {
        // Straight-line read of uninitialized vreg.
        let mut b = IrBuilder::new();
        let v = b.vreg();
        b.push(IrOp::StoreGuest64 { offset: 0, src: v });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        assert_eq!(
            b.build(),
            Err(IrValidateError::UndefinedVReg {
                op_index: 0,
                reg: v,
            })
        );

        // Defined on only one arm of a conditional branch.
        let mut b2 = IrBuilder::new();
        let cond_v = b2.const_u32(1);
        let zero = b2.const_u32(0);
        let maybe_v = b2.vreg();
        let l_skip = b2.label();
        b2.push(IrOp::CondBranch {
            width: Width::W32,
            cond: Cond::Eq,
            lhs: cond_v,
            rhs: zero,
            target: l_skip,
        });
        b2.push(IrOp::MovImm {
            dst: maybe_v,
            value: 42,
        });
        b2.bind_label(l_skip);
        b2.push(IrOp::StoreGuest64 {
            offset: 0,
            src: maybe_v,
        });
        b2.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        assert_eq!(
            b2.build(),
            Err(IrValidateError::UndefinedVReg {
                op_index: 5,
                reg: maybe_v,
            })
        );
    }
}
