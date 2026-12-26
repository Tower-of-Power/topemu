// SPDX-License-Identifier: MPL-2.0
//! Reality Signal Processor (RSP), the programmable half of the Nintendo 64
//! Reality Co-Processor (`RCP-NUS`).
//!
//! # Used in
//!
//! - Nintendo 64, all board revisions.
//!
//! # Overview
//!
//! A 32-bit MIPS-like scalar core with a vector unit, clocked at 62.5 MHz.
//! It runs programs ("microcode") that each game loads into 4 KiB of
//! instruction memory, on 4 KiB of data memory. The program counter is 12
//! bits. The core has no multiply, divide, 64-bit operations, exceptions or
//! interrupts; `BREAK` halts it. Its coprocessor 0 is the set of interface
//! registers shared with the main processor, and its coprocessor 2 is the
//! vector unit: 32 registers of eight 16-bit elements, a 48-bit accumulator
//! per element and three flag registers \[1].
//!
//! Implemented so far: the instruction set, one instruction per call of
//! [`Core::step`], and the interface register bits with the status write
//! rule. Module `scalar` describes the scalar core, `transfer` the vector loads
//! and stores, `multiply` the multiplies, `compute` logic and carries,
//! `compare` compares and clips, `reciprocal` the divide group with its
//! tables. Module `timing` counts the clocks of a program. The data transfers
//! are in [`sp`].
//!
//! Evidence labels: `hardware-verified` means an expected result of \[2],
//! whose author ran it on consoles; `doc-verified` means read in the cited
//! page on 2026-12-24; `reference` means that only another implementation
//! states it.
//!
//! # Register / port map
//!
//! ```text
//! Main-processor address  CP0  Name            Notes
//! 0x0404_0000              0   SP_DMA_SPADDR   bit 12: 0 data, 1 instruction memory
//! 0x0404_0004              1   SP_DMA_RAMADDR  24 bits
//! 0x0404_0008              2   SP_DMA_RDLEN    length-1 (11..0), count-1 (19..12), skip (31..20)
//! 0x0404_000C              3   SP_DMA_WRLEN    as RDLEN, towards main memory
//! 0x0404_0010              4   SP_STATUS       see `sp::status` and `sp::command`
//! 0x0404_0014              5   SP_DMA_FULL     read only
//! 0x0404_0018              6   SP_DMA_BUSY     read only
//! 0x0404_001C              7   SP_SEMAPHORE    reads 0 then sets; a write clears
//! 0x0408_0000              -   SP_PC           12 bits
//! (display processor)   8..15  DP_START .. DP_TMEM_BUSY, owned by the RDP
//! ```
//!
//! The rows of this chip are `doc-verified` \[3]; the display processor's
//! registers are described in its own crate.
//!
//! # Behaviour and quirks
//!
//! 1. Element 0 of a vector register is its most significant 16 bits. Memory
//!    is big-endian (`doc-verified` \[5]).
//! 2. The second source operand of a vector computation passes through an
//!    element selector of four bits: 0 and 1 use the register as it is; 2 and
//!    3 repeat one element of each pair; 4 to 7 repeat one element of each
//!    half; 8 to 15 repeat one element everywhere (`hardware-verified` \[2]). See
//!    [`select`].
//! 3. Every multiply writes the accumulator and returns a clamped slice of
//!    it. Three clamps exist: signed on the upper 32 bits, unsigned on the
//!    upper 32 bits, and the low 16 bits unless the upper 32 overflow a
//!    signed 16-bit value (`hardware-verified` \[2]). See [`Accumulator`].
//! 4. `SP_STATUS` is written as set and clear command bits. A write with
//!    both the set and the clear bit of one flag leaves the flag unchanged
//!    (`hardware-verified` \[2]). See [`Sp::write_status`].
//! 5. The vector opcodes without a function all do the same: the sum of the
//!    operands goes to the low slice of the accumulator, the destination is
//!    cleared and the flags stay. Two opcodes, 55 and 63, do nothing
//!    (`hardware-verified` \[2]).
//! 6. The reciprocal and inverse-square-root instructions use two 512-entry
//!    tables; module `reciprocal` gives the rule of each entry
//!    (`hardware-verified` \[2]).
//!
//! # Known unknowns
//!
//! - U-5121: reserved scalar opcodes.
//! - U-5123: whether the core is halted after power-up.
//! - U-5122: pipeline timing visible to the main processor, and what the
//!   published pipeline rules leave open.
//!
//! # References
//!
//! 1. N64brew wiki, *Reality Signal Processor*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor>, sections "Specs",
//!    "RSP CPU core", "RSP CPU pipeline", "RSP interface".
//! 2. n64-systemtest, a test ROM run on consoles by its author (MIT),
//!    <https://github.com/lemmy-64/n64-systemtest>, commit
//!    `196f5421173220eb2f63a7a99c64795dc0ea0698`, `src/tests/rsp/`. File
//!    names in this crate are relative to that folder.
//! 3. N64brew wiki, *Reality Signal Processor/Interface*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor/Interface>, revision
//!    5376 of 2024-03-19.
//! 4. N64brew wiki, *Reality Signal Processor/CPU Pipeline*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor/CPU_Pipeline>, read
//!    2026-12-24.
//! 5. N64brew wiki, *Reality Signal Processor/CPU Core*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor/CPU_Core>, read
//!    2026-12-24.
//! 6. ares, `ares/n64/rsp/rsp.cpp:130`, commit
//!    `99a40a48677075c4b6b120ef69c656fe48fbed98`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns"
)]

extern crate alloc;

mod compare;
mod compute;
mod decode;
mod disassemble;
mod execute;
mod fast_multiply;
mod multiply;
mod reciprocal;
mod scalar;
pub mod sp;
mod timing;
mod transfer;
mod vector;

pub use decode::{
    LoadStore, Op, VectorOp, decode, decode_load_store, decode_vector, element, move_element,
    offset, vd, vs, vt,
};
pub use disassemble::Instruction;
pub use execute::execute_vector;
pub use reciprocal::{Function, divide};
pub use scalar::{Core, Interface, Step};
pub use sp::{Interrupt, Ram, Sp, Transfer};
pub use timing::{Program, Timing};
pub use transfer::Memory;
pub use vector::{Accumulator, ELEMENTS, Registers, Vector, VectorUnit, select};

/// Clock in hertz: the Reality Co-Processor clock (`doc-verified` \[1]).
pub const CLOCK_HZ: u32 = 62_500_000;

/// Size in bytes of the data memory and of the instruction memory.
pub const MEMORY_BYTES: usize = 0x1000;

/// Mask of the program counter: 12 bits, word aligned.
pub const PC_MASK: u32 = 0xffc;
