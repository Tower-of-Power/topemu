// SPDX-License-Identifier: MPL-2.0
//! GNU `as` profiles (`as` + `objcopy -O binary`). `m68k_elf_as` is the
//! 68000 (RE-MD-31) and `sh_elf_as` the big-endian SH-2 (RE-MD-32).
//!
//! `profile` holds what every target of GNU `as` shares: the `gnu_as` format
//! and the `.byte`, `.word` and `.long` directives with `0x` numbers.
//! `respell` turns Motorola listing text into its notation. A target adds its
//! header, its comment character, its registers and the encodings that it
//! keeps.
//!
//! An instruction is only spelled out when GNU `as` assembles it back to the
//! very same bytes. Everything else stays literal, with the text in a comment.
//! No statement refers to a symbol, so the object has no relocation and needs
//! no linker.
//!
//! ## 68000
//!
//! 1. `.arch 68000` keeps out the instructions and addressing modes of later
//!    processors, with or without `-m68000` on the command line.
//! 2. `|` starts a comment. `;` separates statements, so it never appears
//!    outside a comment.
//! 3. Registers carry their `%` prefix. An absolute address keeps its width
//!    as `:w` or `:l`.
//! 4. GNU `as` turns `OR`, `SUB`, `CMP`, `AND` and `ADD` of an immediate to a
//!    data register into the `ORI`, `SUBI`, `CMPI`, `ANDI` and `ADDI`
//!    encodings, and `MOVE.L` of -128 to 127 to a data register into `MOVEQ`.
//!    Those encodings stay literal.
//! 5. It also relaxes branches, removes zero displacements, clears ignored
//!    bits and rejects an empty MOVEM. See the `m68k` module.
//!
//! Method: every opcode word with 34 extension patterns, and all values of
//! the first and the second extension word for 37 operand shapes, went
//! through `as -m68000` and `objcopy -O binary`. The output was compared
//! with the input.
//!
//! ## SH-2
//!
//! 1. The listing text is GNU syntax already: lower case, `@(disp,rn)`, and
//!    displacements in bytes. Every defined opcode has one spelling and every
//!    spelling one opcode, so nothing needs a rewrite.
//! 2. `.big` stops an assembler that runs without `-big` on a little-endian
//!    default. It writes no bytes.
//! 3. `!` starts a comment and `;` separates statements.
//! 4. `MOV.W` and `MOV.L` from `@(disp,PC)`, `MOVA`, `BT`, `BF`, `BT/S`,
//!    `BF/S`, `BRA` and `BSR` stay literal. Their operand is a distance from
//!    the PC, and the source starts at offset zero, not at the PC. `BRAF` and
//!    `BSRF` add a register and are spelled out.
//! 5. Undefined opcodes stay literal. That includes the opcodes that only
//!    later SH processors define.
//! 6. `.word` and `.long` are errors away from their natural alignment. They
//!    also align the section, and `as` then pads its end: a unit of three
//!    bytes with one `.word` becomes four. `.uaword` and `.ualong` write the
//!    same big-endian values without either effect.
//!
//! Method: the text of all 36,088 defined opcodes without a PC-relative
//! operand went through `as -big -isa=sh2` and `objcopy -O binary` with every
//! warning reported. Each one gave its own opcode back.
//!
//! References:
//! - GNU `as` manual, "M680x0 Dependent Features" (`.arch`, Motorola syntax,
//!   special characters), <https://sourceware.org/binutils/docs/as/>.
//!   Confidence: high, checked with GNU Binutils 2.44 and 2.47.
//! - GNU `as` manual, "Renesas / `SuperH` SH Dependent Features" (options,
//!   syntax, directives), same address. Confidence: high, checked with GNU
//!   Binutils 2.44.
//! - The opcode table and its sources are in `crates/top-sh7604/src/decode.rs`.

use alloc::{borrow::Cow, string::String};

use super::{
    Data, Encode, Syntax,
    m68k::{has_immediate_form, statement, word},
};
use crate::analyze::{Decoded, Isa};

pub(super) const M68K: Syntax = profile(
    "m68k_elf_as",
    Isa::M68k,
    "    .arch 68000\n    .text\n    .org 0\n",
    '|',
    m68k,
);

pub(super) const SH2: Syntax = Syntax {
    word: Some(Data::new(".uaword", "0x", "")),
    long: Some(Data::new(".ualong", "0x", "")),
    ..profile(
        "sh_elf_as",
        Isa::Sh2,
        "    .big\n    .text\n    .org 0\n",
        '!',
        sh2,
    )
};

const fn profile(
    name: &'static str,
    isa: Isa,
    header: &'static str,
    comment: char,
    encode: Encode,
) -> Syntax {
    Syntax {
        name,
        format: "gnu_as",
        isa,
        header,
        comment,
        byte: Data::new(".byte", "0x", ""),
        word: Some(Data::new(".word", "0x", "")),
        long: Some(Data::new(".long", "0x", "")),
        code_words: true,
        max_image: None,
        encode,
    }
}

fn m68k(row: &Decoded<'_>) -> Option<Cow<'static, str>> {
    let text = statement(row)?;
    (!shortened(row.bytes)).then(|| Cow::Owned(respell(&text, m68k_register)))
}

fn sh2(row: &Decoded<'_>) -> Option<Cow<'static, str>> {
    // An undefined opcode reads as a `.word`.
    let exact = !row.relative && !row.instruction.starts_with('.');
    exact.then(|| Cow::Owned(row.instruction.clone()))
}

/// Encodings with an equivalent that GNU `as` prefers.
fn shortened(bytes: &[u8]) -> bool {
    let Some(op) = word(bytes, 0) else {
        return false;
    };
    let quick = op & 0xf1ff == 0x203c
        && match (word(bytes, 1), word(bytes, 2)) {
            (Some(0), Some(low)) => low < 0x80,
            (Some(0xffff), Some(low)) => low >= 0xff80,
            _ => false,
        };
    has_immediate_form(op) || quick
}

fn m68k_register(name: &str) -> bool {
    matches!(name, "SR" | "CCR" | "USP") || matches!(name.as_bytes(), [b'A' | b'D', b'0'..=b'7'])
}

/// `MOVE.W $00A11100.L,D0` becomes `move.w 0x00A11100:l,%d0`.
fn respell(text: &str, register: fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if first == '$' {
            let digits = rest[1..].bytes().take_while(u8::is_ascii_hexdigit).count();
            out.push_str("0x");
            out.push_str(&rest[1..=digits]);
            rest = &rest[1 + digits..];
            // The width of an address. A register keeps its dot.
            if let Some(width) = rest.strip_prefix('.') {
                out.push(':');
                rest = width;
            }
            continue;
        }
        let len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        if len == 0 {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let (name, tail) = rest.split_at(len);
        if register(name) {
            out.push('%');
        }
        out.extend(name.chars().map(|c| c.to_ascii_lowercase()));
        rest = tail;
    }
    out
}
