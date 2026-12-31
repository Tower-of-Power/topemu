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
    //    only at the register offsets of `frontend`, so every access is one
    //    aligned `u32` inside `Registers`. `context` is a local of its own.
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
    use core::mem::offset_of;
    use std::collections::BTreeMap;

    use top_sh7750::chip::{BURST, External, Sh7750};
    use top_sh7750::cpu::Event;
    use top_sh7750::decode::{self, Op, flag};
    use top_sh7750::play::{DelayedPair, mode_bits, pack_mode};
    use top_sh7750::regs::{fpscr, sr};

    use super::*;
    use crate::ir::{IrBlock, IrOp};
    use crate::ir_interp::{NoopHelperHost, interpret_block};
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

    /// Compiles `ir` for every host, twice: the code depends on nothing else.
    fn assert_compiles(ir: &IrBlock) {
        assert!(
            !ir.ops()
                .iter()
                .any(|op| matches!(op, IrOp::CallHelper { .. })),
            "a segment calls a helper: {ir:?}"
        );
        for host in HOSTS {
            let [first, second] = [(); 2].map(|()| {
                host.compile(ir)
                    .unwrap_or_else(|error| panic!("{host:?}: {error} in {ir:?}"))
            });
            assert!(!first.bytes.is_empty(), "{host:?}: no code for {ir:?}");
            assert_eq!(first.bytes, second.bytes, "{host:?}: {ir:?}");
        }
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
                    assert_compiles(&ir);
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

    /// Every register with its place in [`Registers`].
    fn fields(registers: &mut Registers) -> Vec<(usize, &mut u32)> {
        let arrays = [
            (offset_of!(Registers, r), registers.r.as_mut_slice()),
            (
                offset_of!(Registers, r_bank),
                registers.r_bank.as_mut_slice(),
            ),
            (offset_of!(Registers, fr), registers.fr.as_mut_slice()),
            (offset_of!(Registers, xf), registers.xf.as_mut_slice()),
        ];
        let mut fields = vec![
            (offset_of!(Registers, pc), &mut registers.pc),
            (offset_of!(Registers, pr), &mut registers.pr),
            (offset_of!(Registers, sr), &mut registers.sr),
            (offset_of!(Registers, ssr), &mut registers.ssr),
            (offset_of!(Registers, spc), &mut registers.spc),
            (offset_of!(Registers, sgr), &mut registers.sgr),
            (offset_of!(Registers, gbr), &mut registers.gbr),
            (offset_of!(Registers, vbr), &mut registers.vbr),
            (offset_of!(Registers, dbr), &mut registers.dbr),
            (offset_of!(Registers, mach), &mut registers.mach),
            (offset_of!(Registers, macl), &mut registers.macl),
            (offset_of!(Registers, fpscr), &mut registers.fpscr),
            (offset_of!(Registers, fpul), &mut registers.fpul),
        ];
        for (start, values) in arrays {
            let places = (start..).step_by(4);
            fields.extend(places.zip(values));
        }
        fields
    }

    /// Runs the IR of a segment that ends with a taken branch.
    fn interpret(ir: &IrBlock, registers: &mut Registers) {
        let mut bytes = vec![0; size_of::<Registers>()];
        for (at, value) in fields(registers) {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let outcome = interpret_block(ir, &mut bytes, 0, &mut NoopHelperHost, 100_000)
            .expect("a segment always ends");
        assert_eq!(outcome.exit_aux, SEGMENT_TAKEN);
        for (at, value) in fields(registers) {
            *value = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
        }
        registers.pc = u32::try_from(outcome.next_pc).expect("a guest address");
    }

    /// A program at [`PC`] that touches no memory.
    struct Program<'a>(&'a [u16]);

    impl External for Program<'_> {
        fn read8(&mut self, address: u32) -> u8 {
            unreachable!("read8 at {address:#x}")
        }
        fn read16(&mut self, address: u32) -> u16 {
            self.0[(address - (PC & 0x1FFF_FFFF)) as usize / 2]
        }
        fn read32(&mut self, address: u32) -> u32 {
            unreachable!("read32 at {address:#x}")
        }
        fn read_burst(&mut self, address: u32) -> [u8; BURST] {
            unreachable!("read_burst at {address:#x}")
        }
        fn write8(&mut self, address: u32, _value: u8) {
            unreachable!("write8 at {address:#x}")
        }
        fn write16(&mut self, address: u32, _value: u16) {
            unreachable!("write16 at {address:#x}")
        }
        fn write32(&mut self, address: u32, _value: u32) {
            unreachable!("write32 at {address:#x}")
        }
        fn write_burst(&mut self, address: u32, _data: &[u8; BURST]) {
            unreachable!("write_burst at {address:#x}")
        }
    }

    fn chip() -> Sh7750 {
        let mut chip = Sh7750::power_on(0, 0x0402_05C1);
        chip.cpu.regs.set_sr(sr::MD);
        chip.cpu.regs.pc = PC;
        chip
    }

    /// Translates `straight` and `end` into one segment and compares its IR,
    /// run by the interpreter of this crate, with the reference processor. This
    /// needs no code for the host, so it also finds a defect of the translation
    /// that all code generators would share.
    fn assert_ir_matches_the_reference(
        chip: &mut Sh7750,
        words: &[u16],
        straight: usize,
        end: SegmentEnd,
    ) {
        let ops: Vec<DecodedOp> = words[..straight]
            .iter()
            .map(|word| {
                let is_mova = decode::lookup(*word).is_some_and(|entry| entry.op == Op::Mova);
                let kind = if is_mova {
                    OpKind::Mova
                } else {
                    OpKind::Register
                };
                let op = decoded(*word, kind).expect("defined");
                assert!(is_segment_op(op), "{op:?}");
                op
            })
            .collect();
        let mode = pack_mode(&chip.cpu.regs, &chip.on_chip.mmu);
        let ir = lower_segment(PC, mode, &ops, end).expect("valid IR");
        assert_compiles(&ir);
        let mut after = chip.cpu.regs;
        interpret(&ir, &mut after);

        // The branch and its slot are one step.
        for _ in 0..=straight {
            let event = chip.step(&mut Program(words));
            assert!(
                matches!(event, Event::Executed | Event::ExecutedPair),
                "{event:?}"
            );
        }
        assert_eq!(after, chip.cpu.regs);
    }

    #[test]
    fn integer_ir_matches_the_reference() {
        let mut chip = chip();
        chip.cpu.regs.r[..9].copy_from_slice(&[
            0x1234_5678,
            0x8000_0001,
            0x7FFF_FFFF,
            0xFFFF_FFFE, // -2
            5,
            0x00AB_CDEF,
            0x1200_5600,
            3,
            0xFFFF_FFE0, // -32, an edge of SHAD and SHLD
        ]);
        chip.cpu.regs.pr = PC + 0x100;
        let words = [
            0x6903, // MOV R0, R9
            0x6998, // SWAP.B R9, R9
            0x6A99, // SWAP.W R9, R10
            0x2A5D, // XTRCT R5, R10
            0x6B5E, // EXTS.B R5, R11
            0x6C5F, // EXTS.W R5, R12
            0x6D5C, // EXTU.B R5, R13
            0x6E5D, // EXTU.W R5, R14
            0x0018, // SETT
            0x321E, // ADDC R1, R2
            0x321F, // ADDV R1, R2
            0x312A, // SUBC R2, R1
            0x321B, // SUBV R1, R2
            0x3578, // SUB R7, R5
            0x6B3B, // NEG R3, R11
            0x6C3A, // NEGC R3, R12
            0x3600, // CMP/EQ R0, R6
            0x3212, // CMP/HS R1, R2
            0x3133, // CMP/GE R3, R1
            0x3126, // CMP/HI R2, R1
            0x3327, // CMP/GT R2, R3
            0x4311, // CMP/PZ R3
            0x4715, // CMP/PL R7
            0x260C, // CMP/STR R0, R6
            0x0D29, // MOVT R13
            0x2B59, // AND R5, R11
            0x2C7B, // OR R7, R12
            0x6EB7, // NOT R11, R14
            0x2608, // TST R0, R6
            0x0008, // CLRT
            0x4500, // SHLL R5
            0x4501, // SHLR R5
            0x4321, // SHAR R3
            0x4718, // SHLL8 R7
            0x413C, // SHAD R3, R1
            0x418C, // SHAD R8, R1
            0x458D, // SHLD R8, R5
            0x4504, // ROTL R5
            0x4505, // ROTR R5
            0x4524, // ROTCL R5
            0x4525, // ROTCR R5
            0x3705, // DMULU.L R0, R7
            0x373D, // DMULS.L R3, R7
            0x0E2A, // STS PR, R14
            0x4E2A, // LDS R14, PR
            0x0019, // DIV0U
            0x3074, // DIV1 R7, R0
            0xC704, // MOVA @(16, PC), R0
            0x4410, // DT R4
            0x8BFC, // BF, taken: R4 is not zero yet
        ];
        let branch = decoded(0x8BFC, OpKind::ConditionalBranch).expect("BF");
        let straight = words.len() - 1;
        assert_ir_matches_the_reference(
            &mut chip,
            &words,
            straight,
            SegmentEnd::Conditional(branch),
        );
    }

    #[test]
    fn fpu_transfer_and_call_ir_matches_the_reference() {
        let mut chip = chip();
        chip.cpu.regs.set_fpscr(fpscr::SZ);
        chip.cpu.regs.fr[..2].copy_from_slice(&[0x3FF0_0000, 0x1122_3344]);
        chip.cpu.regs.xf[..2].copy_from_slice(&[0x4000_0000, 0x5566_7788]);
        let words = [
            0xF49D, // FLDI1 FR4
            0xF41D, // FLDS FR4, FPUL
            0xF50D, // FSTS FPUL, FR5
            0xF20C, // FMOV DR0, DR2
            0xF31C, // FMOV XD0, XD2
            0xB006, // BSR
            0x7009, // ADD #9, R0, in the slot
        ];
        let pair = DelayedPair {
            branch: decoded(0xB006, OpKind::DelayedBranch).expect("BSR"),
            slot: decoded(0x7009, OpKind::Register).expect("ADD"),
        };
        assert_ir_matches_the_reference(&mut chip, &words, 5, SegmentEnd::Delayed(pair));
    }
}
