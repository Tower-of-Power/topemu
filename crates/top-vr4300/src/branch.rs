// SPDX-License-Identifier: MPL-2.0
//! Jumps, branches and conditional traps (`official-recalled` \[1] ch. 3 and
//! the instruction appendix; quirks 2 and 3 of the crate header).
//!
//! Comparisons use all 64 bits of the registers. A relative branch counts
//! from the address of its delay slot. `J` and `JAL` replace the low 28 bits
//! of the delay slot's address. A linking form writes the address after the
//! delay slot whether or not the branch is taken.
//!
//! The coprocessor 1 branches test the condition bit of `FCR31`; the caller
//! raises the coprocessor-unusable exception first when `Status.CU1` is
//! clear.

use crate::{Delay, Exception, Op, Registers, rd, rs, rt, signed_immediate, target};

/// The condition bit of `FCR31`, set by the floating-point compares.
pub const FCR31_CONDITION: u32 = 1 << 23;

/// What a jump or branch decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Outcome {
    pub taken: bool,
    /// Where execution continues after the delay slot when taken.
    pub target: u64,
    /// A "likely" form: when not taken, the delay slot is cancelled.
    pub likely: bool,
    /// Register that receives the return address.
    pub link: Option<u32>,
}

/// Evaluates the jump or branch `op` located at `pc`. Returns `None` when
/// `op` is not one.
#[must_use]
pub fn evaluate(registers: &Registers, op: Op, word: u32, pc: u64) -> Option<Outcome> {
    let left = registers.get(rs(word));
    let right = registers.get(rt(word));
    let signed = left as i64;
    let slot = pc.wrapping_add(4);
    let relative = slot.wrapping_add((signed_immediate(word) << 2) as u64);
    let region = (slot & !0x0fff_ffff) | (u64::from(target(word)) << 2);
    let condition = registers.fcr31 & FCR31_CONDITION != 0;
    let (taken, destination, likely, link) = match op {
        Op::J => (true, region, false, None),
        Op::Jal => (true, region, false, Some(31)),
        Op::Jr => (true, left, false, None),
        Op::Jalr => (true, left, false, Some(rd(word))),
        Op::Beq => (left == right, relative, false, None),
        Op::Bne => (left != right, relative, false, None),
        Op::Blez => (signed <= 0, relative, false, None),
        Op::Bgtz => (signed > 0, relative, false, None),
        Op::Bltz => (signed < 0, relative, false, None),
        Op::Bgez => (signed >= 0, relative, false, None),
        Op::Beql => (left == right, relative, true, None),
        Op::Bnel => (left != right, relative, true, None),
        Op::Blezl => (signed <= 0, relative, true, None),
        Op::Bgtzl => (signed > 0, relative, true, None),
        Op::Bltzl => (signed < 0, relative, true, None),
        Op::Bgezl => (signed >= 0, relative, true, None),
        Op::Bltzal => (signed < 0, relative, false, Some(31)),
        Op::Bgezal => (signed >= 0, relative, false, Some(31)),
        Op::Bltzall => (signed < 0, relative, true, Some(31)),
        Op::Bgezall => (signed >= 0, relative, true, Some(31)),
        Op::Bc1f => (!condition, relative, false, None),
        Op::Bc1t => (condition, relative, false, None),
        Op::Bc1fl => (!condition, relative, true, None),
        Op::Bc1tl => (condition, relative, true, None),
        _ => return None,
    };
    Some(Outcome {
        taken,
        target: destination,
        likely,
        link,
    })
}

/// Records an outcome for the instruction at `pc`: writes the link register
/// and arms the delay state. Returns `false` when the delay slot is
/// cancelled (a likely branch that is not taken); the caller then continues
/// at `pc + 8` without executing the slot.
pub fn apply(registers: &mut Registers, outcome: Outcome, pc: u64) -> bool {
    if let Some(register) = outcome.link {
        registers.set(register, pc.wrapping_add(8));
    }
    if outcome.taken {
        registers.delay = Delay::Taken;
        registers.branch_target = outcome.target;
        true
    } else if outcome.likely {
        registers.delay = Delay::None;
        false
    } else {
        registers.delay = Delay::NotTaken;
        true
    }
}

/// Evaluates a conditional trap. Returns `Ok(false)` when `op` is not one
/// and `Ok(true)` when it is and its condition does not hold.
///
/// # Errors
///
/// [`Exception::Trap`] when the condition holds.
pub fn trap(registers: &Registers, op: Op, word: u32) -> Result<bool, Exception> {
    let left = registers.get(rs(word));
    let right = registers.get(rt(word));
    let offset = signed_immediate(word);
    let fires = match op {
        Op::Tge => (left as i64) >= (right as i64),
        Op::Tgeu => left >= right,
        Op::Tlt => (left as i64) < (right as i64),
        Op::Tltu => left < right,
        Op::Teq => left == right,
        Op::Tne => left != right,
        Op::Tgei => (left as i64) >= offset,
        // The immediate is sign-extended first, then compared as unsigned.
        Op::Tgeiu => left >= offset as u64,
        Op::Tlti => (left as i64) < offset,
        Op::Tltiu => left < offset as u64,
        Op::Teqi => left == offset as u64,
        Op::Tnei => left != offset as u64,
        _ => return Ok(false),
    };
    if fires {
        Err(Exception::Trap)
    } else {
        Ok(true)
    }
}
