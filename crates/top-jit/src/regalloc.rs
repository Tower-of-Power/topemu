// SPDX-License-Identifier: MPL-2.0
//! Deterministic linear-scan register allocator and fixed-register ABI contract
//! (ADR-0095 §5.4).
//!
//! Uses only [`BTreeMap`], [`BTreeSet`], and fixed-order slices — never
//! `HashMap` or randomized hash seeds — so identical [`IrBlock`] inputs always
//! produce byte-identical [`RegAllocPlan`] assignments on every host.
//!
//! # Pinned Registers (ADR-0095 §5.4)
//!
//! - **x86-64 (`SysV` AMD64 & Win64):**
//!   - `r12` (12) = `BlockContext*`
//!   - `r13` (13) = `remaining_cycles`
//!   - `rbp` (5), `rsp` (4) = frame / stack pointer
//!   - `rax` (0), `rcx` (1), `rdx` (2), `r10` (10), `r11` (11) = emitter scratch
//!   - Callee-saved allocatable: `SysV` `[rbx (3), r14 (14), r15 (15)]`;
//!     Win64 `[rbx (3), r14 (14), r15 (15), rsi (6), rdi (7)]`.
//!   - Caller-saved allocatable (for intervals not crossing `CallHelper`):
//!     `SysV` `[r8 (8), r9 (9), rsi (6), rdi (7)]`; Win64 `[r8 (8), r9 (9)]`.
//! - **ARM64 (AAPCS64 & Apple Darwin):**
//!   - `x18` (18) = platform-reserved (never touched)
//!   - `x19` (19) = `BlockContext*`
//!   - `x20` (20) = `remaining_cycles`
//!   - `x29` (29), `x30` (30), `sp` (31) = FP / LR / 16-byte aligned SP
//!   - `x9` (9), `x10` (10), `x11` (11), `x16` (16), `x17` (17) = emitter scratch
//!   - Callee-saved allocatable: `x21..=x28` (`[21, 22, 23, 24, 25, 26, 27, 28]`).
//!   - Caller-saved allocatable (for intervals not crossing `CallHelper`):
//!     `x12..=x15` (`[12, 13, 14, 15]`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::ir::{IrBlock, IrOp, IrValidateError, LabelId, VReg};

/// Target host CPU architecture for code emission and register allocation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TargetArch {
    /// 64-bit x86-64 (`K-04`).
    X86_64,
    /// 64-bit ARM64 / `AArch64` (`K-05`).
    AArch64,
}

impl TargetArch {
    /// Returns the architecture of the current compilation target, if supported
    /// by a native back-end.
    #[must_use]
    pub const fn host() -> Option<Self> {
        #[cfg(target_arch = "x86_64")]
        {
            Some(Self::X86_64)
        }
        #[cfg(target_arch = "aarch64")]
        {
            Some(Self::AArch64)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            None
        }
    }
}

/// x86-64 C-ABI calling convention variant.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum X64Abi {
    /// System V AMD64 ABI (Linux, BSD, macOS x86-64).
    SysV,
    /// Microsoft x64 ABI (Windows x86-64; 32-byte shadow space, `rsi`/`rdi` callee-saved).
    Win64,
}

impl X64Abi {
    /// Returns the x86-64 ABI matching the current OS.
    #[must_use]
    pub const fn host() -> Self {
        #[cfg(windows)]
        {
            Self::Win64
        }
        #[cfg(not(windows))]
        {
            Self::SysV
        }
    }
}

/// Host register class.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HostRegClass {
    /// 64-bit general-purpose integer register (also addresses 32-bit sub-registers).
    Gpr,
}

/// Concrete storage assigned to one virtual register.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HostLocation {
    /// Hardware register encoding (`0..=15` on x86-64, `0..=30` on ARM64).
    Reg(u8),
    /// Zero-based 8-byte spill slot inside the block's stack frame.
    Spill(u32),
}

/// Computed liveness interval for one virtual register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveInterval {
    pub vreg: VReg,
    pub class: HostRegClass,
    pub start: usize,
    pub end: usize,
    /// `true` if the virtual register is live across at least one `CallHelper`
    /// and therefore may only occupy a callee-saved register or a stack spill.
    pub crosses_call: bool,
}

/// Target register pool description consumed by [`allocate_registers`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TargetRegConfig {
    pub arch: TargetArch,
    pub ctx_reg: u8,
    pub cycles_reg: u8,
    /// Caller-saved allocatable GPRs in deterministic preference order.
    pub caller_saved: &'static [u8],
    /// Callee-saved allocatable GPRs in deterministic preference order.
    pub callee_saved: &'static [u8],
}

const X64_SYSV_CALLER_SAVED: &[u8] = &[8, 9, 6, 7]; // r8, r9, rsi, rdi
const X64_SYSV_CALLEE_SAVED: &[u8] = &[3, 14, 15]; // rbx, r14, r15

const X64_WIN64_CALLER_SAVED: &[u8] = &[8, 9]; // r8, r9
const X64_WIN64_CALLEE_SAVED: &[u8] = &[3, 14, 15, 6, 7]; // rbx, r14, r15, rsi, rdi

const A64_CALLER_SAVED: &[u8] = &[12, 13, 14, 15]; // x12..=x15
const A64_CALLEE_SAVED: &[u8] = &[21, 22, 23, 24, 25, 26, 27, 28]; // x21..=x28

impl TargetRegConfig {
    /// Returns the register configuration for x86-64 under `abi`.
    #[must_use]
    pub const fn x86_64(abi: X64Abi) -> Self {
        match abi {
            X64Abi::SysV => Self {
                arch: TargetArch::X86_64,
                ctx_reg: 12,    // r12
                cycles_reg: 13, // r13
                caller_saved: X64_SYSV_CALLER_SAVED,
                callee_saved: X64_SYSV_CALLEE_SAVED,
            },
            X64Abi::Win64 => Self {
                arch: TargetArch::X86_64,
                ctx_reg: 12,    // r12
                cycles_reg: 13, // r13
                caller_saved: X64_WIN64_CALLER_SAVED,
                callee_saved: X64_WIN64_CALLEE_SAVED,
            },
        }
    }

    /// Returns the register configuration for ARM64 (AAPCS64 / Apple Darwin).
    #[must_use]
    pub const fn aarch64() -> Self {
        Self {
            arch: TargetArch::AArch64,
            ctx_reg: 19,    // x19
            cycles_reg: 20, // x20
            caller_saved: A64_CALLER_SAVED,
            callee_saved: A64_CALLEE_SAVED,
        }
    }
}

/// Complete deterministic allocation result for one [`IrBlock`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegAllocPlan {
    /// Target architecture this plan was computed for.
    pub arch: TargetArch,
    /// Pinned register holding `BlockContext*`.
    pub ctx_reg: u8,
    /// Pinned register holding `remaining_cycles`.
    pub cycles_reg: u8,
    /// Storage location for every referenced `VReg`, keyed deterministically.
    pub assignments: BTreeMap<VReg, HostLocation>,
    /// Computed live intervals in deterministic `(start, vreg)` order.
    pub intervals: Vec<LiveInterval>,
    /// Allocatable callee-saved registers actually used by this block (must be
    /// saved in prologue and restored in epilogue, in addition to pinned regs).
    pub used_callee_saved: Vec<u8>,
    /// Number of 8-byte spill slots required in the stack frame.
    pub spill_slots: u32,
}

impl RegAllocPlan {
    /// Looks up the assigned [`HostLocation`] for `vreg`.
    #[must_use]
    pub fn location(&self, vreg: VReg) -> Option<HostLocation> {
        self.assignments.get(&vreg).copied()
    }
}

/// Register allocation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegAllocError {
    /// Input block failed structural validation.
    InvalidIr(IrValidateError),
    /// Spill slot count exceeded `u32::MAX`.
    SpillOverflow,
}

impl fmt::Display for RegAllocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidIr(err) => write!(f, "invalid IR: {err}"),
            Self::SpillOverflow => write!(f, "register spill slot limit exceeded"),
        }
    }
}

impl std::error::Error for RegAllocError {}

fn solve_liveness(ops: &[IrOp]) -> (Vec<BTreeSet<VReg>>, Vec<BTreeSet<VReg>>) {
    let n = ops.len();
    let mut label_pos: BTreeMap<LabelId, usize> = BTreeMap::new();
    for (i, op) in ops.iter().enumerate() {
        if let IrOp::Label(label) = *op {
            label_pos.insert(label, i);
        }
    }

    let mut live_in: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); n];
    let mut live_out: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); n];

    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..n).rev() {
            let mut new_out = BTreeSet::new();
            match ops[i] {
                IrOp::Exit { .. } | IrOp::ExitDynamic { .. } => {}
                IrOp::Jump { target } => {
                    if let Some(&t) = label_pos.get(&target) {
                        new_out.extend(live_in[t].iter().copied());
                    }
                }
                IrOp::CondBranch { target, .. } => {
                    if i + 1 < n {
                        new_out.extend(live_in[i + 1].iter().copied());
                    }
                    if let Some(&t) = label_pos.get(&target) {
                        new_out.extend(live_in[t].iter().copied());
                    }
                }
                _ => {
                    if i + 1 < n {
                        new_out.extend(live_in[i + 1].iter().copied());
                    }
                }
            }

            let mut new_in = new_out.clone();
            if let Some(def) = ops[i].def() {
                new_in.remove(&def);
            }
            ops[i].for_each_use(|u| {
                new_in.insert(u);
            });

            if new_out != live_out[i] || new_in != live_in[i] {
                live_out[i] = new_out;
                live_in[i] = new_in;
                changed = true;
            }
        }
    }

    (live_in, live_out)
}

/// Computes exact backward-dataflow liveness intervals for `block`.
///
/// Handles forward branches, backward loops, multiple definitions, and
/// `CallHelper` live-through crossings deterministically using ordered sets.
#[must_use]
pub fn compute_live_intervals(block: &IrBlock) -> Vec<LiveInterval> {
    let ops = block.ops();
    if ops.is_empty() {
        return Vec::new();
    }

    let (live_in, live_out) = solve_liveness(ops);

    // Collect min/max positions and call crossings for every referenced VReg.
    let mut spans: BTreeMap<VReg, (usize, usize, bool)> = BTreeMap::new();
    let mut record = |vreg: VReg, pos: usize| {
        spans
            .entry(vreg)
            .and_modify(|(start, end, _)| {
                if pos < *start {
                    *start = pos;
                }
                if pos > *end {
                    *end = pos;
                }
            })
            .or_insert((pos, pos, false));
    };

    for (i, op) in ops.iter().enumerate() {
        if let Some(def) = op.def() {
            record(def, i);
        }
        op.for_each_use(|u| record(u, i));
        for &v in &live_in[i] {
            record(v, i);
        }
        for &v in &live_out[i] {
            record(v, i);
        }
    }

    // Mark every vreg live across a CallHelper (present in live_out[c] and not
    // freshly defined by that CallHelper).
    for (i, op) in ops.iter().enumerate() {
        if let IrOp::CallHelper { dst, .. } = *op {
            for &v in &live_out[i] {
                if dst != Some(v)
                    && let Some((_, _, crosses)) = spans.get_mut(&v)
                {
                    *crosses = true;
                }
            }
        }
    }

    let mut intervals: Vec<LiveInterval> = spans
        .into_iter()
        .map(|(vreg, (start, end, crosses_call))| LiveInterval {
            vreg,
            class: HostRegClass::Gpr,
            start,
            end,
            crosses_call,
        })
        .collect();

    // Canonical deterministic ordering: ascending start, then ascending end, then vreg id.
    intervals.sort_by_key(|iv| (iv.start, iv.end, iv.vreg));
    intervals
}

fn reg_rank(pool: &[u8], reg: u8) -> usize {
    pool.iter().position(|&r| r == reg).unwrap_or(usize::MAX)
}

fn expire_finished(
    active: &mut Vec<(usize, VReg, u8, bool)>,
    start: usize,
    config: TargetRegConfig,
    free_volatile: &mut Vec<u8>,
    free_preserved: &mut Vec<u8>,
) {
    let mut i = 0;
    while i < active.len() {
        if active[i].0 < start {
            let (_, _, reg, is_preserved) = active.remove(i);
            if is_preserved {
                free_preserved.push(reg);
                free_preserved.sort_by_key(|&r| reg_rank(config.callee_saved, r));
            } else {
                free_volatile.push(reg);
                free_volatile.sort_by_key(|&r| reg_rank(config.caller_saved, r));
            }
        } else {
            i += 1;
        }
    }
}

/// Runs deterministic linear-scan register allocation for `block` under `config`.
///
/// # Errors
/// Returns [`RegAllocError`] if `block` is structurally invalid or requires
/// more than `u32::MAX` spill slots.
pub fn allocate_registers(
    block: &IrBlock,
    config: TargetRegConfig,
) -> Result<RegAllocPlan, RegAllocError> {
    block.validate().map_err(RegAllocError::InvalidIr)?;

    let intervals = compute_live_intervals(block);
    let mut assignments: BTreeMap<VReg, HostLocation> = BTreeMap::new();
    let mut used_callee_set: BTreeSet<u8> = BTreeSet::new();

    // Track active register-allocated intervals as (end_pos, vreg, phys_reg, is_preserved).
    let mut active: Vec<(usize, VReg, u8, bool)> = Vec::new();
    // Free pools maintained in deterministic order matching TargetRegConfig preference.
    let mut free_volatile: Vec<u8> = config.caller_saved.to_vec();
    let mut free_preserved: Vec<u8> = config.callee_saved.to_vec();
    let mut next_spill: u32 = 0;

    for &iv in &intervals {
        expire_finished(
            &mut active,
            iv.start,
            config,
            &mut free_volatile,
            &mut free_preserved,
        );

        let chosen = if iv.crosses_call {
            if free_preserved.is_empty() {
                None
            } else {
                Some((free_preserved.remove(0), true))
            }
        } else if !free_volatile.is_empty() {
            Some((free_volatile.remove(0), false))
        } else if !free_preserved.is_empty() {
            Some((free_preserved.remove(0), true))
        } else {
            None
        };

        if let Some((reg, is_preserved)) = chosen {
            if is_preserved {
                used_callee_set.insert(reg);
            }
            assignments.insert(iv.vreg, HostLocation::Reg(reg));
            active.push((iv.end, iv.vreg, reg, is_preserved));
            active.sort_by_key(|&(end, vreg, _, _)| (end, vreg));
        } else {
            let candidate_idx = active
                .iter()
                .enumerate()
                .rev()
                .find(|&(_, &(_, _, _, is_preserved))| !iv.crosses_call || is_preserved)
                .map(|(idx, _)| idx);

            if let Some(idx) = candidate_idx
                && active[idx].0 > iv.end
            {
                let (_, victim_vreg, reg, is_preserved) = active.remove(idx);
                let slot = next_spill;
                next_spill = next_spill
                    .checked_add(1)
                    .ok_or(RegAllocError::SpillOverflow)?;
                assignments.insert(victim_vreg, HostLocation::Spill(slot));
                assignments.insert(iv.vreg, HostLocation::Reg(reg));
                active.push((iv.end, iv.vreg, reg, is_preserved));
                active.sort_by_key(|&(end, vreg, _, _)| (end, vreg));
            } else {
                let slot = next_spill;
                next_spill = next_spill
                    .checked_add(1)
                    .ok_or(RegAllocError::SpillOverflow)?;
                assignments.insert(iv.vreg, HostLocation::Spill(slot));
            }
        }
    }

    // Preserve deterministic canonical order for prologue/epilogue saving.
    let used_callee_saved: Vec<u8> = config
        .callee_saved
        .iter()
        .copied()
        .filter(|r| used_callee_set.contains(r))
        .collect();

    Ok(RegAllocPlan {
        arch: config.arch,
        ctx_reg: config.ctx_reg,
        cycles_reg: config.cycles_reg,
        assignments,
        intervals,
        used_callee_saved,
        spill_slots: next_spill,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{ExitKind, HelperId};
    use crate::ir::{Cond, IrBuilder, Width};

    #[test]
    fn call_crossing_vreg_gets_callee_saved_or_spill() {
        let mut b = IrBuilder::new();
        let a = b.const_u64(1);
        let z = b.const_u64(0);
        let res = b.vreg();
        b.push(IrOp::CallHelper {
            helper: HelperId::BusRead,
            dst: Some(res),
            args: [a, z, z],
        });
        let sum = b.vreg();
        b.push(IrOp::Add {
            width: Width::W64,
            dst: sum,
            lhs: a,
            rhs: res,
        });
        b.push(IrOp::StoreGuest64 {
            offset: 0,
            src: sum,
        });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0x100,
            aux: 0,
        });
        let block = b.build().expect("valid IR");

        for config in [
            TargetRegConfig::x86_64(X64Abi::SysV),
            TargetRegConfig::x86_64(X64Abi::Win64),
            TargetRegConfig::aarch64(),
        ] {
            let plan = allocate_registers(&block, config).expect("regalloc");
            let loc_a = plan.location(a).expect("a assigned");
            match loc_a {
                HostLocation::Reg(r) => {
                    assert!(
                        config.callee_saved.contains(&r),
                        "call-crossing vreg {a:?} got non-callee-saved reg {r} on {:?}",
                        config.arch
                    );
                }
                HostLocation::Spill(_) => {}
            }
        }
    }

    #[test]
    fn high_pressure_spills_deterministically() {
        let mut b = IrBuilder::new();
        let mut regs = Vec::new();
        for i in 0..20u64 {
            regs.push(b.const_u64(i + 1));
        }
        let mut acc = regs[0];
        for &r in &regs[1..] {
            let next = b.vreg();
            b.push(IrOp::Add {
                width: Width::W64,
                dst: next,
                lhs: acc,
                rhs: r,
            });
            acc = next;
        }
        b.push(IrOp::StoreGuest64 {
            offset: 0,
            src: acc,
        });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        let block = b.build().expect("valid IR");

        let plan1 = allocate_registers(&block, TargetRegConfig::x86_64(X64Abi::SysV)).unwrap();
        let plan2 = allocate_registers(&block, TargetRegConfig::x86_64(X64Abi::SysV)).unwrap();
        assert_eq!(plan1, plan2);
        assert!(plan1.spill_slots > 0);
    }

    #[test]
    fn loop_back_edge_keeps_loop_invariant_vreg_live() {
        let mut b = IrBuilder::new();
        let step = b.const_u32(1);
        let limit = b.const_u32(10);
        let counter = b.const_u32(0);
        let loop_lbl = b.label();
        b.bind_label(loop_lbl);
        b.push(IrOp::Add {
            width: Width::W32,
            dst: counter,
            lhs: counter,
            rhs: step,
        });
        // Define a temporary after `step` was last used inside the loop.
        let tmp = b.const_u32(42);
        b.push(IrOp::StoreGuest32 {
            offset: 0,
            src: tmp,
        });
        b.push(IrOp::CondBranch {
            width: Width::W32,
            cond: Cond::Ult,
            lhs: counter,
            rhs: limit,
            target: loop_lbl,
        });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0,
            aux: 0,
        });
        let block = b.build().expect("valid IR");
        let plan = allocate_registers(&block, TargetRegConfig::x86_64(X64Abi::SysV)).unwrap();
        assert_ne!(
            plan.location(step),
            plan.location(tmp),
            "loop-invariant `step` must not alias temporary `tmp` inside the loop"
        );
    }
}
