// SPDX-License-Identifier: MPL-2.0
//! The most calls of [`Bus`](crate::Bus) that one step can make.
//!
//! A board that records the calls of a step needs room for the longest one.
//! The bound follows from the code of this crate, not from a document. It is
//! not tight: it lets every field cross a page and every page need a walk.
//!
//! # Derivation
//!
//! 1. **Chain.** One [`Cpu::step`](crate::Cpu::step) runs one instruction at
//!    most, or takes one event, and then delivers what follows from it. A
//!    benign event can fault with a contributory exception, that one with a page
//!    fault, that one with exception 8, and a fault of exception 8 is a
//!    shutdown. So there are four deliveries at most.
//! 2. **Each delivery** can go through a task gate, and the new task can fault
//!    with its last segment, when the switch has made all its accesses.
//! 3. **An instruction that switches the task** can only fault with a
//!    contributory exception or a page fault, so three deliveries follow it. Its
//!    own switch takes the place of the first: it reads a gate or a link too, and
//!    at most a far pointer more.
//! 4. **The other long instructions** make fewer calls than one delivery, and
//!    the same three can follow them: `ENTER` with 31 levels, and a call through
//!    a gate with 31 parameters. `BOUND` is the longest one with a benign
//!    exception, for its two operands. A repeated string is one step for each
//!    element.
//! 5. **Fetches** come from two streams: the one of the instruction, and the
//!    one behind the last transfer.

/// An operand of four bytes at an odd address: three cycles, and the hold
/// refused and allowed.
const DWORD: usize = 5;
/// The same for two bytes: two cycles.
const WORD: usize = 4;
const BYTE: usize = 1;
/// The bus is kept and given back.
const LOCK: usize = 2;

/// Table walk with the bus kept already: two entries of two cycles each, and a
/// write to each.
const LOCKED_WALK: usize = 2 * (2 + 1);
const WALK: usize = LOCK + LOCKED_WALK;

/// Read a descriptor: two doublewords on two pages, with the bus kept.
const DESCRIPTOR: usize = LOCK + 2 * LOCKED_WALK + 2 * (DWORD - LOCK);
/// Set a bit of its access byte, with the bus kept already.
const MARK: usize = LOCKED_WALK + BYTE;

/// Entry of the interrupt table.
const GATE: usize = 2 * WALK + 2 * DWORD;

/// Pages that a task switch checks: two for each of the old state, the new
/// state, the link, the page directory and the trap word, and one for each busy
/// bit.
const SWITCH_PAGES: usize = 5 * 2 + 2;
/// Slots that go to the old state, without the local table.
const SAVED: usize = 16;
/// The new state has the local table too, and the page directory.
const LOADED: usize = SAVED + 2;
/// The link and the trap word, and the busy bits: one is read and written, the
/// other is written.
const SWITCH_FIELDS: usize = 2 * WORD + 2 * LOCK + 3 * BYTE;
/// The local table, and six segments with their accessed bits. Code takes the
/// bus twice.
const SEGMENTS: usize = DESCRIPTOR + 6 * (DESCRIPTOR + MARK) + LOCK;
/// The error code on the new stack.
const ERROR: usize = 2 * WALK + DWORD;

const TASK_SWITCH: usize =
    DESCRIPTOR + SWITCH_PAGES * WALK + (SAVED + LOADED) * DWORD + SWITCH_FIELDS + SEGMENTS + ERROR;

const DELIVERIES: usize = 4;

/// The two operands of `BOUND`.
const OPERANDS: usize = 2 * (2 * WALK + DWORD);

/// Words of the instruction and of the queue behind it, from the doubleword of
/// the first byte: 3, 15 and 16 bytes. The instruction can be on two pages.
const FETCHES: usize = (3 + 15 + 16) / 2 + 2 * WALK;
/// Words of the queue behind a transfer: 16 bytes, and the 3 before the target.
const REFILL: usize = 19 / 2;

/// The most calls of [`Bus`](crate::Bus) that one step makes, holds included.
pub const LONGEST_STEP: usize =
    FETCHES + OPERANDS + LOCK + DELIVERIES * (GATE + TASK_SWITCH) + REFILL;
