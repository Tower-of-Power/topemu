// SPDX-License-Identifier: MPL-2.0
//! Export the physical cartridge payload as MADS or ca65 source.
//!
//! The mounted mapper determines the logical origin of each physical span.
//! Fixed mirrors share coverage and use the highest contiguous alias where
//! possible. The listing emits each payload byte once, in file order. A CART
//! container header is outside the CDL and is not included.
//!
//! Only an opcode followed by its marked operands becomes an instruction.
//! Overlapping starts, truncated instructions, and instructions crossing a
//! span boundary stay as bytes. Undocumented encodings and BRK retain their
//! bytes and decoded text. Both dialects use the NMOS decoder in
//! `crate::mos6502`.
//!
//! Assembler references:
//! - MADS, OPT, ORG and DTA: <https://mads.atari8.info/mads_eng.html>.
//! - ca65, .ORG and .SEGMENT: <https://cc65.github.io/doc/ca65.html>.
//! - ld65, MEMORY and SEGMENTS: <https://cc65.github.io/doc/ld65.html>.

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use core::fmt::Write as _;
use top_core::cartridge::{
    a8,
    a5200::{Cartridge, Introspect, Scheme},
};
use top_host_api::CdlFlags;

use super::A5200Symbols;
use crate::mos6502::{self, Mode, Row};

/// Assembler accepted by the cartridge export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dialect {
    Ca65,
    Mads,
}

macro_rules! line {
    ($out:expr, $($arg:tt)*) => {
        writeln!($out, $($arg)*).expect("writing to a string cannot fail")
    };
}

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    len: usize,
    origin: u16,
    bank: u16,
    switched: bool,
}

impl Span {
    fn offset(self, address: u16) -> Option<usize> {
        let local = usize::from(address.checked_sub(self.origin)?);
        (local < self.len).then_some(self.start + local)
    }
}

fn spans(scheme: Scheme) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut add = |len, origin, bank, switched| {
        let start = spans.last().map_or(0, |span: &Span| span.start + span.len);
        spans.push(Span {
            start,
            len,
            origin,
            bank,
            switched,
        });
    };
    match scheme {
        Scheme::Linear16TwoChip => {
            add(0x2000, 0x6000, 0, false);
            add(0x2000, 0xa000, 0, false);
        }
        Scheme::BountyBob | Scheme::BountyBobFixedFirst => {
            if scheme == Scheme::BountyBobFixedFirst {
                add(0x2000, 0xa000, 0, false);
            }
            for origin in [0x4000, 0x5000] {
                for bank in 0..4 {
                    add(0x1000, origin, bank, true);
                }
            }
            if scheme == Scheme::BountyBob {
                add(0x2000, 0xa000, 0, false);
            }
        }
        Scheme::Linear4 => add(0x1000, 0xb000, 0, false),
        Scheme::Linear8 => add(0x2000, 0xa000, 0, false),
        Scheme::Linear16OneChip => add(0x4000, 0x8000, 0, false),
        Scheme::Linear32 => add(0x8000, 0x4000, 0, false),
        Scheme::SuperCart64
        | Scheme::SuperCart128
        | Scheme::SuperCart256
        | Scheme::SuperCart512 => {
            for bank in 0..u16::try_from(scheme.payload_len() / 0x8000).unwrap_or_default() {
                add(0x8000, 0x4000, bank, true);
            }
        }
    }
    spans
}

fn labels(
    cart: &Cartridge,
    spans: &[Span],
    symbols: &A5200Symbols,
) -> BTreeMap<usize, Vec<String>> {
    let mut labels: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for symbol in symbols.entries() {
        let place = symbol.place;
        let offset = if let Some(image) = place.image {
            usize::try_from(image)
                .ok()
                .filter(|&offset| offset < cart.rom().len())
        } else {
            cart.window(place.address).and_then(|window| {
                if window.banks == 1 {
                    Some(window.offset)
                } else {
                    spans
                        .iter()
                        .filter(|span| span.switched && span.bank == place.bank)
                        .find_map(|span| span.offset(place.address))
                }
            })
        };
        if let Some(offset) = offset {
            let at = labels.entry(offset).or_default();
            let name: String = symbol
                .name
                .chars()
                .take(40)
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                .collect();
            // The prefix also avoids reserved assembler names. Use a distinct
            // suffix for aliases and names that sanitize to the same spelling.
            at.push(format!("sym_{offset:06X}_{}_{name}", at.len()));
        }
    }
    labels
}

/// Render the original cartridge payload using one coverage entry per byte.
///
/// The ca65 listing embeds an ld65 configuration in comment lines prefixed
/// with `; ld65 | `. The MADS listing disables executable headers.
///
/// # Errors
/// Returns an error when the coverage length differs from the payload length.
pub fn export_source(
    cart: &Cartridge,
    flags: &[CdlFlags],
    symbols: &A5200Symbols,
    dialect: Dialect,
) -> Result<String, &'static str> {
    let image = cart.rom();
    if image.len() != flags.len() {
        return Err("coverage length does not match the cartridge payload");
    }
    let spans = spans(cart.scheme());
    let labels = labels(cart, &spans, symbols);
    Ok(render(
        "; Atari 5200 cartridge payload exported by TopEmu.\n",
        image,
        flags,
        spans,
        &labels,
        dialect,
    ))
}

/// Render a mounted Atari XEGS cartridge image, in CPU byte order.
///
/// # Errors
/// Returns an error when the image or coverage length differs from the scheme's geometry.
pub fn export_a8_source(
    scheme: a8::Scheme,
    image: &[u8],
    flags: &[CdlFlags],
    dialect: Dialect,
) -> Result<String, &'static str> {
    let geometry = scheme.geometry();
    if image.len() != geometry.bytes || flags.len() != image.len() {
        return Err("image or coverage length does not match the cartridge geometry");
    }
    let spans = (0..geometry.banks)
        .map(|bank| {
            Some(Span {
                start: bank * geometry.bank_bytes,
                len: geometry.bank_bytes,
                origin: scheme.rom_bank_origin(bank)?,
                bank: u16::try_from(bank).ok()?,
                switched: geometry.banks > 1,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("cartridge bank has no CPU origin")?;
    Ok(render(
        "; Atari XEGS cartridge payload exported by TopEmu (CPU byte order).\n",
        image,
        flags,
        spans,
        &BTreeMap::new(),
        dialect,
    ))
}

fn render(
    heading: &str,
    image: &[u8],
    flags: &[CdlFlags],
    spans: Vec<Span>,
    labels: &BTreeMap<usize, Vec<String>>,
    dialect: Dialect,
) -> String {
    let mut out = String::from(heading);
    match dialect {
        Dialect::Ca65 => linker_config(&mut out, &spans),
        Dialect::Mads => out.push_str("        opt h-f-\n"),
    }
    for (index, span) in spans.into_iter().enumerate() {
        line!(
            out,
            "\n; Payload ${:06X}, bank ${:02X}, CPU ${:04X}",
            span.start,
            span.bank,
            span.origin
        );
        match dialect {
            Dialect::Ca65 => {
                line!(out, "        .segment \"ROM{index}\"");
                line!(out, "        .org ${:04X}", span.origin);
            }
            Dialect::Mads => line!(out, "        org ${:04X}", span.origin),
        }
        render_span(&mut out, span, image, flags, labels, dialect);
    }
    out
}

fn linker_config(out: &mut String, spans: &[Span]) {
    out.push_str("; Extract the ld65 configuration from the lines below.\n; ld65 | MEMORY {\n");
    for (index, span) in spans.iter().enumerate() {
        line!(
            out,
            "; ld65 |     ROM{index}: start = ${:04X}, size = ${:04X}, file = %O;",
            span.origin,
            span.len
        );
    }
    out.push_str("; ld65 | }\n; ld65 | SEGMENTS {\n");
    for index in 0..spans.len() {
        line!(
            out,
            "; ld65 |     ROM{index}: load = ROM{index}, type = ro;"
        );
    }
    out.push_str("; ld65 | }\n");
}

fn render_span(
    out: &mut String,
    span: Span,
    image: &[u8],
    flags: &[CdlFlags],
    labels: &BTreeMap<usize, Vec<String>>,
    dialect: Dialect,
) {
    let end = span.start + span.len;
    let mut at = span.start;
    while at < end {
        if let Some(names) = labels.get(&at) {
            for name in names {
                match dialect {
                    Dialect::Ca65 => line!(out, "{name}:"),
                    Dialect::Mads => line!(out, "{name}"),
                }
            }
        }
        let limit = labels
            .range(at + 1..end)
            .next()
            .map_or(end, |(&next, _)| next);
        if flags[at].contains(CdlFlags::CODE)
            && let Ok(local) = u16::try_from(at - span.start)
            && let Some(row) = mos6502::decode(span.origin + local, &image[at..limit])
            && flags[at + 1..at + row.bytes.len()]
                .iter()
                .all(|flag| flag.contains(CdlFlags::OPERAND) && !flag.contains(CdlFlags::CODE))
        {
            instruction(out, &row, span, labels, dialect);
            at += row.bytes.len();
        } else {
            let mut next = at + 1;
            while next < limit.min(at + 8)
                && !flags[next].contains(CdlFlags::CODE)
                && (flags[next] == CdlFlags::NONE) == (flags[at] == CdlFlags::NONE)
            {
                next += 1;
            }
            let comment = if flags[at] == CdlFlags::NONE {
                "unexplored"
            } else {
                ""
            };
            bytes(out, &image[at..next], comment, dialect);
            at = next;
        }
    }
}

fn instruction(
    out: &mut String,
    row: &Row<'_>,
    span: Span,
    labels: &BTreeMap<usize, Vec<String>>,
    dialect: Dialect,
) {
    // Mnemonics with an absolute operand in page zero can be shortened by
    // either assembler. Keep the original encoding in this ambiguous case.
    let small_absolute =
        matches!(row.mode, Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY) && row.bytes[2] == 0;
    if !row.documented || row.mnemonic == "BRK" || small_absolute {
        bytes(out, row.bytes, &row.text, dialect);
    } else if let Some(name) = row
        .target
        .and_then(|target| span.offset(target))
        .and_then(|offset| labels.get(&offset))
        .and_then(|names| names.first())
    {
        line!(out, "        {} {name}", row.mnemonic);
    } else if row.mode == Mode::Accumulator && dialect == Dialect::Mads {
        line!(out, "        {} @", row.mnemonic);
    } else {
        line!(out, "        {}", row.text);
    }
}

fn bytes(out: &mut String, bytes: &[u8], comment: &str, dialect: Dialect) {
    out.push_str(match dialect {
        Dialect::Ca65 => "        .byte ",
        Dialect::Mads => "        dta ",
    });
    for (index, byte) in bytes.iter().enumerate() {
        if index != 0 {
            out.push_str(", ");
        }
        write!(out, "${byte:02X}").expect("writing to a string cannot fail");
    }
    if comment.is_empty() {
        out.push('\n');
    } else {
        line!(out, " ; {comment}");
    }
}
