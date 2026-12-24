// SPDX-License-Identifier: MPL-2.0
//! The Blitter's data path: control fields, the logic function and fill.
//!
//! The Blitter combines up to three sources A, B and C into destination
//! D, one 16-bit word per step. (Official \[1] chapter 6.)
//!
//! ```text
//! BLTCON0  15-12 ASH   11 USEA  10 USEB  9 USEC  8 USED  7-0 LF
//! BLTCON1  15-12 BSH   7 DOFF   4 EFE    3 IFE   2 FCI   1 DESC  0 LINE
//!          line mode:  6 SIGN   4 SUD    3 SUL   2 AUL   1 SING  0 LINE
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The eight `LF` bits are the truth table of the function: bit 7 is
//!    the output for `A B C` all ones, bit 0 for all zeros, with A as the
//!    most significant selector. (Official \[1], "minterms".)
//! 2. A and B pass through barrel shifters of `ASH` and `BSH` bits; a
//!    shift carries bits into the next word of the line. A is masked with
//!    the first-word and last-word masks before shifting. (Official
//!    \[1].)
//! 3. Fill works on the result word from the least significant bit
//!    upward and is meant for descending mode. A set bit toggles the
//!    carry. Inclusive fill outputs the bit or the carry; exclusive fill
//!    outputs the carry alone, which drops the left edge. The carry
//!    starts each line at `FCI` and runs across the words of the line.
//!    (Official \[1], "area fill".)
//! 4. The order and number of bus cycles per word for each combination
//!    of enabled channels, and how they share slots with the processor,
//!    are not in the manual at cycle level; community diagrams document
//!    them (consensus \[8], plan ticket A-15).
//!
//! References are numbered in the crate header.

/// `BLTCON0`: source A enable.
pub const USEA: u16 = 0x0800;
/// `BLTCON0`: source B enable.
pub const USEB: u16 = 0x0400;
/// `BLTCON0`: source C enable.
pub const USEC: u16 = 0x0200;
/// `BLTCON0`: destination D enable.
pub const USED: u16 = 0x0100;

/// `BLTCON1`: destination output off (enhanced chipset and later).
pub const DOFF: u16 = 0x0080;
/// `BLTCON1`: exclusive fill enable.
pub const EFE: u16 = 0x0010;
/// `BLTCON1`: inclusive fill enable.
pub const IFE: u16 = 0x0008;
/// `BLTCON1`: fill carry input.
pub const FCI: u16 = 0x0004;
/// `BLTCON1`: descending (decrementing address) mode.
pub const DESC: u16 = 0x0002;
/// `BLTCON1`: line mode.
pub const LINE: u16 = 0x0001;

/// `BLTCON1`, line mode: the error term is negative.
pub const SIGN: u16 = 0x0040;
/// `BLTCON1`, line mode: the major axis is horizontal.
pub const SUD: u16 = 0x0010;
/// `BLTCON1`, line mode: the minor axis moves up or left.
pub const SUL: u16 = 0x0008;
/// `BLTCON1`, line mode: the major axis moves up or left.
pub const AUL: u16 = 0x0004;
/// `BLTCON1`, line mode: one pixel for each row of the picture.
pub const SING: u16 = 0x0002;

/// The shift count in bits 15 to 12 of either control register.
#[must_use]
pub fn shift(control: u16) -> u32 {
    u32::from(control >> 12)
}

/// The logic function in the low byte of `BLTCON0`.
#[must_use]
pub const fn function(bltcon0: u16) -> u8 {
    let [_, low] = bltcon0.to_be_bytes();
    low
}

/// The logic function applied to one word of each source (quirk 1).
#[must_use]
pub const fn logic(function: u8, a: u16, b: u16, c: u16) -> u16 {
    let mut d = 0;
    if function & 0x80 != 0 {
        d |= a & b & c;
    }
    if function & 0x40 != 0 {
        d |= a & b & !c;
    }
    if function & 0x20 != 0 {
        d |= a & !b & c;
    }
    if function & 0x10 != 0 {
        d |= a & !b & !c;
    }
    if function & 0x08 != 0 {
        d |= !a & b & c;
    }
    if function & 0x04 != 0 {
        d |= !a & b & !c;
    }
    if function & 0x02 != 0 {
        d |= !a & !b & c;
    }
    if function & 0x01 != 0 {
        d |= !a & !b & !c;
    }
    d
}

/// Fills one result word (quirk 3). `carry` is the fill carry entering
/// the word; the returned pair is the filled word and the carry leaving
/// it. `exclusive` selects exclusive over inclusive fill.
#[must_use]
pub const fn fill(word: u16, carry: bool, exclusive: bool) -> (u16, bool) {
    let mut carry = carry;
    let mut out = 0;
    let mut bit = 0;
    while bit < 16 {
        let set = (word >> bit) & 1 != 0;
        carry ^= set;
        if carry || (set && !exclusive) {
            out |= 1 << bit;
        }
        bit += 1;
    }
    (out, carry)
}
