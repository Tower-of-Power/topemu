// SPDX-License-Identifier: MPL-2.0
//! General Instrument SP0256 speech processor, and the SPB640 speech FIFO.
//!
//! # Overview
//!
//! The SP0256 is a 12-pole digital filter (the vocal tract model) fed by an
//! impulse or noise source, and a small sequencer that reads a serial bit
//! stream and updates the filter's sixteen parameter registers. The host
//! writes an eight-bit command; the sequencer starts at the matching entry
//! point and runs until it returns with no caller. \[1]\[2]
//!
//! The stream comes from serial speech ROMs, each of which keeps its own
//! copy of the program counter and return register (\[1] table 4). The
//! crate models that as [`SpeechMemory`], so the owner decides which chips
//! answer: the internal ROM, more ROMs, or a FIFO. The contents are never
//! part of this crate.
//!
//! # Clocks
//!
//! One output sample takes 312 periods of the crystal: 3.12 MHz gives
//! 10 kHz (official for both figures \[1], the ratio follows). The caller
//! calls [`Sp0256::sample`] once per sample period.
//!
//! # Parameter registers, in load order (\[1] table 3)
//!
//! | Index | Name | Meaning |
//! | --- | --- | --- |
//! | 0 | A | amplitude: exponent in bits 7:5, mantissa in bits 4:0 |
//! | 1 | P | pitch period in samples; 0 selects noise |
//! | 2, 4 .. 12 | B1 .. B6 | second coefficient of each filter stage |
//! | 3, 5 .. 13 | F1 .. F6 | first coefficient of each filter stage |
//! | 14 | AI | added to A after each pitch period |
//! | 15 | PI | added to P after each pitch period |
//!
//! # Instructions
//!
//! Bits arrive least significant first, except branch addresses, which
//! arrive most significant first. An instruction is a four-bit immediate
//! followed by a four-bit opcode. The numbers below read the opcode least
//! significant bit first, as \[1] does; \[2] writes the same bits in arrival
//! order, so its opcode numbers are these with the bits reversed.
//!
//! | Op | Function | Immediate |
//! | --- | --- | --- |
//! | 0 | return when zero, else set the page register | page |
//! | 1 | set mode: repeat bits 5:4, precision, twelve poles | |
//! | 2 | load A, P, stages 4 to 6; clear the rest | repeat |
//! | 3 | load A, P, all stages; clear AI, PI | repeat |
//! | 4 | load A, P, all stages, AI, PI | repeat |
//! | 5 | load A, high bits of F1 to F3 | repeat |
//! | 6 | load A, high bits of F4 to F6 | repeat |
//! | 7 | load A, P | repeat |
//! | 8 | load everything at eight bits; AI, PI in twelve-pole mode | repeat |
//! | 9 | add to A, P, all stages | repeat |
//! | 10 | load A, P, high bits of F1 to F3 | repeat |
//! | 11 | add to A, P, stages 4 to 6 | repeat |
//! | 12 | load A, high bits of F1 to F3, AI, PI | repeat |
//! | 13 | jump to subroutine, one level | address 11:8 |
//! | 14 | jump | address 11:8 |
//! | 15 | silence | repeat |
//!
//! # Notes
//!
//! 1. The repeat count is the number of pitch periods the parameters stay
//!    in force: four bits from the instruction and two from the last mode
//!    instruction, which are used once. (official \[1])
//! 2. A repeat count of zero chains the instruction with the next one: no
//!    data follows, and the data of the whole chain follows its last
//!    instruction, in load order. (official \[1]; \[2] reports that such an
//!    instruction has no data and suspects more. U-4306)
//! 3. In ten-pole mode the last stage is not loaded and is cleared.
//!    (official \[1]) Ops 7 and 8 are not affected. (single \[2])
//! 4. Two bit maps give the width and position of each field, by the
//!    precision bit; additions have maps of their own. (official \[1],
//!    agrees with \[2])
//! 5. Coefficients are stored in two's complement, turned into sign and
//!    magnitude, and expanded to ten bits by a table with four linear
//!    pieces. A positive code gives a negative coefficient. (official \[1])
//! 6. A noise period lasts 64 samples. (official \[1])
//! 7. An entry point is `$1000` plus twice the command. (official \[1]\[2])
//! 8. The page register starts at 1, keeps its value, and supplies address
//!    bits 15:12 of every branch. (single \[2]; \[1] describes it as a prefix
//!    of one branch)
//! 9. Silence clears every parameter and runs periods of 64 samples.
//!    (single \[2])
//! 10. The filter memory is cleared when a pitch period starts, and the
//!     registers when a command starts. (single \[4])
//!
//! # Known unknowns
//!
//! All under U-4306: the noise generator's polynomial (a 15-bit register
//! with taps for `$4001`, single \[4]), the overflow behaviour of the filter
//! adders (this crate wraps at 16 bits; \[1] states a 15-bit data path), the
//! output range (\[1] states a seven-bit pulse-width converter, \[4] uses
//! eight bits), the time the sequencer needs to fetch, and what the chip
//! plays while a FIFO is empty (this crate is silent and resumes).
//!
//! # References
//!
//! - \[1] General Instrument, "SP0256 design specification", document control 0380-20, November 1981 (scan, bitsavers `components/gi/speech`).
//! - \[2] J. Zbiciak and F. Palazzolo, "SP0256 Instruction Set", revised 23 September 2000 (bitsavers `components/gi/speech`).
//! - \[3] Intellivision Wiki, pages "SPB640" and "SP0256-012". <http://wiki.intellivision.us/>
//! - \[4] MAME, `src/devices/sound/sp0256.cpp`, read for observed behaviour only: noise register, period start, FIFO selection and status.
//!
//! # Provenance
//!
//! Written from \[1] and \[2]. The author read parts of \[4] for the facts
//! marked with it; no code or table was taken from it.

#![no_std]
#![forbid(unsafe_code)]

mod chip;
mod fifo;
mod filter;
mod memory;
mod microcode;

#[cfg(test)]
mod tests;

pub use chip::Sp0256;
pub use fifo::{FIFO_DECLES, Fifo, FifoWrite};
pub use filter::{amplitude, coefficient};
pub use memory::{RomPosition, SpeechMemory};

/// Crystal periods per output sample.
pub const CLOCKS_PER_SAMPLE: u32 = 312;
