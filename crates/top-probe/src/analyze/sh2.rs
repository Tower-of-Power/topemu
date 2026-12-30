// SPDX-License-Identifier: MPL-2.0
//! SH-2 control flow, literal-pool constants and jump tables.
//!
//! ## Instruction model
//! 1. A delayed branch executes the instruction at `pc + 2` before control
//!    moves. That slot belongs to the branch: it is decoded with it, linked
//!    from it, and execution resumes at `pc + 4` only for a call or an untaken
//!    conditional branch. `BT` and `BF` have no slot.
//! 2. The branch latches its target before the slot runs, so a slot that
//!    overwrites the target register does not change the destination.
//! 3. A PC-relative operand in the slot of a taken branch uses the latched
//!    destination plus two in place of `pc + 4`. Its address stays unknown for
//!    a return, a table dispatch and a conditional branch.
//! 4. A branch, `TRAPA` or an undefined word in a slot raises the illegal
//!    slot exception. The branch never completes and nothing is followed.
//! 5. `SLEEP` ends a path, like `STOP` and `HALT` on the other CPUs.
//!
//! ## Constants
//! Sixteen registers are tracked along one contiguous path in one mapping
//! window. Every write replaces the tracked value, and an instruction without
//! a model makes its destination unknown. Literals come from the frozen image.
//! Calls, returns and unconditional transfers drop the state, because the
//! ABI is not a hardware guarantee.
//!
//! ## Jump tables
//! An entry is loaded through `@(R0,Rn)`, with one register holding a constant
//! table address and the other an index scaled to the entry width. `BRAF` and
//! `BSRF` add `pc + 4` to it. `JMP` and `JSR` take it whole, or relative to a
//! constant added after the load.
//! - **Guarded.** `CMP/HI`, `HS`, `GT` or `GE` against a constant, followed by
//!   the conditional branch that leaves the range, fixes the entry count. A
//!   mask does too. Signed compares prove only the upper side, so their
//!   range is dropped when an extension or a left shift could fold a negative
//!   index into it. Only an unscaled byte index keeps it.
//! - **Closed.** Without a guard, at least two valid word or long entries
//!   whose table ends exactly at the lowest forward destination are accepted.
//! - **Observed.** Otherwise each entry needs a complete observed read and an
//!   observed transfer to its destination.
//!
//! The last two still report an ambiguous extent. A guarded or closed target
//! qualifies when it is even, mapped, starts with a defined opcode and lies
//! outside the table's bytes under every alias of them.
//!
//! ## Known unknowns
//! - U-0183: whether an untaken `BT/S` or `BF/S` creates a slot. The
//!   instruction at `pc + 2` executes on both paths, so only the exception
//!   behaviour of an illegal one depends on it.
//!
//! ## References and confidence
//! - Official: SH-1/SH-2 Programming Manual, §6 and tables 5.3–5.8, as
//!   summarized in `crates/top-sh7604/src/decode.rs:24-29,71-85`.
//! - Consensus: GCC and Hitachi C `switch` output, `MOVA` with `MOV.W` or
//!   `MOV.L @(R0,Rn)` and `BRAF` or `JMP`. Matched by data flow, never by text.

use super::{
    BTreeMap, BTreeSet, Context, DecodedInsn, Evidence, LossReason, LossUnit, PendingXref,
    PointKey, RegionKind, TargetLookup, Vec, WorkKey, XrefKind, observed_bytes_at,
    recovery::{MAX_ENTRIES, Outcome, Recovery, byte, check_span, reference},
    width_bytes,
};
use crate::{
    flow::{AccessRole, ControlFlow, EffectiveAddress, InstructionFacts, Operand, Target, Width},
    listing::{self, Unresolved},
};
use alloc::collections::btree_map;
use top_core::sh2_decode::{Instruction as Op, decode};

/// General illegal instruction vector.
const ILLEGAL: u8 = 4;

/// Facts of one word. `next_pc` is the following word, which for a delayed
/// branch is the slot. The analyzer resumes after it, not at it.
pub(super) fn facts(pc: u32, bytes: &[u8]) -> Result<InstructionFacts, Unresolved> {
    let &[hi, lo, ..] = bytes else {
        return Err(Unresolved::Truncated);
    };
    let word = u16::from_be_bytes([hi, lo]);
    let op = decode(word);
    let target =
        listing::sh2::branch_address(pc, word, op).map_or(Target::Indirect, Target::Direct);
    let control = match op {
        Op::Bra | Op::Braf | Op::Jmp => ControlFlow::Jump {
            target,
            conditional: false,
        },
        Op::Bsr | Op::Bsrf | Op::Jsr => ControlFlow::Call {
            target,
            conditional: false,
        },
        Op::Bt | Op::Bf | Op::Bts | Op::Bfs => ControlFlow::Branch {
            target,
            conditional: true,
        },
        Op::Rts | Op::Rte => ControlFlow::Return { conditional: false },
        Op::Trapa => ControlFlow::Trap {
            vector: lo,
            conditional: false,
        },
        Op::Sleep => ControlFlow::Stop,
        Op::Illegal => ControlFlow::Vector(ILLEGAL),
        _ => ControlFlow::Fallthrough,
    };
    let operands = relative(pc.wrapping_add(4), word, op).into_iter().collect();
    Ok(InstructionFacts {
        byte_len: 2,
        next_pc: pc.wrapping_add(2),
        control,
        operands,
    })
}

/// PC-relative operand of `word` for a given PC base.
fn relative(base: u32, word: u16, op: Op) -> Option<Operand> {
    let displacement = i32::from(word & 0xff);
    let (base, displacement, width, role) = match op {
        Op::LoadPcW => (base, 2 * displacement, Width::Word, AccessRole::Read),
        Op::LoadPcL => (base & !3, 4 * displacement, Width::Long, AccessRole::Read),
        Op::Mova => (
            base & !3,
            4 * displacement,
            Width::Long,
            AccessRole::AddressAnchor,
        ),
        _ => return None,
    };
    Some(Operand {
        ea: EffectiveAddress::Relative {
            base: base.wrapping_add_signed(displacement),
            displacement,
            index: None,
        },
        width,
        role,
    })
}

const fn delayed(op: Op) -> bool {
    matches!(
        op,
        Op::Bra
            | Op::Bsr
            | Op::Bts
            | Op::Bfs
            | Op::Braf
            | Op::Bsrf
            | Op::Jmp
            | Op::Jsr
            | Op::Rts
            | Op::Rte
    )
}

const fn legal_in_slot(op: Op) -> bool {
    !delayed(op) && !matches!(op, Op::Bt | Op::Bf | Op::Trapa | Op::Illegal)
}

/// A pointer or offset read from a table by an indexed load.
#[derive(Clone, Copy, Debug)]
struct Entry {
    load: u32,
    start: u32,
    width: Width,
    count: Option<u32>,
    /// Constant added since the load.
    base: u32,
    unsigned: bool,
}

#[derive(Clone, Copy, Debug)]
enum Value {
    Const(u32),
    /// `stride` times an unknown number. Copies share its `id`.
    Index {
        id: u32,
        stride: u32,
    },
    Entry(Entry),
}

/// The number `id` is below `count`, or negative when `signed`.
#[derive(Clone, Copy, Debug)]
struct Bound {
    id: u32,
    count: u32,
    signed: bool,
}

/// The bound holds when T equals `when`.
#[derive(Clone, Copy, Debug)]
struct Guard {
    bound: Bound,
    when: bool,
}

#[derive(Clone, Copy, Debug)]
struct Trace {
    regs: [Value; 16],
    /// Meaning of the current T bit.
    guard: Option<Guard>,
    /// Proven range of one number.
    bound: Option<Bound>,
}

#[derive(Default)]
pub(super) struct State {
    ids: u32,
    // The first path to reach an instruction supplies its register state.
    paths: BTreeMap<(usize, u64), Trace>,
    slots: BTreeSet<PointKey>,
    entered: BTreeSet<PointKey>,
    seen: usize,
}

fn unknown(ids: &mut u32) -> Value {
    *ids += 1;
    Value::Index {
        id: *ids,
        stride: 1,
    }
}

fn add(a: Value, b: Value) -> Option<Value> {
    match (a, b) {
        (Value::Const(a), Value::Const(b)) => Some(Value::Const(a.wrapping_add(b))),
        (value, Value::Const(0)) | (Value::Const(0), value) => Some(value),
        (Value::Entry(entry), Value::Const(c)) | (Value::Const(c), Value::Entry(entry)) => {
            Some(Value::Entry(Entry {
                base: entry.base.wrapping_add(c),
                ..entry
            }))
        }
        (
            Value::Index { id, stride: a },
            Value::Index {
                id: other,
                stride: b,
            },
        ) if id == other => Some(Value::Index {
            id,
            stride: a.checked_add(b)?,
        }),
        _ => None,
    }
}

fn shifted(value: Value, by: u32) -> Option<Value> {
    match value {
        Value::Const(c) => Some(Value::Const(c << by)),
        Value::Index { id, stride } => Some(Value::Index {
            id,
            stride: stride.checked_mul(1 << by)?,
        }),
        Value::Entry(_) => None,
    }
}

/// Range established by a compare, in terms of the T bit it sets.
fn guard(op: Op, rn: Value, rm: Value) -> Option<Guard> {
    // T is `Rn > Rm` or `Rn >= Rm`. An index on the left leaves the range
    // when T is set, and one on the right enters it.
    let (id, limit, left) = match (rn, rm) {
        (Value::Index { id, stride: 1 }, Value::Const(limit)) => (id, limit, true),
        (Value::Const(limit), Value::Index { id, stride: 1 }) => (id, limit, false),
        _ => return None,
    };
    let signed = matches!(op, Op::Gt | Op::Ge);
    if signed && limit > i32::MAX.unsigned_abs() {
        return None;
    }
    let inclusive = matches!(op, Op::Hi | Op::Gt) == left;
    let count = limit.checked_add(u32::from(inclusive))?;
    (count != 0).then_some(Guard {
        bound: Bound { id, count, signed },
        when: !left,
    })
}

impl Trace {
    fn new(ids: &mut u32) -> Self {
        Self {
            regs: core::array::from_fn(|_| unknown(ids)),
            guard: None,
            bound: None,
        }
    }

    /// State on the path where T has this value, and whether it adds a range.
    fn assume(&self, t: bool) -> (Self, bool) {
        let bound = self.guard.filter(|g| g.when == t).map(|g| g.bound);
        let path = Self {
            bound: bound.or(self.bound),
            ..*self
        };
        (path, bound.is_some())
    }

    fn mask(&mut self, imm: u32, ids: &mut u32) {
        let value = match self.regs[0] {
            Value::Const(c) => Value::Const(c & imm),
            _ if imm == 0 => Value::Const(0),
            _ => unknown(ids),
        };
        if let Value::Index { id, .. } = value {
            let shift = imm.trailing_zeros();
            let count = (imm >> shift) + 1;
            if count.is_power_of_two() {
                self.regs[0] = Value::Index {
                    id,
                    stride: 1 << shift,
                };
                self.bound = Some(Bound {
                    id,
                    count,
                    signed: false,
                });
                return;
            }
        }
        self.regs[0] = value;
    }

    fn extend(&self, value: Value, op: Op) -> Option<Value> {
        let byte = matches!(op, Op::Extub | Op::Extsb);
        let unsigned = matches!(op, Op::Extub | Op::Extuw);
        match value {
            Value::Const(c) => {
                let [.., hi, lo] = c.to_be_bytes();
                Some(Value::Const(match op {
                    Op::Extub => u32::from(lo),
                    Op::Extuw => u32::from(u16::from_be_bytes([hi, lo])),
                    Op::Extsb => signed(&[lo]),
                    _ => signed(&[hi, lo]),
                }))
            }
            // A number already below the limit is unchanged. After a signed
            // compare it can be negative and turn into any low value.
            Value::Index { id, stride: 1 } => {
                let max = match (byte, unsigned) {
                    (true, true) => 0x100,
                    (true, false) => 0x80,
                    (false, true) => 0x1_0000,
                    (false, false) => 0x8000,
                };
                self.bound
                    .is_some_and(|b| b.id == id && !b.signed && b.count <= max)
                    .then_some(value)
            }
            Value::Entry(entry)
                if entry.base == 0
                    && entry.width == if byte { Width::Byte } else { Width::Word } =>
            {
                Some(Value::Entry(Entry { unsigned, ..entry }))
            }
            _ => None,
        }
    }

    fn indexed(&self, pc: u32, width: Width, a: Value, b: Value) -> Option<Value> {
        let ((Value::Const(start), Value::Index { id, stride })
        | (Value::Index { id, stride }, Value::Const(start))) = (a, b)
        else {
            return None;
        };
        let bytes = width_bytes(width);
        if u64::from(stride) != bytes || u64::from(start) % bytes != 0 {
            return None;
        }
        // Scaling can wrap a negative number into any low index, whether the
        // compare came before or after it.
        let bound = self
            .bound
            .filter(|b| b.id == id && (!b.signed || stride == 1));
        Some(Value::Entry(Entry {
            load: pc,
            start,
            width,
            count: bound.map(|b| b.count),
            base: 0,
            unsigned: false,
        }))
    }

    /// Apply one instruction. `base` replaces `pc + 4`, or is absent when the
    /// slot's destination is not known.
    #[allow(clippy::too_many_lines)]
    fn execute(
        &mut self,
        ctx: &Context<'_>,
        (window, pc): (usize, u32),
        base: Option<u32>,
        word: u16,
        ids: &mut u32,
    ) {
        let op = decode(word);
        let [hi, lo] = word.to_be_bytes();
        let n = usize::from(hi & 15);
        let m = usize::from(lo >> 4);
        let (rn, rm) = (self.regs[n], self.regs[m]);
        let imm = signed(&[lo]);
        let held = self.guard.take();
        let result = match op {
            Op::Mov => Some(rm),
            Op::MovImm => Some(Value::Const(imm)),
            Op::Add => add(rn, rm),
            Op::AddImm => add(rn, Value::Const(imm)),
            Op::Shll | Op::Shal => shifted(rn, 1),
            Op::Shll2 => shifted(rn, 2),
            Op::Shll8 => shifted(rn, 8),
            Op::Shll16 => shifted(rn, 16),
            Op::Extub | Op::Extuw | Op::Extsb | Op::Extsw => self.extend(rm, op),
            Op::LoadIndexB => self.indexed(pc, Width::Byte, self.regs[0], rm),
            Op::LoadIndexW => self.indexed(pc, Width::Word, self.regs[0], rm),
            Op::LoadIndexL => self.indexed(pc, Width::Long, self.regs[0], rm),
            Op::LoadPcW | Op::LoadPcL => base
                .and_then(|base| relative(base, word, op))
                .and_then(|operand| literal(ctx, window, operand))
                .map(Value::Const),
            Op::Mova => {
                self.regs[0] = base
                    .and_then(|base| relative(base, word, op)?.ea.address())
                    .map_or_else(|| unknown(ids), Value::Const);
                self.guard = held;
                return;
            }
            Op::Andi => {
                self.mask(u32::from(lo), ids);
                self.guard = held;
                return;
            }
            Op::Hs | Op::Hi | Op::Ge | Op::Gt => {
                self.guard = guard(op, rn, rm);
                return;
            }
            Op::Nop
            | Op::StoreB
            | Op::StoreW
            | Op::StoreL
            | Op::StoreDispB
            | Op::StoreDispW
            | Op::StoreDispL
            | Op::StoreIndexB
            | Op::StoreIndexW
            | Op::StoreIndexL
            | Op::StoreGlobalB
            | Op::StoreGlobalW
            | Op::StoreGlobalL
            | Op::Mulu
            | Op::Muls
            | Op::Mul
            | Op::Dmulu
            | Op::Dmuls
            | Op::Clrmac
            | Op::LdcGbr
            | Op::LdcVbr
            | Op::LdsPr
            | Op::LdsMach
            | Op::LdsMacl => {
                self.guard = held;
                return;
            }
            // These change T, or all of SR, and no general register.
            Op::Eq
            | Op::EqImm
            | Op::Pz
            | Op::Pl
            | Op::Str
            | Op::Div0u
            | Op::Div0s
            | Op::Tst
            | Op::Tsti
            | Op::TstByte
            | Op::AndByte
            | Op::XorByte
            | Op::OrByte
            | Op::Tas
            | Op::Clrt
            | Op::Sett
            | Op::LdcSr => return,
            Op::Xori
            | Op::Ori
            | Op::LoadDispB
            | Op::LoadDispW
            | Op::LoadGlobalB
            | Op::LoadGlobalW
            | Op::LoadGlobalL => {
                self.regs[0] = unknown(ids);
                return;
            }
            Op::PopB | Op::PopW | Op::PopL | Op::Macw | Op::Macl => {
                self.regs[m] = unknown(ids);
                None
            }
            _ => None,
        };
        self.regs[n] = result.unwrap_or_else(|| unknown(ids));
        // Only instructions known to leave T alone keep its meaning.
        if matches!(
            op,
            Op::Mov
                | Op::MovImm
                | Op::Add
                | Op::AddImm
                | Op::Shll2
                | Op::Shll8
                | Op::Shll16
                | Op::Extub
                | Op::Extuw
                | Op::Extsb
                | Op::Extsw
                | Op::LoadPcW
                | Op::LoadPcL
                | Op::LoadIndexB
                | Op::LoadIndexW
                | Op::LoadIndexL
                | Op::LoadB
                | Op::LoadW
                | Op::LoadL
                | Op::LoadDispL
                | Op::PopB
                | Op::PopW
                | Op::PopL
                | Op::PushB
                | Op::PushW
                | Op::PushL
        ) {
            self.guard = held;
        }
    }
}

/// Sign-extend a big-endian value of one, two or four bytes.
fn signed(bytes: &[u8]) -> u32 {
    let sign = if bytes.first().is_some_and(|b| b & 0x80 != 0) {
        u32::MAX
    } else {
        0
    };
    bytes
        .iter()
        .fold(sign, |value, &b| (value << 8) | u32::from(b))
}

/// Read a mapped span of the frozen image, never crossing a window.
fn peek<'a>(
    ctx: &Context<'a>,
    window: usize,
    pc: u32,
    len: u64,
) -> Result<(usize, PointKey, &'a [u8]), LossReason> {
    let (at, point) = match ctx.resolve_target(window, u64::from(pc), false) {
        TargetLookup::Resolved {
            window_idx, point, ..
        } => (window_idx, point),
        TargetLookup::Unmapped => return Err(LossReason::Unmapped),
        TargetLookup::Ambiguous => return Err(LossReason::Ambiguous),
    };
    check_span(ctx, window, at, u64::from(pc), len)?;
    let (base, image) = observed_bytes_at(ctx, &ctx.mapped_pieces, point.store, point.generation)
        .ok_or(LossReason::Unavailable)?;
    let bytes = point
        .offset
        .checked_sub(base)
        .and_then(|start| {
            let end = start.checked_add(len)?;
            image.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
        })
        .ok_or(LossReason::Unavailable)?;
    Ok((at, point, bytes))
}

fn literal(ctx: &Context<'_>, window: usize, operand: Operand) -> Option<u32> {
    let pc = operand.ea.address()?;
    let (_, _, bytes) = peek(ctx, window, pc, width_bytes(operand.width)).ok()?;
    Some(signed(bytes))
}

/// A destination that can hold code: even, mapped and a defined opcode.
fn landing(ctx: &Context<'_>, window: usize, pc: u32) -> Result<PointKey, LossReason> {
    if pc & 1 != 0 {
        return Err(LossReason::Ambiguous);
    }
    let (_, point, bytes) = peek(ctx, window, pc, 2)?;
    match bytes {
        &[hi, lo] if !matches!(decode(u16::from_be_bytes([hi, lo])), Op::Illegal) => Ok(point),
        _ => Err(LossReason::Ambiguous),
    }
}

#[derive(Clone, Copy)]
struct Site {
    window: usize,
    point: PointKey,
    kind: XrefKind,
    /// `pc + 4` for `BRAF` and `BSRF`, zero for an absolute target.
    bias: u32,
}

#[derive(Clone, Copy)]
struct Slot {
    point: PointKey,
    pc: u32,
    word: u16,
}

impl Recovery<'_> {
    /// Whether an instruction was already decoded as a delay slot and nothing
    /// found so far transfers control to it directly. `xrefs` only grows.
    pub fn sh2_owned_slot(&mut self, point: PointKey, xrefs: &[PendingXref]) -> bool {
        let state = &mut self.sh2;
        if !state.slots.contains(&point) {
            return false;
        }
        for x in xrefs.iter().skip(state.seen) {
            if matches!(x.kind, XrefKind::Call | XrefKind::Branch | XrefKind::Return) {
                state.entered.insert(x.to);
            }
        }
        state.seen = xrefs.len();
        !state.entered.contains(&point) && !self.observed.values().any(|to| to.contains(&point))
    }

    #[allow(clippy::too_many_lines)] // One dispatch over the control-flow classes.
    pub fn sh2_step(
        &mut self,
        ctx: &mut Context<'_>,
        item: WorkKey,
        point: PointKey,
        facts: &InstructionFacts,
        word: u16,
        decoded: &mut BTreeMap<PointKey, DecodedInsn>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let window = item.window_idx;
        let op = decode(word);
        let pc = facts.next_pc.wrapping_sub(2);
        let after = pc.wrapping_add(4);
        let mut trace = self
            .sh2
            .paths
            .remove(&(window, item.logical_pc))
            .unwrap_or_else(|| Trace::new(&mut self.sh2.ids));

        if !delayed(op) {
            if matches!(op, Op::Bt | Op::Bf) {
                self.split(ctx, window, &trace, facts, matches!(op, Op::Bt), None);
            } else if facts.control == ControlFlow::Fallthrough {
                trace.execute(ctx, (window, pc), Some(after), word, &mut self.sh2.ids);
                self.sh2
                    .paths
                    .entry((window, item.logical_pc + 2))
                    .or_insert(trace);
            }
            return out;
        }

        let slot = match self.slot(ctx, item, decoded) {
            Ok(slot) => slot,
            Err(reason) => {
                ctx.add_loss(reason, LossUnit::Region, 1);
                out.barrier = true;
                return out;
            }
        };
        out.delay = Some(slot.point);
        out.skip = 2;
        out.xrefs.push(reference(
            point,
            slot.point,
            XrefKind::Fallthrough,
            Evidence::StaticReachable,
            RegionKind::Code,
        ));

        // The destination is latched here, before the slot's own writes.
        let mut destination = match facts.control {
            ControlFlow::Jump {
                target: Target::Direct(pc),
                ..
            }
            | ControlFlow::Call {
                target: Target::Direct(pc),
                ..
            } => Some(pc),
            _ => None,
        };
        if matches!(op, Op::Braf | Op::Bsrf | Op::Jmp | Op::Jsr) {
            let site = Site {
                window,
                point,
                kind: if matches!(op, Op::Bsrf | Op::Jsr) {
                    XrefKind::Call
                } else {
                    XrefKind::Branch
                },
                bias: if matches!(op, Op::Braf | Op::Bsrf) {
                    after
                } else {
                    0
                },
            };
            out.handled = true;
            let found = match trace.regs[usize::from(word >> 8) & 15] {
                Value::Const(c) => {
                    let to = c.wrapping_add(site.bias);
                    destination = Some(to);
                    out.targets.push((to, Evidence::StaticReachable));
                    Ok(())
                }
                Value::Entry(entry) => self.sh2_table(ctx, site, entry, &mut out),
                Value::Index { .. } => Err(LossReason::Ambiguous),
            };
            if let Err(reason) = found {
                ctx.add_loss(reason, LossUnit::Xref, 1);
            }
        }
        slot_operand(ctx, window, &slot, destination, &mut out);
        if matches!(op, Op::Bts | Op::Bfs) {
            self.split(
                ctx,
                window,
                &trace,
                facts,
                matches!(op, Op::Bts),
                Some(slot),
            );
        }
        out
    }

    /// Decode the slot of a delayed branch in the branch's own window.
    fn slot(
        &mut self,
        ctx: &mut Context<'_>,
        item: WorkKey,
        decoded: &mut BTreeMap<PointKey, DecodedInsn>,
    ) -> Result<Slot, LossReason> {
        let window = item.window_idx;
        let pc = u32::try_from(item.logical_pc + 2).map_err(|_| LossReason::Unmapped)?;
        let (at, point, bytes) = peek(ctx, window, pc, 2)?;
        if at != window {
            return Err(LossReason::Unmapped);
        }
        let &[hi, lo] = bytes else {
            return Err(LossReason::Unavailable);
        };
        let word = u16::from_be_bytes([hi, lo]);
        // A faulting slot was fetched too, and is no more an entry than a
        // completed one.
        self.sh2.slots.insert(point);
        if !legal_in_slot(decode(word)) {
            return Err(LossReason::Unsupported);
        }
        if self.overlaps(point, 2) {
            return Err(LossReason::Ambiguous);
        }
        if let btree_map::Entry::Vacant(vacant) = decoded.entry(point) {
            if ctx.stats.instructions_decoded >= ctx.limits.max_instructions as u64 {
                ctx.stats.truncated = true;
                ctx.stats.hit_instruction_limit = true;
                return Err(LossReason::Budget);
            }
            ctx.stats.instructions_decoded += 1;
            vacant.insert(DecodedInsn {
                point,
                byte_len: 2,
                text: Some(listing::sh2::instruction(pc, word)),
                seed_user: false,
            });
        }
        Ok(Slot { point, pc, word })
    }

    /// Carry register state past a conditional branch. The taken side needs
    /// it only when the compare proved the range there.
    fn split(
        &mut self,
        ctx: &Context<'_>,
        window: usize,
        trace: &Trace,
        facts: &InstructionFacts,
        taken_when: bool,
        slot: Option<Slot>,
    ) {
        let ControlFlow::Branch {
            target: Target::Direct(target),
            ..
        } = facts.control
        else {
            return;
        };
        let next = u64::from(facts.next_pc) + if slot.is_some() { 2 } else { 0 };
        for taken in [false, true] {
            let (mut path, ranged) = trace.assume(taken == taken_when);
            let to = if taken { u64::from(target) } else { next };
            if taken && !(ranged && ctx.windows[window].contains_logical(to)) {
                continue;
            }
            if let Some(slot) = &slot {
                path.execute(ctx, (window, slot.pc), None, slot.word, &mut self.sh2.ids);
            }
            self.sh2.paths.entry((window, to)).or_insert(path);
        }
    }

    fn sh2_table(
        &mut self,
        ctx: &mut Context<'_>,
        site: Site,
        table: Entry,
        out: &mut Outcome,
    ) -> Result<(), LossReason> {
        // Short entries are offsets. Without a base they name no address.
        if site.bias == 0 && table.base == 0 && table.width != Width::Long {
            return Err(LossReason::Ambiguous);
        }
        let TargetLookup::Resolved { point: load, .. } =
            ctx.resolve_target(site.window, u64::from(table.load), true)
        else {
            return Err(LossReason::Unmapped);
        };
        let width = width_bytes(table.width);
        let start = u64::from(table.start);
        let (at, first, _) = peek(ctx, site.window, table.start, width)?;
        // Table regions are only emitted from a complete image.
        if ctx.image_bytes(first.store, first.generation).is_none() {
            return Err(LossReason::Unavailable);
        }
        if let Some(wanted) = table.count {
            let end = start + width * u64::from(wanted);
            if end > ctx.windows[at].logical_end {
                return Err(LossReason::Ambiguous);
            }
            for i in 0..self.allow(ctx, wanted) {
                let (entry, target) = sh2_entry(ctx, site, table, i)?;
                self.sh2_commit(load, entry, width, out)?;
                // The table lies in one window, so its bytes are contiguous.
                match landing(ctx, site.window, target) {
                    Ok(to) if !hits_table(first, end - start, to) => {
                        out.targets.push((target, Evidence::TableCandidate));
                    }
                    landed => {
                        let reason = landed.err().unwrap_or(LossReason::Ambiguous);
                        ctx.add_loss(reason, LossUnit::Xref, 1);
                    }
                }
            }
            return Ok(());
        }
        let closed = closed_table(ctx, site, table);
        let mut i = 0;
        loop {
            if closed == Some(i) {
                break;
            }
            if i == MAX_ENTRIES {
                Self::exhausted(ctx, 1);
                break;
            }
            if self.allow(ctx, 1) == 0 {
                break;
            }
            let (entry, target) = sh2_entry(ctx, site, table, i)?;
            if closed.is_none() && !self.witnessed(ctx, site, entry, width, target) {
                break;
            }
            self.sh2_commit(load, entry, width, out)?;
            out.targets.push((target, Evidence::TableCandidate));
            i += 1;
        }
        Err(LossReason::Ambiguous)
    }

    fn sh2_commit(
        &mut self,
        load: PointKey,
        entry: PointKey,
        width: u64,
        out: &mut Outcome,
    ) -> Result<(), LossReason> {
        self.entries += 1;
        self.protect(entry, RegionKind::Table, width)?;
        out.xrefs.push(reference(
            load,
            entry,
            XrefKind::Read,
            Evidence::TableCandidate,
            RegionKind::Table,
        ));
        Ok(())
    }

    fn witnessed(
        &self,
        ctx: &Context<'_>,
        site: Site,
        entry: PointKey,
        width: u64,
        target: u32,
    ) -> bool {
        let read = (0..width).all(|n| {
            self.bytes
                .get(&byte(entry, n))
                .is_some_and(|roles| roles.data.read)
        });
        read && landing(ctx, site.window, target).is_ok_and(|to| {
            self.observed
                .get(&(site.point, site.kind))
                .is_some_and(|seen| seen.contains(&to))
        })
    }
}

/// Whether an instruction at `to` shares a physical byte with `len` bytes of a
/// table at `start`. Cached and cache-through aliases name the same bytes.
fn hits_table(start: PointKey, len: u64, to: PointKey) -> bool {
    (start.store, start.generation) == (to.store, to.generation)
        && to.offset < start.offset + len
        && start.offset < to.offset + 2
}

/// Entry count of a table that runs exactly up to its first destination.
fn closed_table(ctx: &Context<'_>, site: Site, table: Entry) -> Option<u32> {
    // Padding before the code would hide the end of a byte table.
    if table.width == Width::Byte {
        return None;
    }
    let width = width_bytes(table.width);
    let start = u64::from(table.start);
    let mut entries = Vec::new();
    let mut targets = Vec::new();
    let mut lowest = u64::MAX;
    // One step past the last entry sees a full table end at its destination.
    for i in 0..=MAX_ENTRIES {
        let pc = start + width * u64::from(i);
        if pc == lowest {
            // A destination seen early may lie in a later entry.
            let clear = targets
                .iter()
                .all(|&to| !entries.iter().any(|&entry| hits_table(entry, width, to)));
            return (i >= 2 && clear).then_some(i);
        }
        if i == MAX_ENTRIES || pc + width > lowest {
            break;
        }
        let (entry, target) = sh2_entry(ctx, site, table, i).ok()?;
        entries.push(entry);
        targets.push(landing(ctx, site.window, target).ok()?);
        let target = u64::from(target);
        if target > pc {
            lowest = lowest.min(target);
        }
    }
    None
}

fn sh2_entry(
    ctx: &Context<'_>,
    site: Site,
    table: Entry,
    index: u32,
) -> Result<(PointKey, u32), LossReason> {
    let width = width_bytes(table.width);
    let pc = u64::from(table.start) + width * u64::from(index);
    let pc = u32::try_from(pc).map_err(|_| LossReason::Unmapped)?;
    let (_, point, bytes) = peek(ctx, site.window, pc, width)?;
    let value = if table.unsigned {
        bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
    } else {
        signed(bytes)
    };
    let target = value.wrapping_add(table.base).wrapping_add(site.bias);
    Ok((point, target))
}

/// Data reference made by a slot, relative to the branch's destination.
fn slot_operand(
    ctx: &mut Context<'_>,
    window: usize,
    slot: &Slot,
    destination: Option<u32>,
    out: &mut Outcome,
) {
    let op = decode(slot.word);
    let base = destination.unwrap_or(0).wrapping_add(2);
    let Some(operand) = relative(base, slot.word, op) else {
        return;
    };
    let address = operand.ea.address().filter(|_| destination.is_some());
    let Some(address) = address else {
        ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
        return;
    };
    let width = width_bytes(operand.width);
    let (kind, target) = if operand.role == AccessRole::AddressAnchor {
        (XrefKind::Pointer, RegionKind::Unknown)
    } else {
        (XrefKind::Read, RegionKind::Data)
    };
    match peek(ctx, window, address, width) {
        Ok((_, to, _)) => out.xrefs.push(PendingXref {
            target_width: width,
            ..reference(slot.point, to, kind, Evidence::StaticReachable, target)
        }),
        Err(reason) => ctx.add_loss(reason, LossUnit::Xref, 1),
    }
}
