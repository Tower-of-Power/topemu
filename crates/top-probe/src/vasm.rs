// SPDX-License-Identifier: MPL-2.0
//! Byte-exact assembly source for a frozen physical layout (RE-CORE-16).
//!
//! One renderer serves every assembler. A `Syntax` holds what differs
//! between them: header, comment character, data directives, limits and the
//! check that decides which decoded encodings become instructions. To add an
//! assembler, add a [`Dialect`] with its syntax. Rows, labels, comments,
//! fallbacks and pages need no change.
//!
//! Origin and listing PCs are physical offsets. The display decoder can
//! normalize widths, ignored bits and redundant prefixes, so its text is a
//! comment unless the syntax proves that it assembles to the same bytes. The
//! vasm dialects accept whole encodings of fixed opcodes only. The `asl`
//! submodule holds the profiles of Macro Assembler AS and the `gnu` submodule
//! those of GNU `as`, for the 68000 and the SH-2. The 68000 profiles of both
//! share the rules in `m68k`.
//! Rows cover one instruction or up to 16 data bytes, never cross a span,
//! and carry their placement even when the source needs several lines.

use alloc::{borrow::Cow, string::String};
use core::fmt::Write;
use top_host_api::evidence::{ProducerDescriptor, ProducerKind};

use crate::{
    analyze::{Decoded, Isa},
    layout::{DataType, LayoutError, PlacedSpan, SourceLayout, SpanKind},
};

mod asl;
mod gnu;
mod m68k;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dialect {
    M68kMot,
    Z80Std,
    AslM68k,
    AslZ80,
    GnuM68k,
    GnuSh2,
}

/// One data directive and its notation for a hexadecimal value.
#[derive(Clone, Copy)]
struct Data {
    name: &'static str,
    prefix: &'static str,
    suffix: &'static str,
}

impl Data {
    const fn new(name: &'static str, prefix: &'static str, suffix: &'static str) -> Self {
        Self {
            name,
            prefix,
            suffix,
        }
    }
}

/// Everything the renderer asks of an assembler.
struct Syntax {
    name: &'static str,
    /// Assembler family, also the name of the export format.
    format: &'static str,
    isa: Isa,
    /// Lines before physical byte zero.
    header: &'static str,
    /// Starts a comment that ends with the line.
    comment: char,
    byte: Data,
    /// Big-endian units for aligned typed data.
    word: Option<Data>,
    long: Option<Data>,
    /// `long` is an error at an offset that is not a multiple of four.
    aligned_long: bool,
    /// Write literal code as words where it is aligned.
    code_words: bool,
    /// Longest unit the target address space holds.
    max_image: Option<u64>,
    /// Statement that assembles to exactly the bytes of this row.
    encode: Encode,
}

type Encode = fn(&Decoded<'_>) -> Option<Cow<'static, str>>;

const MOT: Syntax = Syntax {
    name: "vasmm68k_mot",
    format: "vasm",
    isa: Isa::M68k,
    header: "    org 0\n",
    comment: ';',
    byte: Data::new("dc.b", "$", ""),
    word: Some(Data::new("dc.w", "$", "")),
    long: Some(Data::new("dc.l", "$", "")),
    aligned_long: false,
    code_words: false,
    max_image: None,
    encode: |row| {
        Some(Cow::Borrowed(match row.bytes {
            [0x4e, 0x70] => "reset",
            [0x4e, 0x71] => "nop",
            [0x4e, 0x73] => "rte",
            [0x4e, 0x75] => "rts",
            [0x4e, 0x76] => "trapv",
            [0x4e, 0x77] => "rtr",
            _ => return None,
        }))
    },
};

const STD: Syntax = Syntax {
    name: "vasmz80_std",
    format: "vasm",
    isa: Isa::Z80,
    // std syntax has .byte, not oldstyle's built-in db.
    header: "    .org 0\n    .macro db values:vararg\n    .byte \\values\n    .endm\n",
    comment: ';',
    byte: Data::new("db", "0x", ""),
    word: None,
    long: None,
    aligned_long: false,
    code_words: false,
    max_image: None,
    encode: |row| {
        Some(Cow::Borrowed(match row.bytes {
            [0] => "nop",
            [0x76] => "halt",
            [0xc9] => "ret",
            [0xf3] => "di",
            [0xfb] => "ei",
            _ => return None,
        }))
    },
};

impl Dialect {
    pub const ALL: [Self; 6] = [
        Self::M68kMot,
        Self::Z80Std,
        Self::AslM68k,
        Self::AslZ80,
        Self::GnuM68k,
        Self::GnuSh2,
    ];

    const fn syntax(self) -> &'static Syntax {
        match self {
            Self::M68kMot => &MOT,
            Self::Z80Std => &STD,
            Self::AslM68k => &asl::M68K,
            Self::AslZ80 => &asl::Z80,
            Self::GnuM68k => &gnu::M68K,
            Self::GnuSh2 => &gnu::SH2,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        self.syntax().name
    }

    /// Assembler family. The source schema is `topemu.<format>/1`.
    #[must_use]
    pub const fn format(self) -> &'static str {
        self.syntax().format
    }

    #[must_use]
    pub const fn isa(self) -> Isa {
        self.syntax().isa
    }
}

/// Why a row preserves literal bytes instead of emitting a mnemonic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fallback {
    Unclassified,
    UnverifiedEncoding,
    Undecoded,
    InteriorAnnotation,
    OddAddress,
    UnmatchedProducer,
}

impl Fallback {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unclassified => "unclassified",
            Self::UnverifiedEncoding => "unverified_encoding",
            Self::Undecoded => "undecoded",
            Self::InteriorAnnotation => "interior_annotation",
            Self::OddAddress => "odd_address",
            Self::UnmatchedProducer => "unmatched_producer",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub span: usize,
    pub start: u64,
    pub end: u64,
    pub source: String,
    pub fallback: Option<Fallback>,
}

pub struct Source<'a> {
    layout: &'a SourceLayout,
    image: &'a [u8],
    dialect: Dialect,
    producers: Option<&'a [ProducerDescriptor]>,
}

impl<'a> Source<'a> {
    /// Interpret code as the requested ISA. For mixed captures, qualify it
    /// with [`Self::with_producers`] before rendering.
    ///
    /// # Errors
    /// Rejects any mismatch with the manifest and a unit that exceeds the
    /// address space of the assembler's target, before emitting any source.
    pub fn new(
        layout: &'a SourceLayout,
        image: &'a [u8],
        dialect: Dialect,
    ) -> Result<Self, LayoutError> {
        layout.verify_image(image)?;
        let len = layout.identity().byte_len;
        if let Some(max) = dialect.syntax().max_image.filter(|&max| len > max) {
            return Err(LayoutError::TargetOverflow {
                dialect: dialect.name(),
                len,
                max,
            });
        }
        Ok(Self {
            layout,
            image,
            dialect,
            producers: None,
        })
    }

    #[must_use]
    pub const fn layout(&self) -> &SourceLayout {
        self.layout
    }

    #[must_use]
    pub const fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// Keep shared code and code from other or unknown ISAs as literal bytes.
    #[must_use]
    pub fn with_producers(mut self, producers: &'a [ProducerDescriptor]) -> Self {
        self.producers = Some(producers);
        self
    }

    /// Start at zero or resume at a previous row's exclusive physical end.
    /// Concatenating the source from every row gives one assembly file.
    pub fn rows_from(&self, mut offset: u64) -> impl Iterator<Item = Row> + '_ {
        core::iter::from_fn(move || {
            let span = self.layout.find_span(offset)?;
            let row = self.row(span, offset);
            offset = row.end;
            Some(row)
        })
    }

    fn matches_producer(&self, span: &PlacedSpan) -> bool {
        self.producers.is_none_or(|producers| {
            producers.iter().any(|p| {
                Some(p.id) == span.producer() && p.unit.get() == 1
                    && matches!(p.kind, ProducerKind::Cpu { isa } if Isa::from_name(isa) == Some(self.dialect.isa()))
            })
        })
    }

    fn row(&self, span: &PlacedSpan, start: u64) -> Row {
        // Layout validation bounds both indices by the image length (64 MiB).
        let end = span.end().min(start + 16);
        let bytes = &self.image[usize::try_from(start).unwrap()..usize::try_from(end).unwrap()];
        let mut row = Row {
            span: span.index(),
            start,
            end,
            source: String::new(),
            fallback: None,
        };
        let syntax = self.dialect.syntax();
        if start == 0 {
            row.source.push_str(syntax.header);
        }
        let mut comment = None;
        match span.kind() {
            SpanKind::Code if !self.matches_producer(span) => {
                row.fallback = Some(Fallback::UnmatchedProducer);
                comment = Some("unmatched producer".into());
            }
            SpanKind::Code => {
                let isa = self.dialect.isa();
                if let Some(decoded) = isa.decode(u32::try_from(start).unwrap(), bytes) {
                    row.end = start + decoded.bytes.len() as u64;
                    row.fallback = Some(if next_annotation(span, start) < row.end {
                        Fallback::InteriorAnnotation
                    } else if start % isa.alignment() != 0 {
                        Fallback::OddAddress
                    } else if let Some(op) = (syntax.encode)(&decoded) {
                        annotations(&mut row.source, syntax, span, start);
                        let _ = writeln!(row.source, "    {op}");
                        return row;
                    } else {
                        Fallback::UnverifiedEncoding
                    });
                    comment = Some(decoded.instruction);
                } else {
                    // A chain of DD/FD prefixes can exceed the decode window.
                    // Leave the last index prefix and its operands together so
                    // a prefixed opcode never becomes a standalone mnemonic.
                    if isa == Isa::Z80 && end < span.end() {
                        row.end -= 4;
                    }
                    row.fallback = Some(Fallback::Undecoded);
                    comment = Some("undecoded".into());
                }
            }
            SpanKind::RawFallback => row.fallback = Some(Fallback::Unclassified),
            _ => {}
        }
        let mut at = start;
        while at < row.end {
            annotations(&mut row.source, syntax, span, at);
            let stop = next_annotation(span, at).min(row.end);
            let slice = &self.image[usize::try_from(at).unwrap()..usize::try_from(stop).unwrap()];
            directive(&mut row.source, syntax, span, at, slice);
            if let Some(text) = comment.take() {
                let _ = write!(row.source, " {} {text}", syntax.comment);
            }
            row.source.push('\n');
            at = stop;
        }
        row
    }
}

fn next_annotation(span: &PlacedSpan, at: u64) -> u64 {
    let labels = span.labels();
    let comments = span.comments();
    let label = labels.get(labels.partition_point(|l| l.offset <= at));
    let comment = comments.get(comments.partition_point(|c| c.offset <= at));
    label
        .map_or(span.end(), |l| l.offset)
        .min(comment.map_or(span.end(), |c| c.offset))
}

fn annotations(out: &mut String, syntax: &Syntax, span: &PlacedSpan, at: u64) {
    // The address and alias index guarantee case-insensitive uniqueness even
    // after truncation, and the prefix keeps every name out of reserved words.
    let labels = span.labels();
    let first = labels.partition_point(|l| l.offset < at);
    for (i, label) in labels[first..]
        .iter()
        .take_while(|l| l.offset == at)
        .enumerate()
    {
        let _ = write!(out, "L{at:08X}_{i}_");
        for ch in label.name.chars().take(48) {
            out.push(if ch.is_ascii_alphanumeric() { ch } else { '_' });
        }
        out.push_str(":\n");
    }
    for comment in span.comments().iter().filter(|c| c.offset == at) {
        for line in comment.text.split('\n') {
            // Prevent line continuation and block-comment delimiters.
            let text = line.replace(['\\', '/'], "_");
            let _ = writeln!(out, "{} {text}", syntax.comment);
        }
    }
}

fn directive(out: &mut String, syntax: &Syntax, span: &PlacedSpan, at: u64, bytes: &[u8]) {
    let fits = |width: usize| {
        at & 1 == 0 && bytes.len() % width == 0 && (at - span.start()) % width as u64 == 0
    };
    let (unit, width) = match (span.data_type(), syntax.word, syntax.long) {
        (Some(DataType::Long), _, Some(long))
            if fits(4) && (!syntax.aligned_long || at % 4 == 0) =>
        {
            (long, 4)
        }
        (Some(DataType::Word), Some(word), _) if fits(2) => (word, 2),
        (_, Some(word), _) if syntax.code_words && span.kind() == SpanKind::Code && fits(2) => {
            (word, 2)
        }
        _ => (syntax.byte, 1),
    };
    let _ = write!(out, "    {} ", unit.name);
    for (index, chunk) in bytes.chunks_exact(width).enumerate() {
        if index != 0 {
            out.push(',');
        }
        out.push_str(unit.prefix);
        for byte in chunk {
            let _ = write!(out, "{byte:02X}");
        }
        out.push_str(unit.suffix);
    }
}
