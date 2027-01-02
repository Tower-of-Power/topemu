// SPDX-License-Identifier: MPL-2.0
//! Runs the host code of a region and lets it call the host back.
//!
//! This is the only module of the SH-2 front end with `unsafe` code: one call of
//! the block trampoline and the three helpers that the code calls.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use top_sh7604::isa::Registers;

use crate::context::{BlockContext, HelperTable};
use crate::mem::{CompiledBlockHandle, ExecutableArena};
use crate::sh2::frontend::{FETCH, LOAD, LOAD_FAILED, STORE};
use crate::sh2::{Left, Session, Sh2Host};

/// Runs one region on `registers`. Returns `None` if the arena refuses the
/// handle, and nothing has run then. A panic of the host goes on from here.
#[allow(unsafe_code)]
pub(super) fn execute<H: Sh2Host>(
    arena: &ExecutableArena,
    code: CompiledBlockHandle,
    registers: &mut Registers,
    session: &mut Session<'_, H>,
    clocks: u64,
) -> Option<Left> {
    let helpers = HelperTable::new(core::ptr::from_mut(session).cast::<u8>())
        .with_helper(FETCH, fetch::<H>)
        .with_helper(LOAD, load::<H>)
        .with_helper(STORE, store::<H>);
    let guest = core::ptr::from_mut(registers).cast::<u8>();
    let mut context = BlockContext::new(guest, clocks, 0, &raw const helpers);
    // SAFETY: the three conditions of `ExecutableArena::execute`.
    // 1. `code` came from `write_block` of this arena with what the compiler of
    //    this host emitted. The arena checks its state, the generation and the
    //    bounds.
    // 2. `guest` comes from the `&mut Registers` of the caller, which lives past
    //    the call and is not used during it, by the helpers neither.
    //    `Region::lower` reaches the guest only at the register offsets of
    //    `frontend`, so every access is one aligned `u32` inside `Registers`.
    //    `context` is a local of its own.
    // 3. `helpers` lives past the call and holds the three helpers that
    //    `Region::lower` calls. Its `user_data` is the `&mut Session` of the
    //    caller, which is not used during the call but by the helpers, one at a
    //    time.
    unsafe { arena.execute(code, &mut context) }.ok()?;
    if let Some(payload) = session.panic.take() {
        resume_unwind(payload);
    }
    Some(Left {
        next_pc: context.next_pc,
        aux: context.exit_aux,
        remaining: context.remaining_cycles,
        retired: context.instructions_retired,
    })
}

/// Calls `f` with the session and the clock counter of the running code.
///
/// A panic cannot cross the host code, which has no unwind tables. It is kept in
/// the session, and the code gets `leave`, the result that makes it go to an exit
/// without another helper. [`execute`] then lets the panic go on.
///
/// # Safety
/// `ctx` is the context that [`execute`] made for the same `H`, and the code that
/// it runs is waiting for a helper.
// The pointer came from a `&mut Session`, so it is aligned for one.
#[allow(unsafe_code, clippy::cast_ptr_alignment)]
unsafe fn with_session<H: Sh2Host>(
    ctx: *mut BlockContext,
    leave: u64,
    f: impl FnOnce(&mut Session<'_, H>, &mut u64) -> u64,
) -> u64 {
    // SAFETY: `execute` keeps the context, the helper table and the session alive
    // and unused while the code runs. The code stored its clock counter in the
    // context before the call and reads it again after it. The session and the
    // context are different objects, so the two borrows do not overlap, and both
    // end before the code goes on.
    let (session, clocks) = unsafe {
        let session = (*(*ctx).helpers).user_data.cast::<Session<'_, H>>();
        (&mut *session, &mut (*ctx).remaining_cycles)
    };
    // Nobody looks at the session or the clocks after a panic.
    match catch_unwind(AssertUnwindSafe(|| f(session, clocks))) {
        Ok(result) => result,
        Err(payload) => {
            session.panic = Some(payload);
            leave
        }
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn fetch<H: Sh2Host>(ctx: *mut BlockContext, line: u64, _: u64, _: u64) -> u64 {
    // SAFETY: only the code that `execute` runs calls this, with its context.
    unsafe { with_session::<H>(ctx, 1, |session, clocks| session.fetch(clocks, line)) }
}

#[allow(unsafe_code)]
unsafe extern "C" fn load<H: Sh2Host>(
    ctx: *mut BlockContext,
    address: u64,
    size: u64,
    _: u64,
) -> u64 {
    // SAFETY: only the code that `execute` runs calls this, with its context.
    unsafe {
        with_session::<H>(ctx, LOAD_FAILED, |session, clocks| {
            session.load(clocks, address, size)
        })
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn store<H: Sh2Host>(
    ctx: *mut BlockContext,
    address: u64,
    value: u64,
    size: u64,
) -> u64 {
    // SAFETY: only the code that `execute` runs calls this, with its context.
    unsafe {
        with_session::<H>(ctx, 1, |session, clocks| {
            session.store(clocks, address, value, size)
        })
    }
}
