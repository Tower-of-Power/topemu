// SPDX-License-Identifier: MPL-2.0
//! Breakpoint registers.
//!
//! # Rules
//!
//! 1. **Field** \[1, 12.2]\[3, 2.12.3]: `DR0` to `DR3` hold linear addresses.
//!    The length field of `DR7` names the low address bits that do not count,
//!    so a field of two or four bytes is aligned. An access that touches one
//!    byte of the field matches. The data sheet leaves length 2 undefined and
//!    asks for length 0 with an instruction; the same rule serves for both
//!    (`inferred`, U-4736).
//! 2. **Use** \[3, 2.12.3.2]: 0 is the first byte of an instruction with its
//!    prefixes, 1 a data write, 3 a data read or write. 2 never matches
//!    (`inferred`, U-4736).
//! 3. **Report** \[3, 2.12.3.3]: a match of an enabled breakpoint raises
//!    exception 1, and `DR6` then gets the bits of all that match the same
//!    access, also of those that are not enabled. Without an enabled one
//!    nothing happens.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[3] Intel, *Intel386 DX Microprocessor*, 231630-011.

use crate::access::Intent;
use crate::regs::{DR7_ENABLES, Registers, Seg};

/// Breakpoints that an access of `bytes` bytes hits, as bits of `DR6`. 0 unless
/// an enabled one is among them.
pub(crate) fn hits(registers: &Registers, linear: u32, bytes: u32, intent: Intent) -> u32 {
    let control = registers.dr7;
    if control & DR7_ENABLES == 0 {
        return 0;
    }
    let mut matching = 0;
    let mut enabled = false;
    for (index, address) in registers.breakpoint.iter().enumerate() {
        let field = control >> (16 + 4 * index);
        let ignored = field >> 2 & 3;
        let inside = |byte| (linear.wrapping_add(byte) ^ address) & !ignored == 0;
        let used = matches!(
            (field & 3, intent),
            (0, Intent::Execute) | (1, Intent::Write) | (3, Intent::Read | Intent::Write)
        );
        if used && (0..bytes).any(inside) {
            matching |= 1 << index;
            enabled |= control >> (2 * index) & 3 != 0;
        }
    }
    if enabled { matching } else { 0 }
}

/// Breakpoints on the instruction at `CS:EIP`.
pub(crate) fn instruction_hits(registers: &Registers) -> u32 {
    let base = registers.seg[Seg::Cs as usize].base;
    hits(
        registers,
        base.wrapping_add(registers.eip),
        1,
        Intent::Execute,
    )
}

#[cfg(test)]
mod tests;
