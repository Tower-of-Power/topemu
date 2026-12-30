// SPDX-License-Identifier: MPL-2.0
//! Macro Assembler AS (`asl` + `p2bin`) profile (RE-MD-29).
//!
//! The listing text is AS syntax already, apart from the notation of
//! numbers. It is only emitted when AS assembles it back to the very same
//! bytes. Everything else stays literal, with the text in a comment.
//!
//! 1. `padding off` keeps odd-length data in place. `supmode on` admits
//!    privileged 68000 instructions without a warning.
//! 2. AS picks the size of a branch and removes a zero displacement, so no
//!    relative operand and no `(0,An)` is spelled out.
//! 3. AS clears the ignored bits of a brief index extension word, of the
//!    high byte of a byte immediate and of a static bit number. It rejects a
//!    MOVEM without registers. Such encodings stay literal.
//! 4. `$8000.W` to `$FFFF.W` need their sign-extended spelling.
//! 5. A Z80 number starts with a digit and ends in `h`. JR and DJNZ stay
//!    literal, as do SLL, the ED aliases, redundant prefixes and the
//!    undocumented halves of IX and IY.
//! 6. The Z80 target ends at `$FFFF`. AS stops with an address overflow
//!    beyond that.
//!
//! Method: every opcode word with ten extension patterns, and every Z80
//! opcode of each prefix page with five operand patterns, went through
//! `asl -q` and `p2bin -q`, and the output was compared with the input.
//!
//! References:
//! - AS User's Manual, <http://john.ccac.rwth-aachen.de:8000/as/>
//!   (`PADDING`, `SUPMODE`, `CPU`, number notations). Confidence: high,
//!   checked with version 1.42 Beta, build 318.
//! - The source hash and build steps are in `tools/build-ngp-asl.sh`.

use alloc::{borrow::Cow, string::String};

use super::{Data, Syntax};
use crate::{analyze::Isa, listing::ListingRow};

pub(super) const M68K: Syntax = Syntax {
    name: "asl_68000",
    format: "asl",
    isa: Isa::M68k,
    header: "    cpu 68000\n    supmode on\n    padding off\n    org 0\n",
    byte: Data::new("dc.b", "$", ""),
    word: Some(Data::new("dc.w", "$", "")),
    long: Some(Data::new("dc.l", "$", "")),
    code_words: true,
    max_image: None,
    encode: m68k,
};

pub(super) const Z80: Syntax = Syntax {
    name: "asl_z80",
    format: "asl",
    isa: Isa::Z80,
    header: "    cpu z80\n    org 0\n",
    byte: Data::new("db", "0", "h"),
    word: None,
    long: None,
    code_words: false,
    max_image: Some(0x1_0000),
    encode: z80,
};

fn m68k(row: &ListingRow<'_>) -> Option<Cow<'static, str>> {
    let text = row.instruction.as_str();
    let word = |at: usize| {
        row.bytes
            .get(2 * at..2 * at + 2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
    };
    let op = word(0)?;
    let second = word(1);
    let last = word(row.bytes.len() / 2 - 1)?;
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
    (!(indexed || wide || no_registers)).then(|| Cow::Owned(sign_extended(text)))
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

fn z80(row: &ListingRow<'_>) -> Option<Cow<'static, str>> {
    let documented = match *row.bytes {
        [0xcb, op] => !matches!(op, 0x30..=0x37),
        [0xdd | 0xfd, 0xcb, _, op] => op & 7 == 6 && op != 0x36,
        [0xdd | 0xfd, op, ..] => indexed(op),
        [0xed, op, ..] => extended(op),
        [_, ..] => row.relative_target.is_none(),
        [] => false,
    };
    documented.then(|| Cow::Owned(intel(&row.instruction)))
}

/// Documented instructions of the DD and FD pages.
const fn indexed(op: u8) -> bool {
    matches!(
        op,
        0x09 | 0x19
            | 0x21..=0x23
            | 0x29..=0x2b
            | 0x34..=0x36
            | 0x39
            | 0x46
            | 0x4e
            | 0x56
            | 0x5e
            | 0x66
            | 0x6e
            | 0x70..=0x75
            | 0x77
            | 0x7e
            | 0x86
            | 0x8e
            | 0x96
            | 0x9e
            | 0xa6
            | 0xae
            | 0xb6
            | 0xbe
            | 0xe1
            | 0xe3
            | 0xe5
            | 0xe9
            | 0xf9
    )
}

/// The encoding AS chooses for each instruction of the ED page. The HL forms
/// at 63 and 6B have a shorter equivalent.
const fn extended(op: u8) -> bool {
    matches!(
        op,
        0x40..=0x4b
            | 0x4d
            | 0x4f..=0x53
            | 0x56..=0x5b
            | 0x5e..=0x62
            | 0x67..=0x6a
            | 0x6f
            | 0x72
            | 0x73
            | 0x78..=0x7b
            | 0xa0..=0xa3
            | 0xa8..=0xab
            | 0xb0..=0xb3
            | 0xb8..=0xbb
    )
}

/// `$1F` becomes `01Fh`.
fn intel(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let digits = tail.bytes().take_while(u8::is_ascii_hexdigit).count();
        out.push('0');
        out.push_str(&tail[..digits]);
        out.push('h');
        rest = &tail[digits..];
    }
    out.push_str(rest);
    out
}
