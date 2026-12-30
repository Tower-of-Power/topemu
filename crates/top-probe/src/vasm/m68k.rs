// SPDX-License-Identifier: MPL-2.0
//! Checks on 68000 listing text that every mnemonic profile shares.
//!
//! The decoder normalizes some encodings, so its text can name fewer bits
//! than the row holds. A profile adds the choices of its own assembler.

use alloc::string::String;

use crate::listing::ListingRow;

/// Word `at` of the encoding.
pub(super) fn word(row: &ListingRow<'_>, at: usize) -> Option<u16> {
    row.bytes
        .get(2 * at..2 * at + 2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
}

/// Whether the text holds every bit of the encoding and names no operand
/// whose size or form an assembler picks: a relative target or `(0,An)`.
pub(super) fn is_complete(row: &ListingRow<'_>) -> bool {
    let text = row.instruction.as_str();
    let last = (row.bytes.len() / 2).saturating_sub(1);
    let (Some(op), Some(last)) = (word(row, 0), word(row, last)) else {
        return false;
    };
    let second = word(row, 1);
    if row.relative_target.is_some() || text.starts_with("DC.W") || zero_displacement(text) {
        return false;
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
    !(indexed || wide || no_registers)
}

/// `(0,An)` would lose its extension word. `(0,An,Xn)` keeps it.
fn zero_displacement(text: &str) -> bool {
    text.match_indices("(0,A")
        .any(|(at, found)| text.as_bytes().get(at + found.len() + 1) == Some(&b')'))
}

/// `$8000.W` becomes `$FFFF8000.W`, the address that the CPU forms.
pub(super) fn sign_extended(text: &str) -> String {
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
