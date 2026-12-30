// SPDX-License-Identifier: MPL-2.0
//! What the assemblers for the 68000 have in common.
//!
//! The listing text already is Motorola syntax. [`statement`] returns it for
//! the encodings that an assembler can choose from that text alone. A profile
//! then changes the notation and refuses what its own assembler rewrites.
//!
//! 1. An assembler picks the size of a branch and removes a zero
//!    displacement, so no relative operand and no `(0,An)` is spelled out.
//! 2. It clears the ignored bits of a brief index extension word, of the high
//!    byte of a byte immediate and of a static bit number. It rejects a MOVEM
//!    without registers.
//! 3. `$8000.W` to `$FFFF.W` get their sign-extended spelling.

use alloc::string::String;

use crate::listing::ListingRow;

/// One big-endian word of the encoding.
pub(super) fn word(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(2 * at..2 * at + 2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
}

pub(super) fn statement(row: &ListingRow<'_>) -> Option<String> {
    let text = row.instruction.as_str();
    let op = word(row.bytes, 0)?;
    let second = word(row.bytes, 1);
    let last = word(row.bytes, row.bytes.len() / 2 - 1)?;
    if row.relative_target.is_some() || text.starts_with("DC.W") || zero_displacement(text) {
        return None;
    }
    // Brief extension words carry two scale bits and a format bit that a
    // 68000 ignores. A MOVE can have one for each operand.
    let ignored = |extension: u16| extension & 0x0700 != 0;
    let indexed = if op >> 14 == 0 && (op >> 12) & 3 != 0 {
        ((op >> 3) & 7 == 6 && second.is_some_and(ignored)) || ((op >> 6) & 7 == 6 && ignored(last))
    } else {
        (text.contains(".W)") || text.contains(".L)")) && ignored(last)
    };
    let byte_immediate =
        (text.contains(".B ") && (op >> 12 == 0 || op & 0x3f == 0x3c)) || op >> 8 == 8;
    let wide = byte_immediate && text.contains('#') && second.is_some_and(|value| value > 0xff);
    let no_registers = op & 0xfb80 == 0x4880 && second == Some(0);
    (!(indexed || wide || no_registers)).then(|| sign_extended(text))
}

/// OR, SUB, CMP, AND and ADD of an immediate to `Dn`. Some assemblers write
/// ORI, SUBI, CMPI, ANDI and ADDI instead.
pub(super) fn has_immediate_form(op: u16) -> bool {
    matches!(op >> 12, 0x8 | 0x9 | 0xb | 0xc | 0xd)
        && op & 0x013f == 0x003c
        && op & 0x00c0 != 0x00c0
}

/// `(0,An)` would lose its extension word. `(0,An,Xn)` keeps it.
fn zero_displacement(text: &str) -> bool {
    text.match_indices("(0,A")
        .any(|(at, found)| text.as_bytes().get(at + found.len() + 1) == Some(&b')'))
}

fn sign_extended(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        let (head, tail) = rest.split_at(at + 1);
        out.push_str(head);
        let digits = tail.bytes().take_while(u8::is_ascii_hexdigit).count();
        if digits == 4 && tail[4..].starts_with(".W") && tail.as_bytes()[0] >= b'8' {
            out.push_str("FFFF");
        }
        out.push_str(&tail[..digits]);
        rest = &tail[digits..];
    }
    out.push_str(rest);
    out
}
