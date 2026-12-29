// SPDX-License-Identifier: MPL-2.0
//! 100% safe reference interpreter for [`IrBlock`].
//!
//! Serves as the deterministic bit-exact semantic oracle for both the x86-64
//! (`K-04`) and ARM64 (`K-05`) recompiler back-ends: every native execution
//! test compares compiled host execution directly against [`interpret_block`].

use std::collections::BTreeMap;
use std::fmt;

use crate::context::{ExitKind, HelperId};
use crate::ir::{Cond, IrBlock, IrOp, IrValidateError, LabelId, Width};

/// Safe host callback interface for `IrOp::CallHelper` during IR
/// interpretation.
pub trait IrHelperHost {
    /// Executes helper `id` with mutable access to `guest_state` and
    /// `remaining_cycles`, returning the 64-bit helper result.
    fn call(
        &mut self,
        id: HelperId,
        guest_state: &mut [u8],
        remaining_cycles: &mut u64,
        arg0: u64,
        arg1: u64,
        arg2: u64,
    ) -> u64;
}

/// Default no-op helper host that returns `0` for every helper call.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopHelperHost;

impl IrHelperHost for NoopHelperHost {
    fn call(
        &mut self,
        _id: HelperId,
        _guest_state: &mut [u8],
        _remaining_cycles: &mut u64,
        _arg0: u64,
        _arg1: u64,
        _arg2: u64,
    ) -> u64 {
        0
    }
}

/// Observable result of interpreting one [`IrBlock`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterpOutcome {
    pub exit_kind: ExitKind,
    pub next_pc: u64,
    pub exit_aux: u64,
    pub remaining_cycles: u64,
    pub cycles_consumed: u64,
    pub instructions_retired: u32,
}

/// Error returned by [`interpret_block`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InterpError {
    /// Block failed structural IR validation.
    InvalidIr(IrValidateError),
    /// A `LoadGuest`/`StoreGuest` offset fell outside the provided guest-state slice.
    GuestStateOutOfBounds {
        op_index: usize,
        offset: u32,
        width: usize,
        len: usize,
    },
    /// Interpreter exceeded `max_ir_steps` (guards against infinite IR loops).
    StepLimitExceeded { max_ir_steps: u64 },
}

impl fmt::Display for InterpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidIr(err) => write!(f, "invalid IR: {err}"),
            Self::GuestStateOutOfBounds {
                op_index,
                offset,
                width,
                len,
            } => write!(
                f,
                "op {op_index}: guest state access [{offset}..{}] out of bounds (len {len})",
                offset as usize + width
            ),
            Self::StepLimitExceeded { max_ir_steps } => {
                write!(f, "IR interpreter exceeded {max_ir_steps} steps")
            }
        }
    }
}

impl std::error::Error for InterpError {}

/// Evaluates an integer comparison `lhs <cond> rhs` at `width`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "intentional 32-bit/64-bit signed and unsigned bit-reinterpretation for IR semantics"
)]
pub const fn eval_cond(width: Width, cond: Cond, lhs: u64, rhs: u64) -> bool {
    match width {
        Width::W32 => {
            let a = lhs as u32;
            let b = rhs as u32;
            match cond {
                Cond::Eq => a == b,
                Cond::Ne => a != b,
                Cond::Ult => a < b,
                Cond::Ule => a <= b,
                Cond::Ugt => a > b,
                Cond::Uge => a >= b,
                Cond::Slt => (a as i32) < (b as i32),
                Cond::Sle => (a as i32) <= (b as i32),
                Cond::Sgt => (a as i32) > (b as i32),
                Cond::Sge => (a as i32) >= (b as i32),
            }
        }
        Width::W64 => match cond {
            Cond::Eq => lhs == rhs,
            Cond::Ne => lhs != rhs,
            Cond::Ult => lhs < rhs,
            Cond::Ule => lhs <= rhs,
            Cond::Ugt => lhs > rhs,
            Cond::Uge => lhs >= rhs,
            Cond::Slt => (lhs as i64) < (rhs as i64),
            Cond::Sle => (lhs as i64) <= (rhs as i64),
            Cond::Sgt => (lhs as i64) > (rhs as i64),
            Cond::Sge => (lhs as i64) >= (rhs as i64),
        },
    }
}

/// Interprets `block` deterministically over `guest_state` with `remaining_cycles`.
///
/// # Errors
/// Returns [`InterpError`] if the block is structurally invalid, accesses
/// `guest_state` out of bounds, or exceeds `max_ir_steps`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "intentional width truncation/sign-extension across the full IR opcode switch"
)]
pub fn interpret_block(
    block: &IrBlock,
    guest_state: &mut [u8],
    mut remaining_cycles: u64,
    helpers: &mut impl IrHelperHost,
    max_ir_steps: u64,
) -> Result<InterpOutcome, InterpError> {
    block.validate().map_err(InterpError::InvalidIr)?;

    let mut label_pos: BTreeMap<LabelId, usize> = BTreeMap::new();
    for (idx, op) in block.ops().iter().enumerate() {
        if let IrOp::Label(label) = *op {
            label_pos.insert(label, idx);
        }
    }

    let mut vregs = vec![0u64; usize::from(block.vreg_count())];
    let mut cycles_consumed = 0u64;
    let mut instructions_retired = 0u32;
    let mut ip = 0usize;
    let mut steps = 0u64;

    loop {
        if steps >= max_ir_steps {
            return Err(InterpError::StepLimitExceeded { max_ir_steps });
        }
        steps += 1;

        let op = block.ops()[ip];
        match op {
            IrOp::MovImm { dst, value } => {
                vregs[dst.index()] = value;
                ip += 1;
            }
            IrOp::Mov { width, dst, src } => {
                let v = vregs[src.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from(v as u32),
                    Width::W64 => v,
                };
                ip += 1;
            }
            IrOp::Add {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32).wrapping_add(b as u32)),
                    Width::W64 => a.wrapping_add(b),
                };
                ip += 1;
            }
            IrOp::Sub {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32).wrapping_sub(b as u32)),
                    Width::W64 => a.wrapping_sub(b),
                };
                ip += 1;
            }
            IrOp::Mul {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32).wrapping_mul(b as u32)),
                    Width::W64 => a.wrapping_mul(b),
                };
                ip += 1;
            }
            IrOp::Neg { width, dst, src } => {
                let v = vregs[src.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as u32).wrapping_neg()),
                    Width::W64 => v.wrapping_neg(),
                };
                ip += 1;
            }
            IrOp::And {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32) & (b as u32)),
                    Width::W64 => a & b,
                };
                ip += 1;
            }
            IrOp::Or {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32) | (b as u32)),
                    Width::W64 => a | b,
                };
                ip += 1;
            }
            IrOp::Xor {
                width,
                dst,
                lhs,
                rhs,
            } => {
                let a = vregs[lhs.index()];
                let b = vregs[rhs.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((a as u32) ^ (b as u32)),
                    Width::W64 => a ^ b,
                };
                ip += 1;
            }
            IrOp::Not { width, dst, src } => {
                let v = vregs[src.index()];
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from(!(v as u32)),
                    Width::W64 => !v,
                };
                ip += 1;
            }
            IrOp::Shl {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = vregs[amount.index()] as u32;
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as u32).wrapping_shl(amt)),
                    Width::W64 => v.wrapping_shl(amt),
                };
                ip += 1;
            }
            IrOp::Lsr {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = vregs[amount.index()] as u32;
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as u32).wrapping_shr(amt)),
                    Width::W64 => v.wrapping_shr(amt),
                };
                ip += 1;
            }
            IrOp::Asr {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = vregs[amount.index()] as u32;
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as i32).wrapping_shr(amt) as u32),
                    Width::W64 => (v as i64).wrapping_shr(amt) as u64,
                };
                ip += 1;
            }
            IrOp::ShlImm {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = u32::from(amount & width.shift_mask());
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as u32).wrapping_shl(amt)),
                    Width::W64 => v.wrapping_shl(amt),
                };
                ip += 1;
            }
            IrOp::LsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = u32::from(amount & width.shift_mask());
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as u32).wrapping_shr(amt)),
                    Width::W64 => v.wrapping_shr(amt),
                };
                ip += 1;
            }
            IrOp::AsrImm {
                width,
                dst,
                src,
                amount,
            } => {
                let v = vregs[src.index()];
                let amt = u32::from(amount & width.shift_mask());
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from((v as i32).wrapping_shr(amt) as u32),
                    Width::W64 => (v as i64).wrapping_shr(amt) as u64,
                };
                ip += 1;
            }
            IrOp::Sext8 { width, dst, src } => {
                let b = vregs[src.index()] as u8 as i8;
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from(i32::from(b) as u32),
                    Width::W64 => i64::from(b) as u64,
                };
                ip += 1;
            }
            IrOp::Sext16 { width, dst, src } => {
                let h = vregs[src.index()] as u16 as i16;
                vregs[dst.index()] = match width {
                    Width::W32 => u64::from(i32::from(h) as u32),
                    Width::W64 => i64::from(h) as u64,
                };
                ip += 1;
            }
            IrOp::Sext32 { dst, src } => {
                let w = vregs[src.index()] as u32 as i32;
                vregs[dst.index()] = i64::from(w) as u64;
                ip += 1;
            }
            IrOp::Zext8 { dst, src } => {
                vregs[dst.index()] = vregs[src.index()] & 0xFF;
                ip += 1;
            }
            IrOp::Zext16 { dst, src } => {
                vregs[dst.index()] = vregs[src.index()] & 0xFFFF;
                ip += 1;
            }
            IrOp::Zext32 { dst, src } => {
                vregs[dst.index()] = vregs[src.index()] & 0xFFFF_FFFF;
                ip += 1;
            }
            IrOp::Cmp {
                width,
                cond,
                dst,
                lhs,
                rhs,
            } => {
                let res = eval_cond(width, cond, vregs[lhs.index()], vregs[rhs.index()]);
                vregs[dst.index()] = u64::from(res);
                ip += 1;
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
                let res = eval_cond(width, cond, vregs[lhs.index()], vregs[rhs.index()]);
                vregs[dst.index()] = if res {
                    vregs[if_true.index()]
                } else {
                    vregs[if_false.index()]
                };
                ip += 1;
            }
            IrOp::Label(_) => {
                ip += 1;
            }
            IrOp::Jump { target } => {
                ip = label_pos[&target];
            }
            IrOp::CondBranch {
                width,
                cond,
                lhs,
                rhs,
                target,
            } => {
                if eval_cond(width, cond, vregs[lhs.index()], vregs[rhs.index()]) {
                    ip = label_pos[&target];
                } else {
                    ip += 1;
                }
            }
            IrOp::LoadGuest32 { dst, offset } => {
                let off = offset as usize;
                let Some(slice) = guest_state.get(off..off + 4) else {
                    return Err(InterpError::GuestStateOutOfBounds {
                        op_index: ip,
                        offset,
                        width: 4,
                        len: guest_state.len(),
                    });
                };
                let bytes: [u8; 4] = [slice[0], slice[1], slice[2], slice[3]];
                vregs[dst.index()] = u64::from(u32::from_le_bytes(bytes));
                ip += 1;
            }
            IrOp::LoadGuest64 { dst, offset } => {
                let off = offset as usize;
                let Some(slice) = guest_state.get(off..off + 8) else {
                    return Err(InterpError::GuestStateOutOfBounds {
                        op_index: ip,
                        offset,
                        width: 8,
                        len: guest_state.len(),
                    });
                };
                let bytes: [u8; 8] = [
                    slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
                ];
                vregs[dst.index()] = u64::from_le_bytes(bytes);
                ip += 1;
            }
            IrOp::StoreGuest32 { offset, src } => {
                let off = offset as usize;
                let Some(slice) = guest_state.get_mut(off..off + 4) else {
                    return Err(InterpError::GuestStateOutOfBounds {
                        op_index: ip,
                        offset,
                        width: 4,
                        len: guest_state.len(),
                    });
                };
                let bytes = (vregs[src.index()] as u32).to_le_bytes();
                slice.copy_from_slice(&bytes);
                ip += 1;
            }
            IrOp::StoreGuest64 { offset, src } => {
                let off = offset as usize;
                let Some(slice) = guest_state.get_mut(off..off + 8) else {
                    return Err(InterpError::GuestStateOutOfBounds {
                        op_index: ip,
                        offset,
                        width: 8,
                        len: guest_state.len(),
                    });
                };
                let bytes = vregs[src.index()].to_le_bytes();
                slice.copy_from_slice(&bytes);
                ip += 1;
            }
            IrOp::SubCycles {
                cycles,
                instructions,
            } => {
                remaining_cycles = remaining_cycles.wrapping_sub(u64::from(cycles));
                cycles_consumed = cycles_consumed.wrapping_add(u64::from(cycles));
                instructions_retired = instructions_retired.wrapping_add(instructions);
                ip += 1;
            }
            IrOp::CheckBudget {
                min_cycles,
                exit_pc,
            } => {
                if remaining_cycles < u64::from(min_cycles) {
                    return Ok(InterpOutcome {
                        exit_kind: ExitKind::BudgetExhausted,
                        next_pc: exit_pc,
                        exit_aux: 0,
                        remaining_cycles,
                        cycles_consumed,
                        instructions_retired,
                    });
                }
                ip += 1;
            }
            IrOp::CallHelper { helper, dst, args } => {
                let a0 = vregs[args[0].index()];
                let a1 = vregs[args[1].index()];
                let a2 = vregs[args[2].index()];
                let ret = helpers.call(helper, guest_state, &mut remaining_cycles, a0, a1, a2);
                if let Some(d) = dst {
                    vregs[d.index()] = ret;
                }
                ip += 1;
            }
            IrOp::Exit { kind, next_pc, aux } => {
                return Ok(InterpOutcome {
                    exit_kind: kind,
                    next_pc,
                    exit_aux: aux,
                    remaining_cycles,
                    cycles_consumed,
                    instructions_retired,
                });
            }
            IrOp::ExitDynamic { kind, next_pc, aux } => {
                return Ok(InterpOutcome {
                    exit_kind: kind,
                    next_pc: vregs[next_pc.index()],
                    exit_aux: aux,
                    remaining_cycles,
                    cycles_consumed,
                    instructions_retired,
                });
            }
        }
    }
}
