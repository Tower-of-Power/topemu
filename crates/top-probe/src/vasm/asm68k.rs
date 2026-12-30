// SPDX-License-Identifier: MPL-2.0
//! ASM68K (SN 68k, Psy-Q) profile, also for `clownassembler` (RE-MD-30).
//!
//! A statement is only emitted when the assembler turns it back into the
//! very same bytes. Everything else stays literal, with the listing text in
//! a comment.
//!
//! 1. `ae-` keeps word data in place after an odd number of bytes. The
//!    default inserts a byte.
//! 2. The other options in the header turn off every optimization, in case
//!    a command line or the environment turned one on. They would shorten
//!    branches, absolute addresses, zero displacements and immediates.
//!    `clownassembler` has no such optimizations except `oz`, and warns that
//!    it does not know the other six.
//! 3. No relative operand is spelled out, because the source starts at
//!    physical byte zero and not at the PC. `0(An)` stays literal too, since
//!    `oz+` removes its extension word.
//! 4. ADD, SUB, AND, OR and CMP of an immediate to `Dn` assemble to ADDI,
//!    SUBI, ANDI, ORI and CMPI. The encoding with an immediate source
//!    operand therefore stays literal.
//! 5. The ignored bits of a brief index extension word and of the high byte
//!    of a byte immediate are lost. A MOVEM without registers is rejected.
//! 6. A static bit number beyond the operand (31 for `Dn`, 7 for memory)
//!    draws a warning, so it stays literal.
//! 7. `$8000.W` to `$FFFF.W` need their sign-extended spelling.
//! 8. Displacements use `d(An)` and `d(An,Xn.s)`, the form in the manual.
//!
//! Method: every opcode word went through `clownassembler`, first ungated
//! with ten extension patterns to find these rules, then gated with random
//! and boundary extension words. The output was compared with the input.
//!
//! Known unknowns: the original `ASM68K.EXE` was not run. Its options and
//! syntax come from the manual, and its encodings from `clownassembler`.
//!
//! References:
//! - Psy-Q Saturn manual, "Assembler Options" (chapter 9) and "ASM68K
//!   Command Line" (chapter 2),
//!   <http://antime.kapsi.fi/sega/files/SATMAN.pdf>. Confidence: high for
//!   the options and their defaults.
//! - `clownassembler` 2.0, commit 9db921d38f89,
//!   <https://github.com/Clownacy/clownassembler>, used as a black box.
//!   Confidence: high for its own output, medium for `ASM68K.EXE`.

use alloc::{borrow::Cow, string::String};

use super::{Data, Syntax, m68k};
use crate::{analyze::Isa, listing::ListingRow};

pub(super) const M68K: Syntax = Syntax {
    name: "asm68k_68000",
    format: "asm68k",
    isa: Isa::M68k,
    header: "    opt ae-,op-,os-,ow-,oz-,oaq-,osq-,omq-\n    org 0\n",
    byte: Data::new("dc.b", "$", ""),
    word: Some(Data::new("dc.w", "$", "")),
    long: Some(Data::new("dc.l", "$", "")),
    code_words: true,
    max_image: None,
    encode,
};

fn encode(row: &ListingRow<'_>) -> Option<Cow<'static, str>> {
    let op = m68k::word(row, 0)?;
    // Lines 8, 9, B, C and D with an immediate source and a Dn destination.
    let immediate_form =
        matches!(op >> 12, 8 | 9 | 0xb..=0xd) && op & 0x013f == 0x003c && op & 0x00c0 != 0x00c0;
    let last_bit = if op & 0x38 == 0 { 31 } else { 7 };
    let wrapped_bit = op >> 8 == 8 && m68k::word(row, 1).is_some_and(|bit| bit > last_bit);
    (m68k::is_complete(row) && !immediate_form && !wrapped_bit)
        .then(|| Cow::Owned(displacements(&m68k::sign_extended(&row.instruction))))
}

/// `(4,A0)` becomes `4(A0)` and `(-2,A0,D1.W)` becomes `-2(A0,D1.W)`.
fn displacements(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('(') {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let inner = &tail[1..];
        let digits = inner
            .bytes()
            .take_while(|byte| matches!(byte, b'-' | b'0'..=b'9'))
            .count();
        out.push_str(&inner[..digits]);
        out.push('(');
        // A displacement is always followed by a comma.
        rest = &inner[digits + usize::from(digits != 0)..];
    }
    out.push_str(rest);
    out
}
