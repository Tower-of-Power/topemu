// SPDX-License-Identifier: MPL-2.0
//! Runs the cached SH-4 blocks of `top-sh7750` as host code (ADR-0095 §7).
//!
//! [`Sh4NativeBlocks`] is the backend behind
//! [`top_sh7750::play::NativeBlocks`]. The engine of the chip keeps the only
//! block cache, the page tracker, the budget and the clocks.
//!
//! # Model replaced (`docs/process/FAST-PATHS.md`)
//!
//! `top_sh7750::isa::execute_register`, `MOVA` and the branches of the cached
//! interpreter. The class is **Proved**: `tests/sh4_native_blocks.rs` compares
//! both after each step.
//!
//! # Segments
//!
//! A block is cut into segments. A segment is a run of register instructions,
//! with the branch that ends the block if it follows directly and its slot is a
//! register instruction too. Everything between segments is one
//! [`NativeContext::step`] per instruction: loads, stores, FPU arithmetic, cache
//! and mode instructions, and the privileged registers.
//!
//! The host code of a segment works on
//! [`Registers`](top_sh7750::regs::Registers) in place. It calls nothing, so
//! nothing of the guest changes under it, and it has one entry and no exit
//! before its last instruction.
//!
//! # Guards
//!
//! The engine checks the contract only with debug assertions. This is how it
//! holds in a release build:
//!
//! - **Budget.** A segment runs only if its worst case, a taken branch, fits
//!   what is left. If not, the backend returns and the interpreter finishes the
//!   block to the exact cycle.
//! - **Kinds.** Segments are built from kinds `Register` and `Mova` only, so
//!   nothing that is retired can fault, reach a device, drop the block or change
//!   the mode.
//! - **Mode.** `FMOV` depends on `FPSCR.SZ`. It comes from
//!   [`CompiledBlock::mode`], a part of the key of the block, and no instruction
//!   inside a segment changes it.
//! - **Address.** `MOVA` and the static branch targets are made from
//!   [`CompiledBlock::start_pc`], which is a part of the key too.
//! - **PC.** Host code never writes it. The engine does when a segment is
//!   retired, so between two segments PC is right for a fault.
//!
//! # Host memory
//!
//! Segments go into one W^X [`ExecutableArena`], sealed whenever a block runs. A
//! released block leaves its bytes behind. They come back when the engine clears
//! the backend, which it does by itself when `compile` answers `Full`.
//!
//! # Known costs, not measured
//!
//! - Each compiled block changes the protection of the whole arena twice. On
//!   ARM64 it also flushes the instruction cache over all written bytes.
//! - [`Sh4NativeConfig::min_instructions`] and the arena size are estimates.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§5, 7
//! - `crates/top-sh7750/src/play/native.rs` (the contract)
//! - `crates/top-sh7750/src/play/engine.rs` (`exec_decoded_op`,
//!   `exec_delayed_pair`)

use top_sh7750::play::{
    BlockTail, CompiledBlock, DecodedOp, NativeBlocks, NativeCompile, NativeContext, NativeFailure,
    NativeHandle, OpKind,
};
use top_sh7750::regs::Registers;

use crate::backend::{CompiledCode, EmitError, NativeCompiler};
use crate::context::BlockContext;
use crate::mem::{CompiledBlockHandle, ExecutableArena, MemError};
use crate::sh4::frontend::{SEGMENT_TAKEN, SegmentEnd, is_segment_op, lower_segment};

/// Host memory for code when the host does not choose.
const ARENA_BYTES: usize = 4 * 1024 * 1024;

/// Shortest segment worth a call into host code when the host does not choose.
const MIN_INSTRUCTIONS: u32 = 3;

/// Settings of [`Sh4NativeBlocks`]. They change speed only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh4NativeConfig {
    /// Host memory for code, rounded up to whole pages.
    pub arena_bytes: usize,
    /// Segments with fewer instructions stay with the interpreter. A taken
    /// delayed branch counts as two.
    pub min_instructions: u32,
}

impl Sh4NativeConfig {
    /// Returns the default settings.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            arena_bytes: ARENA_BYTES,
            min_instructions: MIN_INSTRUCTIONS,
        }
    }
}

impl Default for Sh4NativeConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// What the backend holds and has done.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sh4NativeStats {
    /// Blocks with host code now.
    pub blocks: usize,
    /// Bytes of the arena in use, with those of released blocks.
    pub code_bytes: usize,
    /// Guest instructions that ran as host code. The rest of a block ran
    /// through the interpreter.
    pub host_instructions: u64,
}

/// One segment of a block before it has host code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Plan {
    /// Index of its first instruction in the block.
    first: usize,
    /// Straight-line instructions, without the branch.
    straight: usize,
    end: SegmentEnd,
    /// Cycles and instructions when the branch is taken, which is the most it
    /// can cost.
    cycles: u64,
    instructions: u32,
}

impl Plan {
    fn new(ops: &[DecodedOp], first: usize, straight: usize, end: SegmentEnd) -> Self {
        let own = &ops[first..first + straight];
        let mut cycles: u64 = own.iter().map(|op| u64::from(op.issue_cycles)).sum();
        // A block has at most `MAX_BLOCK_OPS` instructions.
        #[allow(clippy::cast_possible_truncation)]
        let mut instructions = straight as u32;
        match end {
            SegmentEnd::Straight => {}
            SegmentEnd::Conditional(branch) => {
                // A taken branch costs one cycle more, except to `pc + 4`.
                cycles += u64::from(branch.issue_cycles) + 1;
                instructions += 1;
            }
            SegmentEnd::Delayed(pair) => {
                cycles += u64::from(pair.branch.issue_cycles) + u64::from(pair.slot.issue_cycles);
                instructions += 2;
            }
        }
        Self {
            first,
            straight,
            end,
            cycles,
            instructions,
        }
    }

    fn emit(
        &self,
        block: &CompiledBlock,
        compiler: NativeCompiler,
    ) -> Result<CompiledCode, EmitError> {
        #[allow(clippy::cast_possible_truncation)]
        let pc = block.start_pc.wrapping_add(2 * self.first as u32);
        let ops = &block.ops()[self.first..self.first + self.straight];
        compiler.compile(&lower_segment(pc, block.mode, ops, self.end)?)
    }
}

/// Cuts `block` into segments of at least `min_instructions`.
fn plan_segments(block: &CompiledBlock, min_instructions: u32) -> Vec<Plan> {
    let ops = block.ops();
    let mut plans = Vec::new();
    let mut first = 0;
    while first <= ops.len() {
        let rest = &ops[first..];
        let straight = rest.iter().take_while(|op| is_segment_op(**op)).count();
        let next = first + straight;
        let end = match (ops.get(next), block.tail) {
            (Some(op), _) if op.kind == OpKind::ConditionalBranch => SegmentEnd::Conditional(*op),
            (None, BlockTail::DelayedBranch(pair)) if is_segment_op(pair.slot) => {
                SegmentEnd::Delayed(pair)
            }
            _ => SegmentEnd::Straight,
        };
        let plan = Plan::new(ops, first, straight, end);
        if plan.instructions >= min_instructions.max(1) {
            plans.push(plan);
        }
        // The instruction that ended the segment is a step or its branch.
        first = next + 1;
    }
    plans
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    plan: Plan,
    code: CompiledBlockHandle,
}

/// Runs the register instructions and branches of SH-4 blocks as host code.
///
/// The host creates it and gives it to
/// [`Sh4PlayEngine::set_native_blocks`](top_sh7750::play::Sh4PlayEngine::set_native_blocks).
/// It stays on the thread that created it.
#[derive(Debug)]
pub struct Sh4NativeBlocks {
    compiler: NativeCompiler,
    arena: ExecutableArena,
    min_instructions: u32,
    /// Handle of `blocks[0]`. Handles are never used twice, so an old one is
    /// not mistaken for a new one.
    first_handle: u64,
    /// The segments of each block since the last clear. Empty means released.
    blocks: Vec<Box<[Segment]>>,
    live: usize,
    host_instructions: u64,
}

impl Sh4NativeBlocks {
    /// Reserves the host memory.
    ///
    /// # Errors
    /// [`MemError::UnsupportedPlatform`] if there is no code generator for this
    /// processor or system, and any other [`MemError`] if the system refuses
    /// the memory. Blocks then stay with the interpreter.
    pub fn new(config: Sh4NativeConfig) -> Result<Self, MemError> {
        let compiler = NativeCompiler::host().ok_or(MemError::UnsupportedPlatform)?;
        Ok(Self {
            compiler,
            arena: ExecutableArena::new(config.arena_bytes)?,
            min_instructions: config.min_instructions,
            first_handle: 0,
            blocks: Vec::new(),
            live: 0,
            host_instructions: 0,
        })
    }

    /// Returns the counters.
    #[must_use]
    pub const fn stats(&self) -> Sh4NativeStats {
        Sh4NativeStats {
            blocks: self.live,
            code_bytes: self.arena.used(),
            host_instructions: self.host_instructions,
        }
    }

    fn index(&self, handle: NativeHandle) -> Option<usize> {
        usize::try_from(handle.0.checked_sub(self.first_handle)?).ok()
    }

    /// Copies the code of all segments of one block into the arena.
    ///
    /// The arena can fill up between two segments. The segments written before
    /// that stay in it without a handle, and only [`NativeBlocks::clear`] gives
    /// their room back. The caller therefore has to report
    /// [`NativeCompile::Full`], after which the engine always calls `clear`.
    fn write(
        &mut self,
        plans: &[Plan],
        codes: &[CompiledCode],
    ) -> Result<Box<[Segment]>, MemError> {
        plans
            .iter()
            .zip(codes)
            .map(|(plan, code)| {
                Ok(Segment {
                    plan: *plan,
                    code: self.arena.write_block(code.arch, &code.bytes)?,
                })
            })
            .collect()
    }
}

impl NativeBlocks for Sh4NativeBlocks {
    fn compile(&mut self, block: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
        let plans = plan_segments(block, self.min_instructions);
        let codes: Result<Vec<_>, _> = plans
            .iter()
            .map(|plan| plan.emit(block, self.compiler))
            .collect();
        let codes = match codes {
            Ok(codes) if !codes.is_empty() => codes,
            _ => return Ok(NativeCompile::Refused),
        };

        self.arena
            .reopen_for_write()
            .map_err(|_| NativeFailure("the system did not let the code memory be written"))?;
        let written = self.write(&plans, &codes);
        // Sealed again in any case: the blocks before this one still run.
        self.arena
            .seal()
            .map_err(|_| NativeFailure("the system did not let the code memory be executed"))?;
        match written {
            Ok(segments) => {
                let handle = NativeHandle(self.first_handle + self.blocks.len() as u64);
                self.blocks.push(segments);
                self.live += 1;
                Ok(NativeCompile::Ready(handle))
            }
            Err(MemError::OutOfMemory { .. }) => Ok(NativeCompile::Full),
            Err(_) => Err(NativeFailure("the code memory did not take a block")),
        }
    }

    fn run(
        &mut self,
        handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure> {
        let segments = self
            .index(handle)
            .and_then(|index| self.blocks.get(index))
            .filter(|segments| !segments.is_empty())
            .ok_or(NativeFailure("the engine used a handle without host code"))?;
        for Segment { plan, code } in segments {
            while context.position() < plan.first {
                if !context.step() {
                    return Ok(());
                }
            }
            if plan.cycles > context.remaining_cycles()
                || plan.instructions > context.remaining_instructions()
            {
                return Ok(());
            }

            let before = context.remaining_instructions();
            let branch = execute(&self.arena, *code, context.registers_mut())?;
            context.retire(plan.straight);
            if plan.end != SegmentEnd::Straight {
                context.retire_branch(branch.taken, branch.target);
            }
            // What the context booked. The slot of a branch that is not taken
            // has not run and is not in it.
            let booked = before - context.remaining_instructions();
            self.host_instructions = self.host_instructions.wrapping_add(u64::from(booked));
        }
        Ok(())
    }

    fn release(&mut self, handle: NativeHandle) {
        let segments = self
            .index(handle)
            .and_then(|index| self.blocks.get_mut(index))
            .filter(|segments| !segments.is_empty());
        if let Some(segments) = segments {
            *segments = Box::default();
            self.live -= 1;
        }
    }

    fn clear(&mut self) {
        self.first_handle += self.blocks.len() as u64;
        self.blocks.clear();
        self.live = 0;
        // If the system refuses, the next `compile` meets the same refusal and
        // reports it. Nothing runs before that: there is no handle left.
        let _ = self.arena.reset();
    }
}

/// Where the branch of a segment goes. Without meaning if it has none.
struct BranchOutcome {
    taken: bool,
    target: u32,
}

/// Runs one segment on `registers`.
#[allow(unsafe_code)]
fn execute(
    arena: &ExecutableArena,
    code: CompiledBlockHandle,
    registers: &mut Registers,
) -> Result<BranchOutcome, NativeFailure> {
    let guest = core::ptr::from_mut(registers).cast::<u8>();
    let mut context = BlockContext::new(guest, 0, 0, core::ptr::null());
    // SAFETY: the three conditions of `ExecutableArena::execute`.
    // 1. `code` came from `write_block` of this arena with what the compiler of
    //    this host emitted, and `clear` drops every handle before the arena
    //    starts over. The arena checks its state, the generation and the bounds.
    // 2. `guest` comes from the `&mut Registers` of the caller, which lives past
    //    the call and is not used during it. `lower_segment` reaches the guest
    //    only through `registers_offset`, so every access is one aligned `u32`
    //    field of `Registers`. `context` is a local of its own.
    // 3. A segment has no `CallHelper`, so the null helper table is never read.
    //
    // Who holds what: `registers` is lent by the `NativeContext`, which has the
    // only `&mut` to the chip, the bus and the engine and is borrowed for as
    // long. The host code calls nothing, so no second borrow of any of them, or
    // of the block in the cache, can begin before it returns.
    unsafe { arena.execute(code, &mut context) }
        .map_err(|_| NativeFailure("the code memory did not run a block"))?;
    Ok(BranchOutcome {
        taken: context.exit_aux == SEGMENT_TAKEN,
        // A guest address has 32 bits.
        #[allow(clippy::cast_possible_truncation)]
        target: context.next_pc as u32,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use top_sh7750::decode::{self, Op, flag};
    use top_sh7750::play::{DelayedPair, mode_bits};

    use super::*;
    use crate::ir::IrOp;
    use crate::regalloc::X64Abi;

    /// Every supported host, whichever one the test runs on.
    const HOSTS: [NativeCompiler; 3] = [
        NativeCompiler::X86_64(X64Abi::SysV),
        NativeCompiler::X86_64(X64Abi::Win64),
        NativeCompiler::AArch64,
    ];

    const PC: u32 = 0x8C00_1000;

    fn decoded(word: u16, kind: OpKind) -> Option<DecodedOp> {
        let entry = decode::lookup(word)?;
        Some(DecodedOp {
            word,
            op: entry.op,
            flags: entry.flags,
            issue_cycles: 1,
            kind,
        })
    }

    /// Up to eight encodings of each instruction that a segment can hold.
    fn segment_ops() -> Vec<DecodedOp> {
        let mut by_op: BTreeMap<u8, Vec<DecodedOp>> = BTreeMap::new();
        for index in 0..=u16::MAX {
            // An odd factor visits every word once, with mixed operands early.
            let word = index.wrapping_mul(0x9E37);
            let kind = match decode::lookup(word).map(|entry| (entry.op, entry.flags)) {
                Some((_, flags)) if flags & (flag::MEMORY | flag::DELAYED) != 0 => continue,
                Some((Op::Mova, _)) => OpKind::Mova,
                Some(_) => OpKind::Register,
                None => continue,
            };
            let op = decoded(word, kind).expect("defined");
            let ops = by_op.entry(op.op as u8).or_default();
            if is_segment_op(op) && ops.len() < 8 {
                ops.push(op);
            }
        }
        by_op.into_values().flatten().collect()
    }

    #[test]
    fn segments_compile_for_every_host_and_call_nothing() {
        let conditional = decoded(0x8902, OpKind::ConditionalBranch).expect("BT");
        let branches = [0x432B, 0x430B, 0x000B, 0x8D02, 0x0303, 0xB010]
            .map(|word| decoded(word, OpKind::DelayedBranch).expect("delayed branch"));
        let ops = segment_ops();
        assert!(ops.len() > 300, "{} encodings", ops.len());
        for (index, op) in ops.iter().enumerate() {
            let delayed = SegmentEnd::Delayed(DelayedPair {
                branch: branches[index % branches.len()],
                slot: *op,
            });
            let ends = [
                SegmentEnd::Straight,
                SegmentEnd::Conditional(conditional),
                delayed,
            ];
            for end in ends {
                for mode in [mode_bits::SR_MD, mode_bits::SR_MD | mode_bits::FPSCR_SZ] {
                    let ir = lower_segment(PC, mode, &[*op], end).expect("valid IR");
                    assert!(
                        !ir.ops()
                            .iter()
                            .any(|ir_op| matches!(ir_op, IrOp::CallHelper { .. })),
                        "{op:?} calls a helper"
                    );
                    for host in HOSTS {
                        let code = host.compile(&ir);
                        assert!(code.is_ok(), "{op:?} for {host:?}: {code:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn instructions_that_need_the_engine_are_not_in_segments() {
        for (word, kind) in [
            (0x6012, OpKind::Memory),       // MOV.L @R1, R0
            (0xF010, OpKind::FpuArith),     // FADD FR1, FR0
            (0x400E, OpKind::ModeRegister), // LDC R0, SR
            (0xF3FD, OpKind::ModeRegister), // FSCHG
            (0x0093, OpKind::CacheBlock),   // OCBI @R0
            (0x402E, OpKind::Register),     // LDC R0, VBR
            (0x0032, OpKind::Register),     // STC SSR, R0
        ] {
            let op = decoded(word, kind).expect("defined");
            assert!(!is_segment_op(op), "{op:?}");
        }
    }
}
