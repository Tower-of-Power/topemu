// SPDX-License-Identifier: MPL-2.0
//! DEC T-11 (DCT11-AA, DC310): a PDP-11 on one chip.
//!
//! **Used in**: Atari System 2 (*Paperboy*, *720 Degrees*, *Super Sprint*,
//! *Championship Sprint*, *APB*).
//!
//! # Overview
//!
//! A 16-bit processor with eight registers, 64 KiB of address space, four
//! coded interrupt lines and no memory management or floating point. A mode
//! word read from the bus at power-up selects the start address, the bus
//! width and the bus timing. \[1]
//!
//! The crate models the 16-bit bus with the standard microcycle, which is
//! three clocks. Other modes would change only times (the long microcycle)
//! or the number of bus cycles (the 8-bit bus) and have no user yet.
//!
//! # Execution model
//!
//! [`T11::step`] runs one whole instruction, or one interrupt entry, and
//! returns its clocks. No instruction can be interrupted and every time is
//! a published constant, so nothing is lost by not stepping single clocks,
//! except the place of each bus cycle inside its instruction. All bus
//! cycles happen, in order. A processor stopped in `WAIT` needs no steps:
//! [`T11::idle`] gives the clocks its polling loop takes to cover a span.
//!
//! # Registers
//!
//! | Register | Function |
//! | --- | --- |
//! | R0 .. R5 | general |
//! | R6 | stack pointer |
//! | R7 | program counter |
//! | PS bits 7:5 | priority |
//! | PS bit 4 | T, trace |
//! | PS bits 3:0 | N, Z, V, C |
//!
//! # Interrupts (\[1] table 1-2, official)
//!
//! | CP3..CP0 | Priority | Vectors, lowest code first (octal) |
//! | --- | ---: | --- |
//! | 1xxx with CP2 | 7 | 154, 150, 144, 140 |
//! | 1xxx without CP2 | 6 | 114, 110, 104, 100 |
//! | 01xx | 5 | 134, 130, 124, 120 |
//! | 00xx | 4 | 70, 64, 60 |
//!
//! The halt line and the power-fail line (vector 24) ignore the priority.
//! Halt has no vector: it stacks PS and PC and continues at the restart
//! address, four above the start address, with PS = 340.
//!
//! # Behaviour and quirks
//!
//! 1. Order of attention between instructions: halt, power fail, trace
//!    trap, coded lines. A coded request is taken when its priority is
//!    above PS bits 7:5. \[1] §1.5.4 (official).
//! 2. An entry reads the new PC and the new PS from the vector, then
//!    stacks the old PS and the old PC. \[1] §1.5.4 (official).
//! 3. An instruction that ends in a memory write reads the same location
//!    first, `MOV`, `CLR`, `SXT` and `MFPS` included. Stack pushes do not.
//!    \[1] chapter 8 (official). See [`Bus::read_ahead`].
//! 4. A source register that the destination mode changes is read after
//!    the change: with R0 = 1000, `MOV R0,(R0)+` stores 1002. With PC as
//!    the source and an index word in the destination, the stored value
//!    is the address of the instruction plus four. \[1] chapter 8
//!    (official).
//! 5. `JMP` and `JSR` to a register trap through vector 4. Every other
//!    undefined code traps through vector 10, `MARK` and `SPL` included.
//!    \[1] chapter 8 (official); \[2] agrees (consensus).
//! 6. Word accesses ignore address bit 0. There is no odd address trap,
//!    no bus time-out and no stack limit, and the PS has no address.
//!    \[1] chapter 8 (official).
//! 7. Auto-increment of a byte moves SP and PC by two. \[1] (official).
//! 8. The trace trap (vector 14) comes after an instruction that began
//!    with T set, even when that instruction cleared T. `RTI` that sets T
//!    traps at once; `RTT` lets one more instruction run. An instruction
//!    that traps by itself does not trace: the T in the stacked PS does it
//!    on return. T ends a `WAIT`. \[1] chapter 8 (official).
//! 9. `MTPS` cannot change T. \[1] §6.3 (official).
//! 10. `SBC` sets V whenever the destination was the most negative number,
//!     even with C clear. \[1] §6.3 (official).
//! 11. `WAIT` polls the request lines every three microcycles. \[1]
//!     appendix, note 2 (inferred from the two figures given there).
//!
//! # Times
//!
//! The module `timing` has them all. They come from \[1] appendix B and
//! \[2] and are official, except three: an interrupt entry, `RTT`, and the
//! trace trap, which is taken as equal to the other traps (inferred).
//!
//! # Known unknowns
//!
//! - [U-6540](../../../docs/unknowns/U-6540-t11-interrupt-entry.md):
//!   clocks of an interrupt entry and of `RTT`.
//! - The position of each bus cycle inside an instruction, and the clocks
//!   lost to a slow READY, belong to the board that adds them.
//!
//! # References
//!
//! - \[1] Digital Equipment Corporation, *DCT11-AA User's Guide*,
//!   EK-DCT11-UG: §1.5.4, §3.3, §4.2, chapter 6, chapter 8, appendix B.
//! - \[2] Digital Equipment Corporation, *DC310 (T-11) Engineering
//!   Specification*, revision E, March 1982: instruction times.
//! - \[3] MAME 0.284, commit `7b4d4c14e943847628522d5b9ea053600ac4faf1`,
//!   `src/devices/cpu/t11/t11.cpp:469-540` and `t11ops.hxx:490-600`: read
//!   to compare interrupts and undefined codes. No code copied.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate std;

mod cpu;
mod exec;
#[cfg(test)]
mod tests;
mod timing;

pub use cpu::{Bus, CARRY, NEGATIVE, OVERFLOW, PRIORITY, T11, TRACE, ZERO};
