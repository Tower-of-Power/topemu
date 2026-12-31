// SPDX-License-Identifier: MPL-2.0
//! A native backend without native code. It follows the contract of
//! `top_sh7750::play::native` as a real one does, but carries out register
//! moves and branches with the interpreter's own functions. A ledger outside
//! the engine counts what the engine asks of it.
//!
//! The backend stops the test when the engine breaks the contract: a handle
//! freed twice, a handle it never gave out, or a handle used for another block.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use top_sh7750::decode::{self, Op};
use top_sh7750::isa;
use top_sh7750::play::{
    BlockTail, CompiledBlock, NativeBlocks, NativeCompile, NativeContext, NativeFailure,
    NativeHandle, OpKind,
};
use top_sh7750::regs::sr;

/// Why a planned `compile` or `run` fails.
pub const NO_COMPILE: NativeFailure = NativeFailure("the test wants no compilation");
pub const NO_RUN: NativeFailure = NativeFailure("the test wants no run");

/// When the backend does something other than run whole blocks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Plan {
    /// Refuses every block.
    pub refuse: bool,
    /// Blocks it has room for. More are answered with `Full`.
    pub room: Option<usize>,
    /// Number of the `compile` call that fails, from 0.
    pub fail_compile: Option<u64>,
    /// Number of the `run` call that fails, from 0. It fails after one
    /// instruction, so in the middle of any longer block.
    pub fail_run: Option<u64>,
    /// Instructions it runs before it gives the block back.
    pub give_back_after: Option<usize>,
}

/// What the engine asked for.
#[derive(Debug, Default)]
pub struct Ledger {
    next: u64,
    /// Blocks with host code now.
    pub live: BTreeMap<u64, CompiledBlock>,
    pub compiles: u64,
    pub runs: u64,
    /// Handles freed one by one, in order.
    pub released: Vec<u64>,
    pub clears: u64,
    /// Instructions the backend ran itself. A taken delayed branch is two.
    pub own: u64,
    /// Instructions it left to `NativeContext::step`.
    pub stepped: u64,
}

pub type SharedLedger = Rc<RefCell<Ledger>>;

#[derive(Debug)]
pub struct FakeNative {
    plan: Plan,
    ledger: SharedLedger,
}

impl FakeNative {
    /// Returns the backend for the engine and the ledger for the test.
    pub fn boxed(plan: Plan) -> (Box<dyn NativeBlocks>, SharedLedger) {
        let ledger = SharedLedger::default();
        let backend = Self {
            plan,
            ledger: Rc::clone(&ledger),
        };
        (Box::new(backend), ledger)
    }
}

impl NativeBlocks for FakeNative {
    fn compile(&mut self, block: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
        let mut ledger = self.ledger.borrow_mut();
        let call = ledger.compiles;
        ledger.compiles += 1;
        if self.plan.fail_compile == Some(call) {
            return Err(NO_COMPILE);
        }
        if self.plan.refuse {
            return Ok(NativeCompile::Refused);
        }
        if self.plan.room.is_some_and(|room| ledger.live.len() >= room) {
            return Ok(NativeCompile::Full);
        }
        let handle = ledger.next;
        ledger.next += 1;
        ledger.live.insert(handle, *block);
        Ok(NativeCompile::Ready(NativeHandle(handle)))
    }

    fn run(
        &mut self,
        handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure> {
        // Held for the whole run: a call to the backend in between would panic.
        let mut ledger = self.ledger.borrow_mut();
        let call = ledger.runs;
        ledger.runs += 1;
        assert_eq!(
            ledger.live.get(&handle.0),
            Some(context.block()),
            "handle {} belongs to another block",
            handle.0
        );

        let fails = self.plan.fail_run == Some(call);
        let limit = if fails {
            Some(1)
        } else {
            self.plan.give_back_after
        };
        let mut done = 0;
        while !context.finished() && limit.is_none_or(|limit| done < limit) {
            // Without a limit it reports as many instructions at once as it can.
            let most = if limit.is_some() { 1 } else { usize::MAX };
            let own = run_some(context, most);
            if own == 0 {
                let _ = context.step();
                ledger.stepped += 1;
            }
            ledger.own += own;
            done += 1;
        }
        if fails { Err(NO_RUN) } else { Ok(()) }
    }

    fn release(&mut self, handle: NativeHandle) {
        let mut ledger = self.ledger.borrow_mut();
        assert!(
            ledger.live.remove(&handle.0).is_some(),
            "handle {} freed twice or never given out",
            handle.0
        );
        ledger.released.push(handle.0);
    }

    fn clear(&mut self) {
        let mut ledger = self.ledger.borrow_mut();
        ledger.live.clear();
        ledger.clears += 1;
    }
}

/// Runs register instructions, at most `most` of them, or one branch. Returns
/// how many instructions that was. `0` leaves the next one to the interpreter.
fn run_some(context: &mut NativeContext<'_>, most: usize) -> u64 {
    let block = *context.block();
    let cycles_left = context.remaining_cycles();
    let instructions_left = context.remaining_instructions();
    let Some(next) = block.ops().get(context.position()) else {
        return run_delayed_branch(context, &block);
    };
    let pc = context.registers().pc;

    if next.kind == OpKind::ConditionalBranch {
        let t = context.registers().sr & sr::T != 0;
        let taken = (next.op == Op::Bt) == t;
        let target = decode::branch8_target(pc, next.word);
        let extra = u64::from(taken && target != pc.wrapping_add(4));
        if instructions_left == 0 || u64::from(next.issue_cycles) + extra > cycles_left {
            return 0;
        }
        context.retire_branch(taken, target);
        return 1;
    }

    let mut count = 0;
    let mut cycles = 0;
    for dop in block.ops()[context.position()..].iter().take(most) {
        cycles += u64::from(dop.issue_cycles);
        let fits = cycles <= cycles_left && (count as u64) < u64::from(instructions_left);
        if !fits || !matches!(dop.kind, OpKind::Register | OpKind::Mova) {
            break;
        }
        // PC stays at the first instruction until they are retired.
        let at = pc.wrapping_add(2 * u32::try_from(count).expect("short block"));
        let registers = context.registers_mut();
        if dop.kind == OpKind::Mova {
            registers.r[0] = decode::pc_relative_long(at, dop.word);
        } else {
            assert!(isa::execute_register(registers, dop.op, dop.word));
        }
        count += 1;
    }
    context.retire(count);
    count as u64
}

fn run_delayed_branch(context: &mut NativeContext<'_>, block: &CompiledBlock) -> u64 {
    let BlockTail::DelayedBranch(pair) = block.tail else {
        return 0;
    };
    let pc = context.registers().pc;
    let t = context.registers().sr & sr::T != 0;
    let taken = match pair.branch.op {
        Op::Bts => t,
        Op::Bfs => !t,
        Op::Bra | Op::Bsr | Op::Rts => true,
        _ => return 0,
    };
    let instructions = if taken { 2 } else { 1 };
    let mut cycles = u64::from(pair.branch.issue_cycles);
    if taken {
        cycles += u64::from(pair.slot.issue_cycles);
    }
    if cycles > context.remaining_cycles()
        || instructions > context.remaining_instructions()
        || (taken && pair.slot.kind != OpKind::Register)
    {
        return 0;
    }

    let registers = context.registers_mut();
    let target = match pair.branch.op {
        Op::Bts | Op::Bfs => decode::branch8_target(pc, pair.branch.word),
        Op::Rts => registers.pr,
        _ => decode::branch12_target(pc, pair.branch.word),
    };
    if pair.branch.op == Op::Bsr {
        registers.pr = pc.wrapping_add(4);
    }
    if taken {
        assert!(isa::execute_register(
            registers,
            pair.slot.op,
            pair.slot.word
        ));
    }
    context.retire_branch(taken, target);
    u64::from(instructions)
}
