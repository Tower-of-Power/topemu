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
//! This crate is a skeleton: register and flag structures, the element
//! selection rule, the accumulator and its three clamps, the interface
//! register bits with the status write rule, and the decode tables.
//! Module `compute` holds the first vector computations (logic, add and
//! subtract with carry, absolute value, accumulator read) and module
//! `multiply` the twelve fixed-point multiplies, module `compare` the four
//! compares and the merge. The rest of
//! instruction execution is plan group RSP (`docs/research/n64/plan.md`).
//!
//! Evidence label: `doc-recalled` means stated from knowledge of \[1], whose
//! section list was read on 2026-12-23 but whose contents were not re-read
//! while this file was written. Ticket R-SPEC-RSP re-reads them. Nothing here
//! was taken from an emulator.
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
//! All rows are `doc-recalled` \[1].
//!
//! # Behaviour and quirks
//!
//! 1. Element 0 of a vector register is its most significant 16 bits. Memory
//!    is big-endian (`doc-recalled` \[1]).
//! 2. The second source operand of a vector computation passes through an
//!    element selector of four bits: 0 and 1 use the register as it is; 2 and
//!    3 repeat one element of each pair; 4 to 7 repeat one element of each
//!    half; 8 to 15 repeat one element everywhere (`doc-recalled` \[1]). See
//!    [`select`].
//! 3. Every multiply writes the accumulator and returns a clamped slice of
//!    it. Three clamps exist: signed on the upper 32 bits, unsigned on the
//!    upper 32 bits, and the low 16 bits unless the upper 32 overflow a
//!    signed 16-bit value (`doc-recalled` \[1]). See [`Accumulator`].
//! 4. `SP_STATUS` is written as set and clear command bits. A write with
//!    both the set and the clear bit of one flag leaves the flag unchanged
//!    (`doc-recalled` \[1]). See [`Sp::write_status`].
//! 5. Vector opcodes without a documented function, and element fields out of
//!    the documented range of the load and store forms, are U-5121. They
//!    decode as `VectorOp::Rsvd`.
//! 6. The reciprocal and inverse-square-root instructions use two 512-entry
//!    ROM tables. Their generating rule has to come from documentation; until
//!    then no table exists in this crate (U-5120).
//!
//! # Known unknowns
//!
//! - U-5120: generating rule of the reciprocal tables.
//! - U-5121: reserved scalar and vector opcodes and out-of-range element
//!   fields.
//! - U-5122: pipeline timing visible to the main processor.
//!
//! # References
//!
//! 1. N64brew wiki, *Reality Signal Processor*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor>, sections "Specs",
//!    "RSP CPU core", "RSP CPU pipeline", "RSP interface".

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns"
)]

pub mod compare;
pub mod compute;
mod decode;
pub mod multiply;
pub mod sp;
mod vector;

pub use decode::{
    LoadStore, Op, VectorOp, decode, decode_load_store, decode_vector, element, move_element,
    offset, vd, vs, vt,
};
pub use sp::{Interrupt, Sp};
pub use vector::{Accumulator, ELEMENTS, Registers, Vector, VectorUnit, select};

/// Clock in hertz: the Reality Co-Processor clock (`doc-recalled` \[1]).
pub const CLOCK_HZ: u32 = 62_500_000;

/// Size in bytes of the data memory and of the instruction memory.
pub const MEMORY_BYTES: usize = 0x1000;

/// Mask of the program counter: 12 bits, word aligned.
pub const PC_MASK: u32 = 0xffc;
