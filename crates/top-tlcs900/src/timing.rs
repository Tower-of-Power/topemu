// SPDX-License-Identifier: MPL-2.0
//! Bounded physical decisions shared with the host generator. No address
//! decode, bus calls or input sampling here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Window(u8),
    Shift(u8),
    Read(u8),
    Write(u8),
    De,
    Hl,
    Push(u8),
    Pop(u8),
    PushPc,
    PopPc,
    PushSr,
    PopSr,
    Vector,
    Reset,
    Idle,
    Redirect,
    Halt,
}

#[must_use]
pub fn beat(address: u32, remaining: u8, wide: bool) -> (u8, u8) {
    match (wide, address & 1, remaining) {
        (true, 0, 2..) => (2, 3),
        (true, 1, _) => (1, 2),
        _ => (1, 1),
    }
}

pub(crate) fn refill(count: u8, budget: u16, quote: u16) -> bool {
    count <= 2 && budget >= quote
}

pub(crate) fn window(states: u8, debt: &mut u16) -> u16 {
    u16::from(states).saturating_sub(core::mem::take(debt))
}

pub(crate) fn final_step(program: &[Op], step: usize) -> bool {
    program
        .iter()
        .skip(step + 1)
        .all(|op| matches!(op, Op::Halt | Op::Redirect))
}

/// A suffix or the demand carrying the last inline byte can absorb
/// the entire trailing window. Never sample within a prefix.
pub(crate) fn candidate(consumed: u8, prefix: u8, inline: u8, bytes: u8) -> bool {
    consumed != 0
        && consumed + bytes > prefix
        && (consumed <= prefix || consumed + bytes > prefix + inline)
}

pub(crate) const fn waits(code: u8) -> (u8, bool) {
    ([2, 1, 1, 0][(code & 3) as usize], code & 3 == 2)
}
