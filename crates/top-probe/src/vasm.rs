// SPDX-License-Identifier: MPL-2.0
//! Byte-exact vasm source for a frozen physical layout (RE-CORE-16).
//!
//! Origin and listing PCs are physical offsets. Only whole encodings in
//! `fixed_mnemonic` become instructions. The display decoder can normalize
//! widths, ignored bits and redundant prefixes, so its text is comment-only.
//! Rows cover one instruction or up to 16 data bytes, never cross a span,
//! and carry their placement even when the source needs several lines.

use alloc::string::String;
use core::fmt::Write;
use top_host_api::evidence::{ProducerDescriptor, ProducerKind};

use crate::{
    analyze::Isa,
    layout::{DataType, LayoutError, PlacedSpan, SourceLayout, SpanKind},
    listing,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dialect {
    M68kMot,
    Z80Std,
}

impl Dialect {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::M68kMot => "vasmm68k_mot",
            Self::Z80Std => "vasmz80_std",
        }
    }

    const fn isa(self) -> Isa {
        match self {
            Self::M68kMot => Isa::M68k,
            Self::Z80Std => Isa::Z80,
        }
    }

    const fn header(self) -> &'static str {
        match self {
            Self::M68kMot => "    org 0\n",
            // std syntax has .byte, not oldstyle's built-in db.
            Self::Z80Std => {
                "    .org 0\n    .macro db values:vararg\n    .byte \\values\n    .endm\n"
            }
        }
    }

    fn fixed_mnemonic(self, bytes: &[u8]) -> Option<&'static str> {
        Some(match (self, bytes) {
            (Self::M68kMot, [0x4e, 0x70]) => "reset",
            (Self::M68kMot, [0x4e, 0x71]) | (Self::Z80Std, [0]) => "nop",
            (Self::M68kMot, [0x4e, 0x73]) => "rte",
            (Self::M68kMot, [0x4e, 0x75]) => "rts",
            (Self::M68kMot, [0x4e, 0x76]) => "trapv",
            (Self::M68kMot, [0x4e, 0x77]) => "rtr",
            (Self::Z80Std, [0x76]) => "halt",
            (Self::Z80Std, [0xc9]) => "ret",
            (Self::Z80Std, [0xf3]) => "di",
            (Self::Z80Std, [0xfb]) => "ei",
            _ => return None,
        })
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
    /// Rejects any mismatch with the manifest, before emitting any source.
    pub fn new(
        layout: &'a SourceLayout,
        image: &'a [u8],
        dialect: Dialect,
    ) -> Result<Self, LayoutError> {
        layout.verify_image(image)?;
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
        if start == 0 {
            row.source.push_str(self.dialect.header());
        }
        let mut comment = None;
        match span.kind() {
            SpanKind::Code if !self.matches_producer(span) => {
                row.fallback = Some(Fallback::UnmatchedProducer);
                comment = Some("unmatched producer".into());
            }
            SpanKind::Code => {
                let decoded = self
                    .dialect
                    .isa()
                    .listing_cpu()
                    .and_then(|cpu| listing::decode(cpu, u32::try_from(start).unwrap(), bytes));
                if let Some(decoded) = decoded {
                    row.end = start + decoded.bytes.len() as u64;
                    row.fallback = Some(if next_annotation(span, start) < row.end {
                        Fallback::InteriorAnnotation
                    } else if self.dialect == Dialect::M68kMot && start & 1 != 0 {
                        Fallback::OddAddress
                    } else if let Some(op) = self.dialect.fixed_mnemonic(decoded.bytes) {
                        annotations(&mut row.source, span, start);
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
                    if self.dialect == Dialect::Z80Std && end < span.end() {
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
            annotations(&mut row.source, span, at);
            let stop = next_annotation(span, at).min(row.end);
            let slice = &self.image[usize::try_from(at).unwrap()..usize::try_from(stop).unwrap()];
            directive(&mut row.source, self.dialect, span, at, slice);
            if let Some(text) = comment.take() {
                let _ = write!(row.source, " ; {text}");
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

fn annotations(out: &mut String, span: &PlacedSpan, at: u64) {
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
            let _ = writeln!(out, "; {}", line.replace(['\\', '/'], "_"));
        }
    }
}

fn directive(out: &mut String, dialect: Dialect, span: &PlacedSpan, at: u64, bytes: &[u8]) {
    let (name, prefix, width) = match (dialect, span.data_type()) {
        (Dialect::Z80Std, _) => ("db", "0x", 1),
        (Dialect::M68kMot, Some(DataType::Long))
            if at & 1 == 0 && bytes.len() % 4 == 0 && (at - span.start()) % 4 == 0 =>
        {
            ("dc.l", "$", 4)
        }
        (Dialect::M68kMot, Some(DataType::Word))
            if at & 1 == 0 && bytes.len() % 2 == 0 && (at - span.start()) % 2 == 0 =>
        {
            ("dc.w", "$", 2)
        }
        _ => ("dc.b", "$", 1),
    };
    let _ = write!(out, "    {name} ");
    for (index, chunk) in bytes.chunks_exact(width).enumerate() {
        if index != 0 {
            out.push(',');
        }
        out.push_str(prefix);
        for byte in chunk {
            let _ = write!(out, "{byte:02X}");
        }
    }
}
