// SPDX-License-Identifier: MPL-2.0
//! Instruction times in clocks, three to a microcycle (lib.rs, \[1]
//! appendix B and \[2]). Tables are indexed by addressing mode.

/// Source operand of a two-operand instruction, its fetch included.
pub const SOURCE: [u32; 8] = [9, 15, 15, 21, 18, 24, 24, 30];
/// Destination that is written.
pub const MODIFY: [u32; 8] = [3, 12, 12, 18, 15, 21, 21, 27];
/// Destination that is only read: `CMP`, `BIT`.
pub const COMPARE: [u32; 8] = [3, 9, 9, 15, 12, 18, 18, 24];
/// Whole instruction with one operand, and `XOR`.
pub const SINGLE: [u32; 8] = [12, 21, 21, 27, 24, 30, 30, 36];
pub const TEST: [u32; 8] = [12, 18, 18, 24, 21, 27, 27, 33];
pub const MOVE_TO_STATUS: [u32; 8] = [24, 30, 30, 36, 33, 39, 39, 45];
/// Mode 0 traps, so its entry is not used.
pub const JUMP: [u32; 8] = [TRAP, 15, 18, 18, 18, 21, 21, 27];
pub const CALL: [u32; 8] = [TRAP, 27, 30, 30, 30, 33, 33, 39];

pub const RETURN: u32 = 21;
pub const BRANCH: u32 = 12;
pub const LOOP: u32 = 18;
pub const TRAP: u32 = 48;
pub const RETURN_FROM_INTERRUPT: u32 = 24;
/// U-6540.
pub const RETURN_FROM_TRACE: u32 = 33;
pub const HALT: u32 = 42;
pub const WAIT: u32 = 12;
pub const WAIT_POLL: u32 = 9;
pub const RESET: u32 = 110;
pub const CONDITION: u32 = 18;
pub const PROCESSOR_TYPE: u32 = 15;
/// U-6540.
pub const INTERRUPT: u32 = 49;
