// SPDX-License-Identifier: MPL-2.0
//! Sony macroblock decoder (MDEC), the still and motion picture
//! decompression unit of the first `PlayStation`.
//!
//! # Used in
//!
//! - The first Sony `PlayStation`, every console model.
//!
//! # Overview
//!
//! The decoder turns run-length coded 8x8 blocks of frequency
//! coefficients into pixels. Software loads two quantisation tables and
//! one scale table, then sends a decode command followed by compressed
//! data, and reads back 8x8 blocks of pixels. A colour picture is made of
//! 16x16 macroblocks: two chroma blocks at half resolution and four luma
//! blocks. A monochrome picture is made of single luma blocks. The unit
//! has no interrupt. It asks for data on two DMA channels, one in each
//! direction \[1].
//!
//! This crate holds the registers, the table loads and the arithmetic
//! of one block as pure functions, up to the packed output words. The
//! input and output queues and the DMA requests that depend on them are not
//! written yet (see the unknowns).
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1], a reverse-engineering write-up backed by hardware
//! tests. Everything below carries that label unless a line says `open`
//! or `choice`. No emulator source was consulted.
//!
//! # Register / port map
//!
//! | Address | Access | Register |
//! |---|---|---|
//! | `0x1f80_1820` | write | Command word, then parameter words |
//! | `0x1f80_1820` | read | Decoded data (undefined when none is waiting) |
//! | `0x1f80_1824` | read | Status |
//! | `0x1f80_1824` | write | Control |
//!
//! Status:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 31 | Output queue empty |
//! | 30 | Input queue full, or last word received |
//! | 29 | Busy: receiving or processing parameters |
//! | 28 | Data-in request (input DMA enabled and ready) |
//! | 27 | Data-out request (output DMA enabled and data ready) |
//! | 26..25 | Output depth: 0 = 4 bit, 1 = 8 bit, 2 = 24 bit, 3 = 15 bit |
//! | 24 | Output signed |
//! | 23 | Value of bit 15 of each 15-bit pixel |
//! | 22..19 | Read as zero |
//! | 18..16 | Current block: 0..3 = Y1..Y4, 4 = Cr, 5 = Cb; monochrome is always 4 |
//! | 15..0 | Parameter words still expected, minus one (`0xffff` = none) |
//!
//! Control:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 31 | Reset: abort the command and set status to `0x8004_0000` |
//! | 30 | Enable the data-in request |
//! | 29 | Enable the data-out request |
//! | 28..0 | Not used |
//!
//! Command word, number in bits 31..29:
//!
//! | Number | Command | Fields | Parameters |
//! |---|---|---|---|
//! | 1 | Decode macroblocks | 28..27 depth, 26 signed, 25 bit 15, 15..0 word count | compressed data |
//! | 2 | Set quantisation tables | 0 = also the chroma table | 64 bytes luma, then 64 bytes chroma if bit 0 |
//! | 3 | Set scale table | none | 64 signed 16-bit values, 14 fraction bits |
//! | 0, 4..7 | No function | none | none |
//!
//! # Behaviour and quirks
//!
//! 1. **Status copies.** Every command copies its bits 28..25 to status
//!    bits 26..23. The decode command also sets status bits 15..0 to its
//!    word count minus one. A command with no function copies its bits
//!    15..0 to status bits 15..0 unchanged.
//! 2. **Compressed data.** A block is a stream of 16-bit words. The first
//!    holds the quantisation scale in bits 15..10 and the signed 10-bit DC
//!    term in bits 9..0. Each later word holds a count of zero
//!    coefficients to skip in bits 15..10 and a signed 10-bit coefficient
//!    in bits 9..0. The word `0xfe00` ends the block. The same word before
//!    the first word of a block is padding and is skipped.
//! 3. **End of block.** The end word needs no special test while a block
//!    is open: its skip count of 63 always moves past the last
//!    coefficient.
//! 4. **Dequantisation.** The DC term is multiplied by entry 0 of the
//!    quantisation table. Every other coefficient is multiplied by its
//!    table entry and by the scale, 4 is added and the result is divided
//!    by 8. Each result is saturated to -1024..=1023.
//! 5. **Scale zero.** With a scale of zero the table is not used: each
//!    value is doubled, and the coefficients are stored in the order they
//!    arrive, not in zigzag order.
//! 6. **Zigzag.** With a non-zero scale, coefficient *k* of the stream
//!    goes to the raster position given by the inverse zigzag table.
//! 7. **Inverse transform.** Two passes over the block, each a sum of
//!    eight products with the scale table. The hardware uses the upper 13
//!    bits of each 16-bit table entry. The reference divides each sum by
//!    `0x2000` after adding `0xfff`, and states that this does not match
//!    hardware in every case (`open`, U-4561).
//! 8. **Block order.** A colour macroblock arrives as Cr, Cb, Y1, Y2, Y3,
//!    Y4. The luma blocks are upper left, upper right, lower left, lower
//!    right. Each chroma sample covers 2x2 pixels.
//! 9. **Colour conversion.** Red is luma plus 1.402 Cr. Blue is luma plus
//!    1.772 Cb. Green is luma minus 0.3437 Cb minus 0.7143 Cr. Each sum is
//!    saturated to -128..=127. Unsigned output then inverts bit 7. The
//!    width of the fixed-point constants is not known (`open`, U-4562).
//! 10. **Monochrome.** Luma is cut to a signed 9-bit value, saturated to
//!     -128..=127, and bit 7 is inverted for unsigned output.
//! 11. **Output order.** A colour macroblock leaves as four 8x8 blocks.
//!     The output DMA channel reorders them into 16-pixel rows using the
//!     current block field; a program that reads the register itself does
//!     the reordering. Both DMA channels are normally used with blocks of
//!     32 words.
//! 12. **Scale table.** Software is expected to load the standard table
//!     ([`SCALE_STANDARD`]); the command accepts any values.
//! 13. **Word packing.** \[1] does not describe it. The output is meant to
//!     be copied to video memory unchanged, so this crate packs pixels the
//!     way the graphics chip reads them (`choice`, U-4563): the first pixel
//!     in the lowest bits; red, green, blue from the lowest byte up at 24
//!     bits; red in bits 4..0, green in 9..5, blue in 14..10 at 15 bits.
//!     The narrow formats keep the upper bits of each 8-bit value and drop
//!     the rest (`choice`, U-4562). A block takes 8, 16, 48 or 32 words at
//!     4, 8, 24 or 15 bits.
//!
//! # Known unknowns
//!
//! - U-4560: decode time per block.
//! - U-4561: rounding in dequantisation and in the inverse transform.
//! - U-4562: fixed-point width and rounding of the colour conversion.
//! - U-4563: parameter counting of the table commands, a decode command
//!   with a word count of zero, the data-out request and the packing of
//!   pixels into output words.
//!
//! # References
//!
//! 1. psx-spx, "Macroblock Decoder (MDEC)",
//!    <https://psx-spx.consoledev.net/macroblockdecodermdec/>. Community
//!    hardware specification. Confidence: high for the register layout,
//!    the command set and the data format; medium for the arithmetic,
//!    which the document itself marks as approximate in three places.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register fields and samples are explicit fixed-width bit patterns"
)]

mod block;
mod command;
mod mdec;
mod tables;

pub use block::{
    colour_block, decode_block, inverse_transform, mono_block, pack_colour15, pack_colour24,
    pack_mono4, pack_mono8,
};
pub use command::{Command, Depth};
pub use mdec::{Mdec, Snapshot};
pub use tables::{SCALE_STANDARD, ZAGZIG, ZIGZAG};

/// Bus address of the command and data register.
pub const DATA_ADDRESS: u32 = 0x1f80_1820;
/// Bus address of the status and control register.
pub const CONTROL_ADDRESS: u32 = 0x1f80_1824;
/// Status after a reset through the control register.
pub const STATUS_RESET: u32 = 0x8004_0000;
/// The word that ends a block and pads the stream.
pub const END_OF_BLOCK: u16 = 0xfe00;
/// Revision of the behaviour this crate implements. A stored state with
/// another revision is refused.
pub const BEHAVIOUR_REV: u16 = 1;
