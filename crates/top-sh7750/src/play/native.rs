// SPDX-License-Identifier: MPL-2.0
//! The contract between the SH-4 block engine and a backend that runs blocks
//! as host code.
//!
//! # Who owns what
//!
//! - [`Sh4PlayEngine`](super::Sh4PlayEngine) owns the only block cache and the
//!   only page tracker. A cached block may carry one [`NativeHandle`].
//! - The backend owns the host code and nothing else. It never decides whether
//!   a block is still valid.
//! - Every way a block can leave the cache gives its handle back, exactly once:
//!   by [`NativeBlocks::release`] for one block, or by [`NativeBlocks::clear`]
//!   when the engine drops all of them.
//!
//! # What a backend may do
//!
//! It runs a block through a [`NativeContext`]. The context always knows how
//! many instructions of the block are done:
//!
//! 1. The backend carries out the effect of the next instructions on
//!    [`NativeContext::registers_mut`], then reports them with
//!    [`NativeContext::retire`] or [`NativeContext::retire_branch`]. The engine
//!    works out PC, clocks and counts from its own decoded block.
//! 2. For anything else it calls [`NativeContext::step`]. The interpreter of
//!    the engine then runs exactly one instruction (or one delayed branch with
//!    its slot), with every check it always makes.
//! 3. It may return after any instruction. The engine finishes the block with
//!    the interpreter. A backend that gives up in the middle of a block
//!    therefore changes no result, only the speed.
//!
//! # Guards
//!
//! - The budget is checked before each instruction: a backend retires an
//!   instruction only if it fits [`NativeContext::remaining_cycles`] and
//!   [`NativeContext::remaining_instructions`]. When in doubt, `step` decides.
//! - Only register instructions are retired: kinds `Register` and `Mova` of
//!   [`OpKind`](super::OpKind). They cannot fault, reach memory or a device,
//!   drop a block or change the mode.
//! - The engine checks these two only in builds with debug assertions. In a
//!   release build it believes the backend, so a backend has to hold them by
//!   construction. The position in the block and the kind of a branch are
//!   checked in every build.
//! - Once [`NativeContext::finished`] is `true` the block is over: the budget
//!   ran out, a device was touched, an exception was taken, or the block wrote
//!   over itself. The backend returns without another write.
//! - Interrupts are taken between blocks only, by the caller of the engine.
//! - Off by default: [`Sh4PlayConfig::native`](super::Sh4PlayConfig::native).
//! - A [`NativeFailure`] turns the backend off for good. The engine frees all
//!   handles, goes on with the interpreter and reports
//!   [`NativeStatus::Failed`] with the reason that the backend gave.
//!
//! # Borrows
//!
//! While a backend runs, the engine holds neither the backend nor a borrow of
//! the cache: the backend was moved out of it, and the running block is a copy.
//! The context has the only `&mut` to the chip, the bus and the engine, and
//! lends them for one call at a time. A block that is removed during the run is
//! released after the backend returned, so its host code is never freed while
//! it executes.
//!
//! Direct RAM access for host code is meant to be added here as one more method
//! of [`NativeContext`], which lends the RAM table and the code-page bitmap.
//! [`NativeBlocks`] does not change for it. The borrow rule stays: what is lent
//! ends at the next `step`, because a step can write RAM and drop blocks.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §7

use alloc::boxed::Box;
use core::fmt;

use crate::play::block::CompiledBlock;
use crate::regs::Registers;

/// Names the host code of one block inside its backend. Only the backend that
/// made it can read it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NativeHandle(pub u64);

/// Answer of a backend that was asked to translate a block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeCompile {
    /// The block has host code under this handle.
    Ready(NativeHandle),
    /// This block stays with the interpreter. The engine does not ask again
    /// while the block is cached.
    Refused,
    /// No room. The engine calls [`NativeBlocks::clear`], which drops the code
    /// of every block, and asks once more.
    Full,
}

/// The backend cannot go on, for example because the system refused executable
/// memory. It holds the reason, for the person who looks at the status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeFailure(pub &'static str);

/// A backend that runs decoded SH-4 blocks as host code.
pub trait NativeBlocks: fmt::Debug {
    /// Translates `block`. The engine calls this only for a block that is in
    /// its cache.
    ///
    /// # Errors
    /// [`NativeFailure`] turns the backend off.
    fn compile(&mut self, block: &CompiledBlock) -> Result<NativeCompile, NativeFailure>;

    /// Runs the host code of `handle` until the block is finished or the
    /// backend gives the rest of it back.
    ///
    /// The registers in `context` must hold exactly the retired instructions
    /// when this returns, also with an error.
    ///
    /// # Errors
    /// [`NativeFailure`] turns the backend off. A handle that the backend does
    /// not know is a failure too.
    fn run(
        &mut self,
        handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure>;

    /// Frees the host code of one block that left the cache.
    fn release(&mut self, handle: NativeHandle);

    /// Frees the host code of every block.
    fn clear(&mut self);
}

/// The engine side of one run.
pub(super) trait NativeHost {
    fn block(&self) -> &CompiledBlock;
    fn position(&self) -> usize;
    fn finished(&self) -> bool;
    fn remaining_cycles(&self) -> u64;
    fn remaining_instructions(&self) -> u32;
    fn registers(&self) -> &Registers;
    fn registers_mut(&mut self) -> &mut Registers;
    fn step(&mut self);
    fn retire(&mut self, count: usize);
    fn retire_branch(&mut self, taken: bool, target: u32);
}

/// What a backend sees of the machine while one block runs.
pub struct NativeContext<'a> {
    host: &'a mut (dyn NativeHost + 'a),
}

impl<'a> NativeContext<'a> {
    pub(super) fn new(host: &'a mut (dyn NativeHost + 'a)) -> Self {
        Self { host }
    }
}

impl NativeContext<'_> {
    /// The block that runs.
    #[must_use]
    pub fn block(&self) -> &CompiledBlock {
        self.host.block()
    }

    /// Index of the next instruction in [`CompiledBlock::ops`]. Equal to its
    /// length when only the tail is left.
    #[must_use]
    pub fn position(&self) -> usize {
        self.host.position()
    }

    /// `true` once the block is over. Nothing may run after that.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.host.finished()
    }

    /// Core cycles left in the budget.
    #[must_use]
    pub fn remaining_cycles(&self) -> u64 {
        self.host.remaining_cycles()
    }

    /// Instructions left in the budget.
    #[must_use]
    pub fn remaining_instructions(&self) -> u32 {
        self.host.remaining_instructions()
    }

    /// The registers after the last retired instruction.
    #[must_use]
    pub fn registers(&self) -> &Registers {
        self.host.registers()
    }

    /// The registers, for the effect of the instructions that are retired next.
    /// PC belongs to the engine: a backend does not write it.
    pub fn registers_mut(&mut self) -> &mut Registers {
        self.host.registers_mut()
    }

    /// Runs the next instruction, or the tail of the block, in the interpreter.
    /// Returns `true` while the block goes on. Does nothing when the block is
    /// finished.
    pub fn step(&mut self) -> bool {
        self.host.step();
        !self.host.finished()
    }

    /// Reports the next `count` instructions as done. Each must be a register
    /// instruction ([`OpKind`](super::OpKind) `Register` or `Mova`), and
    /// together they must fit the budget. A load, a store, FPU arithmetic, a
    /// cache instruction or a change of mode always goes through
    /// [`Self::step`]: it can fault, touch a device or drop this very block,
    /// and nothing here would notice.
    ///
    /// # Panics
    /// If the block is finished or has fewer than `count` instructions left.
    /// With debug assertions, also if the budget or a kind does not allow it.
    pub fn retire(&mut self, count: usize) {
        self.host.retire(count);
    }

    /// Reports the branch that ends the block as done, and finishes the block.
    /// For a delayed branch that is taken, the delay slot is done too, and it is
    /// an instruction that [`Self::retire`] would accept. For one that is not
    /// taken, the slot has not run.
    ///
    /// # Panics
    /// If the block is finished or the next instruction is not a branch. With
    /// debug assertions, also if the budget or the slot does not allow it.
    pub fn retire_branch(&mut self, taken: bool, target: u32) {
        self.host.retire_branch(taken, target);
    }
}

/// Whether blocks run as host code, and why not.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NativeStatus {
    /// The host gave the engine no backend.
    #[default]
    Absent,
    /// There is a backend, and the configuration has it switched off.
    Off,
    /// Blocks run as host code where the backend accepts them.
    Active,
    /// The backend failed and was removed. The interpreter runs everything.
    Failed(NativeFailure),
}

/// Counters of native execution. Transient, never serialised.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeStats {
    /// Blocks that got host code.
    pub compiled: u64,
    /// Blocks the backend left to the interpreter.
    pub refused: u64,
    /// Block runs that went through the backend.
    pub runs: u64,
    /// Guest instructions that the backend retired, so that ran as host code.
    /// The ones it passed to the interpreter with a step are not in here.
    pub instructions: u64,
    /// Handles freed one by one.
    pub released: u64,
    /// Times all handles were freed at once.
    pub clears: u64,
}

/// What the cache remembers about the host code of one block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct NativeSlot {
    /// Generation of the link when the backend was asked. A slot of another
    /// generation says nothing. `0` is never a generation.
    generation: u64,
    handle: Option<NativeHandle>,
}

/// The backend and the bookkeeping of its handles.
#[derive(Debug, Default)]
pub(super) struct NativeLink {
    backend: Option<Box<dyn NativeBlocks>>,
    /// The backend is out, running a block.
    running: bool,
    /// Counts the times all handles became invalid at once.
    generation: u64,
    failed: Option<NativeFailure>,
    stats: NativeStats,
}

/// A copy of an engine starts without a backend: host code has one owner. The
/// copied blocks still hold slots, so the copy starts a new generation.
impl Clone for NativeLink {
    fn clone(&self) -> Self {
        Self {
            generation: self.generation + 1,
            ..Self::default()
        }
    }
}

impl NativeLink {
    pub(super) const fn stats(&self) -> NativeStats {
        self.stats
    }

    pub(super) const fn status(&self, enabled: bool) -> NativeStatus {
        if let Some(failure) = self.failed {
            NativeStatus::Failed(failure)
        } else if self.backend.is_none() && !self.running {
            NativeStatus::Absent
        } else if enabled {
            NativeStatus::Active
        } else {
            NativeStatus::Off
        }
    }

    /// The backend is out, running a block.
    pub(super) const fn is_running(&self) -> bool {
        self.running
    }

    pub(super) const fn has_backend(&self) -> bool {
        self.backend.is_some()
    }

    /// Frees all handles of the current backend, then takes `backend` instead.
    pub(super) fn replace(&mut self, backend: Option<Box<dyn NativeBlocks>>) {
        self.clear();
        self.backend = backend;
        self.failed = None;
    }

    /// Frees every handle and makes every slot in the cache say nothing.
    pub(super) fn clear(&mut self) {
        self.generation += 1;
        if let Some(backend) = &mut self.backend {
            backend.clear();
            self.stats.clears = self.stats.clears.saturating_add(1);
        }
    }

    /// Frees the handle of a block that left the cache, if it still has one.
    pub(super) fn release(&mut self, slot: NativeSlot) {
        if slot.generation != self.generation {
            return;
        }
        if let (Some(handle), Some(backend)) = (slot.handle, &mut self.backend) {
            backend.release(handle);
            self.stats.released = self.stats.released.saturating_add(1);
        }
    }

    /// Returns the handle of a cached block, asking the backend the first time.
    pub(super) fn handle(
        &mut self,
        slot: &mut NativeSlot,
        block: &CompiledBlock,
    ) -> Option<NativeHandle> {
        if slot.generation == self.generation {
            return slot.handle;
        }
        let mut answer = self.backend.as_mut()?.compile(block);
        if answer == Ok(NativeCompile::Full) {
            self.clear();
            answer = self.backend.as_mut()?.compile(block);
        }
        let handle = match answer {
            Ok(NativeCompile::Ready(handle)) => {
                self.stats.compiled = self.stats.compiled.saturating_add(1);
                Some(handle)
            }
            Ok(NativeCompile::Refused | NativeCompile::Full) => {
                self.stats.refused = self.stats.refused.saturating_add(1);
                None
            }
            Err(failure) => {
                self.fail(failure);
                return None;
            }
        };
        *slot = NativeSlot {
            generation: self.generation,
            handle,
        };
        handle
    }

    /// Moves the backend out for one run.
    pub(super) fn begin_run(&mut self) -> Option<Box<dyn NativeBlocks>> {
        let backend = self.backend.take()?;
        self.running = true;
        self.stats.runs = self.stats.runs.saturating_add(1);
        Some(backend)
    }

    /// Counts instructions that the running backend retired.
    pub(super) fn booked(&mut self, instructions: u32) {
        self.stats.instructions = self
            .stats
            .instructions
            .saturating_add(u64::from(instructions));
    }

    /// Takes the backend back after a run.
    pub(super) fn end_run(&mut self, backend: Box<dyn NativeBlocks>) {
        self.backend = Some(backend);
        self.running = false;
    }

    /// Frees everything and stays without a backend.
    pub(super) fn fail(&mut self, failure: NativeFailure) {
        self.clear();
        self.backend = None;
        self.failed = Some(failure);
    }
}
