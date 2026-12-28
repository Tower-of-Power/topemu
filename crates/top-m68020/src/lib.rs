// SPDX-License-Identifier: MPL-2.0
//! Motorola MC68EC020: 32-bit microprocessor with a 24-bit address bus.
//!
//! # Used in
//!
//! Commodore Amiga CD32, clocked at half the master crystal (14.187580
//! MHz on PAL, 14.318182 MHz on NTSC). (Consensus \[3].)
//!
//! # Overview
//!
//! The EC020 is the MC68020 without the upper eight address lines: it
//! drives `A23..A0`, a 32-bit data bus with dynamic bus sizing (the
//! addressed port answers as 8, 16 or 32 bits wide through `DSACK1` and
//! `DSACK0`), three function-code lines and a three-bit interrupt level.
//! It has a three-word instruction pipeline, a 256-byte instruction
//! cache and the coprocessor interface; the console carries no
//! coprocessor. (Official \[1] sections 1 and 5.)
//!
//! It is a separate crate from the MC68000 (plan decision D2): the bus,
//! the pipeline, the stack frames and the published timing model all
//! differ, and the 68000 crate is a generated micro-program pinned by
//! another family's savestate identity.
//!
//! The programming model and cache are in [`state`], the first-word
//! decoder in [`decode`], the second words in [`second`], the indexed
//! extension words in [`ext`], the exception vectors and frames in
//! [`exception`], address calculation in [`ea`], the bus unit in [`bus`],
//! the saved continuation in [`cpu`] and the fields later steps save in
//! [`pending`]. The machine calls
//! [`cpu::Cpu::run_with_ipl`] with the level from the board, or
//! [`cpu::Cpu::run`] to hold the last sample. It completes a cycle with
//! [`cpu::Cpu::complete_waiting_transfer`], [`cpu::Cpu::autovector_interrupt`],
//! [`cpu::Cpu::reject_interrupt`] or [`cpu::Cpu::reject_breakpoint`].
//! It never receives a read or write callback. Dispatch currently covers
//! [`kernel::data_move`], [`kernel::arith`], [`kernel::logic`],
//! [`kernel::muldiv`], [`exec_bit`], [`exec_bcd`],
//! [`exec_control`], [`exec_atomic`], [`exec_sys`],
//! module calls and returns, and the F-line path without a coprocessor.
//! [`cpu::Cpu::unanswered_cpu_cycle`] exposes the CPU-space pins during
//! the failed access to an absent peripheral.
//! The published timing tables are a
//! later ticket. There is no shared bus
//! trait (ADR-0057 section 5).
//!
//! # Register model
//!
//! ```text
//! D0-D7, A0-A6   32 bits
//! A7             USP (user), ISP (supervisor, M = 0), MSP (supervisor, M = 1)
//! PC             32 bits kept, 24 driven
//! SR             T1 T0 S M 0 I2 I1 I0 | 0 0 0 X N Z V C     mask $F71F
//! VBR            vector base                 MOVEC $801
//! SFC, DFC       function codes for MOVES    MOVEC $000, $001
//! CACR           0 0 0 0 C CE F E            MOVEC $002
//! CAAR           cache address               MOVEC $802
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Bits the 68000 ignores are decoded here: the scale and format bits
//!    of an index extension word, and many operation words that were
//!    illegal are instructions. (Official \[2].)
//! 2. `MOVE` from `SR` is privileged, as on the 68010; `MOVE` from `CCR`
//!    is the user-state replacement. (Official \[2].)
//! 3. Every exception frame carries a format word, and `RTE` takes the
//!    format error exception on an unknown format. Interrupts taken with
//!    `M` set create two frames. (Official \[1] section 6.)
//! 4. The instruction cache is not updated by data writes: code that
//!    modifies an instruction already cached runs the old instruction
//!    until the entry is replaced or the cache is cleared. Software for
//!    the 68000 that modifies itself depends on the operating system
//!    having disabled or flushed the cache. (Official \[1] section 4.)
//! 5. `CACR` bits `C` and `CE` act when written and read as zero.
//!    (Official \[1] section 4.)
//! 6. The manual gives instruction times as best case, cache case and
//!    worst case clock counts that depend on pipeline alignment; there
//!    is no published per-cycle sequence. How those counts combine with a
//!    bus that can deny a cycle slot by slot is `U-4908`.
//! 7. Two matching IPL samples qualify a level. A transition to level 7
//!    overrides the mask. A forced instruction trap precedes trace and
//!    trace precedes interrupt entry. (Official \[1] §§6.1.7, 6.1.9,
//!    6.1.11, pp. 6-9–6-19.)
//!
//! # Known unknowns
//!
//! - `U-4908`: instruction timing against Chip RAM slot arbitration.
//! - `U-4913`: undefined divide flags and aliased long products.
//! - `U-4960`: reserved values in a full extension word.
//! - `U-4965`: ones in the reserved bits of a second word.
//! - `U-4970`: stack frame written by a format error.
//! - `U-4971`: operand-dependent word multiply and divide timing.
//! - `U-4972`: operand-dependent long multiply and divide timing.
//! - `U-4973`: bit and bit-field instruction timing.
//! - `U-4974`: decimal instruction timing and undefined BCD flags.
//! - `U-4975`: program-control instruction timing and `LINK A7` pushed value.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).
//! - \[3] Wikipedia, "Amiga CD32".
//!
//! - \[4] Musashi, `m68k_in.c` with SHA-256
//!   `7a5836fa60ac5c59f77adbcfe086a288d5356c3d373ab15d337986a4e51e0132`.
//!   Used as a second witness for the pattern of every first word and for
//!   the fields of the second words. No code taken.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod bus;
pub mod cond;
pub mod cpu;
pub mod decode;
mod disasm;
pub mod ea;
pub mod exception;
pub mod exec_atomic;
pub mod exec_bcd;
pub mod exec_bit;
pub mod exec_control;
pub mod exec_sys;
pub mod ext;
pub mod kernel;
pub mod pending;
pub mod second;
pub mod state;

pub use disasm::{Disassembly, disassemble};

#[cfg(test)]
mod tests;
