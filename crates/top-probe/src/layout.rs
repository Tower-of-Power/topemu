// SPDX-License-Identifier: MPL-2.0
//! Immutable, deterministic source layout and placement manifest (`RE-CORE-15`).
//!
//! This module partitions a frozen physical store image `[0, byte_len)` into
//! contiguous, non-overlapping, gapless spans covering every byte: code blocks,
//! typed and untyped data spans, unreached raw fallback runs, and alignment or
//! filler padding. Each span is anchored to exact physical byte offsets, an
//! explicit provenance tag (`observed`, `inferred`, `user`, or `unknown` per
//! ADR-0085), optional scoped labels and comments, and SHA-256 / IEEE CRC-32
//! verification digests.
//!
//! Downstream reassembly profiles (such as `vasm` in `RE-CORE-16` and `asl` in
//! `RE-MD-29`) consume [`SourceLayout`] and its canonical `topemu.layout/1`
//! manifest to emit source and verify 1:1 byte-exact placement via
//! [`SourceLayout::verify_image`].
//!
//! Construction is strict: [`SourceLayout::new`] rejects empty or inverted
//! spans, out-of-bounds spans, overlaps, gaps, mismatched image lengths,
//! incompatible data-type hints, invalid alignments, and invalid or
//! out-of-range annotations instead of silently patching them. Callers with
//! sparse coverage may explicitly request fallback filling via
//! [`SourceLayout::build_with_fallback`], which validates all supplied spans
//! strictly and fills only uncovered byte intervals as
//! [`SpanKind::RawFallback`] with [`Provenance::Unknown`].
//!
//! **Wide integers.** Following ADR-0085 §4, byte offsets, lengths, store
//! generation numbers, span indices, logical addresses, and totals serialize in
//! `topemu.layout/1` as canonical unsigned decimal strings.
//!
//! **Determinism.** No wall-clock time, randomness, hash-map iteration, or
//! floating-point arithmetic is used. Identical inputs always yield
//! byte-for-byte identical manifests.

use alloc::{collections::BTreeSet, format, string::String, vec::Vec};
use core::fmt::{self, Write};
use sha2::{Digest, Sha256};
use top_host_api::evidence::{ProducerId, StoreId};

use crate::symbols::Provenance;

/// Canonical manifest schema identifier for immutable source layouts.
pub const SCHEMA: &str = "topemu.layout/1";

/// Maximum number of spans admitted in a single layout manifest.
pub const MAX_SPANS: usize = 65_536;
/// Maximum number of labels attached to a single span.
pub const MAX_LABELS_PER_SPAN: usize = 256;
/// Maximum number of labels across all spans in a single layout.
pub const MAX_TOTAL_LABELS: usize = 65_536;
/// Maximum number of comments attached to a single span.
pub const MAX_COMMENTS_PER_SPAN: usize = 64;
/// Maximum UTF-8 byte length of a store name (matches ADR-0084).
pub const MAX_STORE_NAME_BYTES: usize = 64;
/// Maximum UTF-8 byte length of an attached label name.
pub const MAX_LABEL_NAME_BYTES: usize = 1024;
/// Maximum UTF-8 byte length of an attached label origin.
pub const MAX_ORIGIN_BYTES: usize = 256;
/// Maximum UTF-8 byte length of an attached comment.
pub const MAX_COMMENT_BYTES: usize = 4096;
/// Maximum physical store image size accepted by a layout manifest (64 MiB).
pub const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum serialized manifest byte length (64 MiB).
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

/// IEEE 802.3 CRC-32 lookup table (reflected polynomial `0xedb8_8320`).
#[allow(clippy::cast_lossless)]
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i: u8 = 0;
    loop {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i as usize] = crc;
        if i == u8::MAX {
            break;
        }
        i += 1;
    }
    table
};

/// Compute the standard IEEE 802.3 CRC-32 checksum of `bytes`.
///
/// The check value for `b"123456789"` is `0xcbf4_3926`.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        let index = usize::from(crc.to_le_bytes()[0] ^ byte);
        crc = (crc >> 8) ^ CRC32_TABLE[index];
    }
    !crc
}

/// Format a SHA-256 digest as 64 lowercase hexadecimal ASCII characters.
#[must_use]
pub fn sha256_hex(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Format a CRC-32 checksum as 8 lowercase hexadecimal ASCII characters.
#[must_use]
pub fn crc32_hex(crc: u32) -> String {
    format!("{crc:08x}")
}

/// Canonical ADR-0085 wire name for a [`Provenance`] tag.
#[must_use]
pub const fn provenance_name(provenance: Provenance) -> &'static str {
    match provenance {
        Provenance::Observed => "observed",
        Provenance::Inferred => "inferred",
        Provenance::User => "user",
        Provenance::Unknown => "unknown",
    }
}

/// Content verification digests for a byte sequence (SHA-256 and IEEE CRC-32).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Digests {
    pub sha256: [u8; 32],
    pub crc32: u32,
}

impl Digests {
    /// Compute both SHA-256 and IEEE CRC-32 over `bytes`.
    #[must_use]
    pub fn compute(bytes: &[u8]) -> Self {
        Self {
            sha256: Sha256::digest(bytes).into(),
            crc32: crc32(bytes),
        }
    }
}

/// Identity of the frozen physical store occurrence covered by a layout.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StoreIdentity {
    pub store: StoreId,
    pub name: String,
    pub generation: u64,
    pub byte_len: u64,
}

/// Classification of a contiguous physical byte run in a source layout.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SpanKind {
    /// Executed or statically decoded instruction bytes.
    Code,
    /// Structurally typed data bytes (words, longs, pointers, strings, etc.).
    TypedData,
    /// Untyped data bytes observed or inferred as data without a finer type.
    Data,
    /// Unreached bytes emitted as raw fallback data.
    RawFallback,
    /// Alignment or filler padding bytes.
    Padding,
}

impl SpanKind {
    /// Canonical wire name for this span kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::TypedData => "typed_data",
            Self::Data => "data",
            Self::RawFallback => "raw_fallback",
            Self::Padding => "padding",
        }
    }
}

/// Optional structural type hint attached to a [`SpanKind::TypedData`] span.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DataType {
    Byte,
    Word,
    Long,
    Pointer,
    String,
    Struct,
}

impl DataType {
    /// Canonical wire name for this data type hint.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Byte => "byte",
            Self::Word => "word",
            Self::Long => "long",
            Self::Pointer => "pointer",
            Self::String => "string",
            Self::Struct => "struct",
        }
    }
}

/// A scoped label anchored at a physical byte offset within a span.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AttachedLabel {
    /// Physical byte offset relative to the store start (`start <= offset < end`).
    pub offset: u64,
    pub name: String,
    pub provenance: Provenance,
    pub producer: Option<ProducerId>,
    pub logical_address: Option<u64>,
    pub origin: Option<String>,
}

/// A comment anchored at a physical byte offset within a span.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AttachedComment {
    /// Physical byte offset relative to the store start (`start <= offset < end`).
    pub offset: u64,
    pub text: String,
    pub provenance: Provenance,
}

/// Unvalidated specification of one physical span in a target store image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpanSpec {
    pub start: u64,
    pub end: u64,
    pub kind: SpanKind,
    pub data_type: Option<DataType>,
    pub provenance: Provenance,
    pub producer: Option<ProducerId>,
    pub logical_start: Option<u64>,
    pub align: Option<u32>,
    pub labels: Vec<AttachedLabel>,
    pub comments: Vec<AttachedComment>,
}

impl SpanSpec {
    /// Construct an unannotated span specification with the given bounds, kind, and provenance.
    #[must_use]
    pub fn new(start: u64, end: u64, kind: SpanKind, provenance: Provenance) -> Self {
        Self {
            start,
            end,
            kind,
            data_type: None,
            provenance,
            producer: None,
            logical_start: None,
            align: None,
            labels: Vec::new(),
            comments: Vec::new(),
        }
    }
}

/// Validated, immutable span anchored to exact physical offsets and digests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedSpan {
    index: usize,
    start: u64,
    end: u64,
    kind: SpanKind,
    data_type: Option<DataType>,
    provenance: Provenance,
    producer: Option<ProducerId>,
    logical_start: Option<u64>,
    align: Option<u32>,
    digests: Digests,
    labels: Vec<AttachedLabel>,
    comments: Vec<AttachedComment>,
}

impl PlacedSpan {
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    #[must_use]
    pub const fn start(&self) -> u64 {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> u64 {
        self.end
    }

    #[must_use]
    pub const fn len(&self) -> u64 {
        self.end - self.start
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    #[must_use]
    pub const fn kind(&self) -> SpanKind {
        self.kind
    }

    #[must_use]
    pub const fn data_type(&self) -> Option<DataType> {
        self.data_type
    }

    #[must_use]
    pub const fn provenance(&self) -> Provenance {
        self.provenance
    }

    #[must_use]
    pub const fn producer(&self) -> Option<ProducerId> {
        self.producer
    }

    #[must_use]
    pub const fn logical_start(&self) -> Option<u64> {
        self.logical_start
    }

    #[must_use]
    pub const fn align(&self) -> Option<u32> {
        self.align
    }

    #[must_use]
    pub const fn digests(&self) -> Digests {
        self.digests
    }

    #[must_use]
    pub fn labels(&self) -> &[AttachedLabel] {
        &self.labels
    }

    #[must_use]
    pub fn comments(&self) -> &[AttachedComment] {
        &self.comments
    }

    /// Render this span's canonical JSON object string.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        write_span_json(&mut out, self);
        out
    }
}

/// Deterministic byte, span, and annotation totals for a [`SourceLayout`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlacementTotals {
    pub span_count: u64,
    pub total_bytes: u64,
    pub code_bytes: u64,
    pub typed_data_bytes: u64,
    pub data_bytes: u64,
    pub raw_fallback_bytes: u64,
    pub padding_bytes: u64,
    pub observed_bytes: u64,
    pub inferred_bytes: u64,
    pub user_bytes: u64,
    pub unknown_bytes: u64,
    pub label_count: u64,
    pub comment_count: u64,
}

/// Validation error returned when constructing or verifying a [`SourceLayout`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LayoutError {
    InvalidIdentity(&'static str),
    TooManySpans {
        count: usize,
        max: usize,
    },
    EmptyOrInvertedSpan {
        start: u64,
        end: u64,
    },
    OutOfBounds {
        start: u64,
        end: u64,
        image_len: u64,
    },
    OverlappingSpans {
        prev_start: u64,
        prev_end: u64,
        next_start: u64,
        next_end: u64,
    },
    Gap {
        start: u64,
        end: u64,
    },
    InvalidAlignment {
        start: u64,
        align: u32,
    },
    InvalidDataType {
        start: u64,
        end: u64,
    },
    InvalidLabel {
        offset: u64,
        reason: &'static str,
    },
    InvalidComment {
        offset: u64,
        reason: &'static str,
    },
    TooManyAnnotations {
        reason: &'static str,
    },
    VerificationFailed(&'static str),
    BudgetExceeded,
    /// The unit does not fit the address space of the assembler's target.
    TargetOverflow {
        dialect: &'static str,
        len: u64,
        max: u64,
    },
}

impl fmt::Display for LayoutError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentity(reason) => write!(out, "invalid layout identity: {reason}"),
            Self::TooManySpans { count, max } => {
                write!(out, "layout has {count} spans, exceeding maximum {max}")
            }
            Self::EmptyOrInvertedSpan { start, end } => {
                write!(out, "empty or inverted span [{start}, {end})")
            }
            Self::OutOfBounds {
                start,
                end,
                image_len,
            } => write!(
                out,
                "span [{start}, {end}) exceeds image length {image_len}"
            ),
            Self::OverlappingSpans {
                prev_start,
                prev_end,
                next_start,
                next_end,
            } => write!(
                out,
                "spans [{prev_start}, {prev_end}) and [{next_start}, {next_end}) overlap"
            ),
            Self::Gap { start, end } => {
                write!(out, "uncovered gap [{start}, {end}) in layout partition")
            }
            Self::InvalidAlignment { start, align } => {
                write!(out, "span at {start} violates alignment {align}")
            }
            Self::InvalidDataType { start, end } => {
                write!(
                    out,
                    "span [{start}, {end}) carries a data type hint without kind typed_data"
                )
            }
            Self::InvalidLabel { offset, reason } => {
                write!(out, "invalid label at offset {offset}: {reason}")
            }
            Self::InvalidComment { offset, reason } => {
                write!(out, "invalid comment at offset {offset}: {reason}")
            }
            Self::TooManyAnnotations { reason } => {
                write!(out, "too many layout annotations: {reason}")
            }
            Self::VerificationFailed(reason) => {
                write!(out, "layout byte verification failed: {reason}")
            }
            Self::BudgetExceeded => out.write_str("layout manifest exceeds byte budget"),
            Self::TargetOverflow { dialect, len, max } => {
                write!(out, "{dialect} units hold at most {max} bytes, not {len}")
            }
        }
    }
}

impl core::error::Error for LayoutError {}

/// Immutable, gapless, digest-verified partition of a frozen physical store image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceLayout {
    identity: StoreIdentity,
    digests: Digests,
    totals: PlacementTotals,
    spans: Vec<PlacedSpan>,
}

impl SourceLayout {
    /// Strictly validate and freeze an explicit gapless partition of `image`.
    ///
    /// Spans may be supplied in any order; they are sorted ascending by
    /// `(start, end)`. Every byte in `[0, image.len())` must be covered by
    /// exactly one span.
    ///
    /// # Errors
    /// Returns [`LayoutError`] if the store identity or image length is
    /// invalid, if any span is empty, inverted, out of bounds, overlapping, or
    /// leaves a gap, or if any alignment, data-type, label, or comment check
    /// fails.
    pub fn new(
        identity: StoreIdentity,
        image: &[u8],
        mut spans: Vec<SpanSpec>,
    ) -> Result<Self, LayoutError> {
        validate_identity(&identity, image)?;
        if spans.len() > MAX_SPANS {
            return Err(LayoutError::TooManySpans {
                count: spans.len(),
                max: MAX_SPANS,
            });
        }
        spans.sort_by_key(|span| (span.start, span.end));
        check_partition(identity.byte_len, &spans)?;
        let placed = place_spans(image, spans)?;
        let totals = compute_totals(&placed);
        Ok(Self {
            identity,
            digests: Digests::compute(image),
            totals,
            spans: placed,
        })
    }

    /// Validate supplied non-overlapping spans and explicitly fill uncovered
    /// byte runs with [`SpanKind::RawFallback`] and [`Provenance::Unknown`].
    ///
    /// Overlaps, out-of-bounds spans, empty or inverted spans, mismatched image
    /// lengths, and invalid annotations are still rejected strictly.
    ///
    /// # Errors
    /// Returns [`LayoutError`] if validation fails or if the resulting span
    /// count exceeds [`MAX_SPANS`].
    pub fn build_with_fallback(
        identity: StoreIdentity,
        image: &[u8],
        mut spans: Vec<SpanSpec>,
    ) -> Result<Self, LayoutError> {
        validate_identity(&identity, image)?;
        spans.sort_by_key(|span| (span.start, span.end));
        let filled = fill_gaps(identity.byte_len, spans)?;
        Self::new(identity, image, filled)
    }

    #[must_use]
    pub const fn identity(&self) -> &StoreIdentity {
        &self.identity
    }

    #[must_use]
    pub const fn digests(&self) -> Digests {
        self.digests
    }

    #[must_use]
    pub const fn totals(&self) -> PlacementTotals {
        self.totals
    }

    #[must_use]
    pub fn spans(&self) -> &[PlacedSpan] {
        &self.spans
    }

    /// Locate the unique span covering physical byte `offset`.
    #[must_use]
    pub fn find_span(&self, offset: u64) -> Option<&PlacedSpan> {
        if offset >= self.identity.byte_len {
            return None;
        }
        let idx = self
            .spans
            .partition_point(|span| span.start <= offset)
            .checked_sub(1)?;
        self.spans.get(idx)
    }

    /// Verify that `bytes` matches this layout's length, whole-image digests,
    /// and every individual span digest.
    ///
    /// # Errors
    /// Returns [`LayoutError::VerificationFailed`] on any length or digest
    /// mismatch.
    pub fn verify_image(&self, bytes: &[u8]) -> Result<(), LayoutError> {
        let len = u64::try_from(bytes.len())
            .map_err(|_| LayoutError::VerificationFailed("image length exceeds u64"))?;
        if len != self.identity.byte_len {
            return Err(LayoutError::VerificationFailed("image length mismatch"));
        }
        let whole = Digests::compute(bytes);
        if whole.crc32 != self.digests.crc32 {
            return Err(LayoutError::VerificationFailed("image CRC-32 mismatch"));
        }
        if whole.sha256 != self.digests.sha256 {
            return Err(LayoutError::VerificationFailed("image SHA-256 mismatch"));
        }
        for span in &self.spans {
            let slice = span_slice(bytes, span.start, span.end)?;
            let actual = Digests::compute(slice);
            if actual.crc32 != span.digests.crc32 || actual.sha256 != span.digests.sha256 {
                return Err(LayoutError::VerificationFailed("span digest mismatch"));
            }
        }
        Ok(())
    }

    /// Render the canonical, deterministic `topemu.layout/1` placement manifest.
    ///
    /// # Errors
    /// Returns [`LayoutError::BudgetExceeded`] if the manifest would exceed
    /// [`MAX_MANIFEST_BYTES`].
    pub fn manifest_json(&self) -> Result<String, LayoutError> {
        let mut out = String::new();
        out.push('{');
        let _ = write!(out, "\"schema\":{},", Quoted(SCHEMA));
        write_store_header(&mut out, &self.identity, self.digests, self.totals);
        out.push_str(",\"spans\":[");
        for (idx, span) in self.spans.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            write_span_json(&mut out, span);
            if out.len() > MAX_MANIFEST_BYTES {
                return Err(LayoutError::BudgetExceeded);
            }
        }
        out.push_str("]}");
        if out.len() > MAX_MANIFEST_BYTES {
            return Err(LayoutError::BudgetExceeded);
        }
        Ok(out)
    }
}

fn validate_identity(identity: &StoreIdentity, image: &[u8]) -> Result<(), LayoutError> {
    if identity.name.is_empty()
        || identity.name.len() > MAX_STORE_NAME_BYTES
        || identity.name.chars().any(char::is_control)
    {
        return Err(LayoutError::InvalidIdentity(
            "store name must be 1..=64 non-control UTF-8 bytes",
        ));
    }
    if identity.byte_len == 0 {
        return Err(LayoutError::InvalidIdentity(
            "image length must be positive",
        ));
    }
    if identity.byte_len > MAX_IMAGE_BYTES {
        return Err(LayoutError::InvalidIdentity(
            "image length exceeds 64 MiB limit",
        ));
    }
    let actual_len = u64::try_from(image.len())
        .map_err(|_| LayoutError::InvalidIdentity("image length exceeds u64"))?;
    if actual_len != identity.byte_len {
        return Err(LayoutError::InvalidIdentity(
            "declared store byte_len does not match image slice length",
        ));
    }
    Ok(())
}

fn check_span_bounds(image_len: u64, span: &SpanSpec) -> Result<(), LayoutError> {
    if span.start >= span.end {
        return Err(LayoutError::EmptyOrInvertedSpan {
            start: span.start,
            end: span.end,
        });
    }
    if span.end > image_len {
        return Err(LayoutError::OutOfBounds {
            start: span.start,
            end: span.end,
            image_len,
        });
    }
    if span.data_type.is_some() && span.kind != SpanKind::TypedData {
        return Err(LayoutError::InvalidDataType {
            start: span.start,
            end: span.end,
        });
    }
    if let Some(align) = span.align
        && (align == 0 || !align.is_power_of_two() || span.start % u64::from(align) != 0)
    {
        return Err(LayoutError::InvalidAlignment {
            start: span.start,
            align,
        });
    }
    Ok(())
}

fn check_partition(image_len: u64, spans: &[SpanSpec]) -> Result<(), LayoutError> {
    let mut cursor = 0u64;
    let mut prev_start = 0u64;
    for span in spans {
        check_span_bounds(image_len, span)?;
        if span.start < cursor {
            return Err(LayoutError::OverlappingSpans {
                prev_start,
                prev_end: cursor,
                next_start: span.start,
                next_end: span.end,
            });
        }
        if span.start > cursor {
            return Err(LayoutError::Gap {
                start: cursor,
                end: span.start,
            });
        }
        prev_start = span.start;
        cursor = span.end;
    }
    if cursor != image_len {
        return Err(LayoutError::Gap {
            start: cursor,
            end: image_len,
        });
    }
    Ok(())
}

fn fill_gaps(image_len: u64, spans: Vec<SpanSpec>) -> Result<Vec<SpanSpec>, LayoutError> {
    let mut filled = Vec::with_capacity(spans.len());
    let mut cursor = 0u64;
    let mut prev_start = 0u64;
    for span in spans {
        check_span_bounds(image_len, &span)?;
        if span.start < cursor {
            return Err(LayoutError::OverlappingSpans {
                prev_start,
                prev_end: cursor,
                next_start: span.start,
                next_end: span.end,
            });
        }
        if span.start > cursor {
            filled.push(SpanSpec::new(
                cursor,
                span.start,
                SpanKind::RawFallback,
                Provenance::Unknown,
            ));
        }
        prev_start = span.start;
        cursor = span.end;
        filled.push(span);
        if filled.len() > MAX_SPANS {
            return Err(LayoutError::TooManySpans {
                count: filled.len(),
                max: MAX_SPANS,
            });
        }
    }
    if cursor < image_len {
        filled.push(SpanSpec::new(
            cursor,
            image_len,
            SpanKind::RawFallback,
            Provenance::Unknown,
        ));
    }
    if filled.len() > MAX_SPANS {
        return Err(LayoutError::TooManySpans {
            count: filled.len(),
            max: MAX_SPANS,
        });
    }
    Ok(filled)
}

fn place_spans(image: &[u8], spans: Vec<SpanSpec>) -> Result<Vec<PlacedSpan>, LayoutError> {
    let mut placed = Vec::with_capacity(spans.len());
    let mut total_labels = 0usize;
    for (index, mut span) in spans.into_iter().enumerate() {
        validate_annotations(&span)?;
        span.labels.sort_by_key(|label| label.offset);
        dedup_preserve_order(&mut span.labels);
        span.comments.sort_by_key(|comment| comment.offset);
        dedup_preserve_order(&mut span.comments);
        total_labels = total_labels.saturating_add(span.labels.len());
        if total_labels > MAX_TOTAL_LABELS {
            return Err(LayoutError::TooManyAnnotations {
                reason: "total labels exceed 65536",
            });
        }
        let slice = span_slice(image, span.start, span.end)?;
        placed.push(PlacedSpan {
            index,
            start: span.start,
            end: span.end,
            kind: span.kind,
            data_type: span.data_type,
            provenance: span.provenance,
            producer: span.producer,
            logical_start: span.logical_start,
            align: span.align,
            digests: Digests::compute(slice),
            labels: span.labels,
            comments: span.comments,
        });
    }
    Ok(placed)
}

fn validate_annotations(span: &SpanSpec) -> Result<(), LayoutError> {
    if span.labels.len() > MAX_LABELS_PER_SPAN {
        return Err(LayoutError::TooManyAnnotations {
            reason: "labels on a single span exceed 256",
        });
    }
    if span.comments.len() > MAX_COMMENTS_PER_SPAN {
        return Err(LayoutError::TooManyAnnotations {
            reason: "comments on a single span exceed 64",
        });
    }
    for label in &span.labels {
        if label.offset < span.start || label.offset >= span.end {
            return Err(LayoutError::InvalidLabel {
                offset: label.offset,
                reason: "label offset outside span",
            });
        }
        if label.name.is_empty()
            || label.name.len() > MAX_LABEL_NAME_BYTES
            || label.name.chars().any(char::is_control)
        {
            return Err(LayoutError::InvalidLabel {
                offset: label.offset,
                reason: "label name must be 1..=1024 non-control UTF-8 bytes",
            });
        }
        if let Some(origin) = &label.origin
            && (origin.is_empty()
                || origin.len() > MAX_ORIGIN_BYTES
                || origin.chars().any(char::is_control))
        {
            return Err(LayoutError::InvalidLabel {
                offset: label.offset,
                reason: "label origin must be 1..=256 non-control UTF-8 bytes",
            });
        }
    }
    for comment in &span.comments {
        if comment.offset < span.start || comment.offset >= span.end {
            return Err(LayoutError::InvalidComment {
                offset: comment.offset,
                reason: "comment offset outside span",
            });
        }
        if comment.text.is_empty()
            || comment.text.len() > MAX_COMMENT_BYTES
            || comment
                .text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            return Err(LayoutError::InvalidComment {
                offset: comment.offset,
                reason: "comment text must be 1..=4096 bytes without invalid control chars",
            });
        }
    }
    Ok(())
}

fn dedup_preserve_order<T: Ord + Clone>(items: &mut Vec<T>) {
    let mut seen = BTreeSet::new();
    items.retain(|item| seen.insert(item.clone()));
}

fn span_slice(bytes: &[u8], start: u64, end: u64) -> Result<&[u8], LayoutError> {
    let start_idx = usize::try_from(start)
        .map_err(|_| LayoutError::VerificationFailed("span start exceeds usize"))?;
    let end_idx = usize::try_from(end)
        .map_err(|_| LayoutError::VerificationFailed("span end exceeds usize"))?;
    bytes
        .get(start_idx..end_idx)
        .ok_or(LayoutError::VerificationFailed("span slice out of bounds"))
}

fn compute_totals(spans: &[PlacedSpan]) -> PlacementTotals {
    let mut totals = PlacementTotals {
        span_count: u64::try_from(spans.len()).unwrap_or(u64::MAX),
        ..PlacementTotals::default()
    };
    for span in spans {
        let len = span.len();
        totals.total_bytes = totals.total_bytes.saturating_add(len);
        match span.kind {
            SpanKind::Code => totals.code_bytes = totals.code_bytes.saturating_add(len),
            SpanKind::TypedData => {
                totals.typed_data_bytes = totals.typed_data_bytes.saturating_add(len);
            }
            SpanKind::Data => totals.data_bytes = totals.data_bytes.saturating_add(len),
            SpanKind::RawFallback => {
                totals.raw_fallback_bytes = totals.raw_fallback_bytes.saturating_add(len);
            }
            SpanKind::Padding => totals.padding_bytes = totals.padding_bytes.saturating_add(len),
        }
        match span.provenance {
            Provenance::Observed => {
                totals.observed_bytes = totals.observed_bytes.saturating_add(len);
            }
            Provenance::Inferred => {
                totals.inferred_bytes = totals.inferred_bytes.saturating_add(len);
            }
            Provenance::User => totals.user_bytes = totals.user_bytes.saturating_add(len),
            Provenance::Unknown => totals.unknown_bytes = totals.unknown_bytes.saturating_add(len),
        }
        totals.label_count = totals
            .label_count
            .saturating_add(u64::try_from(span.labels.len()).unwrap_or(u64::MAX));
        totals.comment_count = totals
            .comment_count
            .saturating_add(u64::try_from(span.comments.len()).unwrap_or(u64::MAX));
    }
    totals
}

struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_char('"')?;
        for ch in self.0.chars() {
            match ch {
                '"' | '\\' => write!(out, "\\{ch}")?,
                '\n' => out.write_str("\\n")?,
                '\r' => out.write_str("\\r")?,
                '\t' => out.write_str("\\t")?,
                ch if ch < ' ' => write!(out, "\\u{:04x}", u32::from(ch))?,
                ch => out.write_char(ch)?,
            }
        }
        out.write_char('"')
    }
}

fn write_digests_json(out: &mut String, digests: Digests) {
    let _ = write!(
        out,
        "{{\"sha256\":\"{}\",\"crc32\":\"{}\"}}",
        sha256_hex(&digests.sha256),
        crc32_hex(digests.crc32)
    );
}

fn write_store_header(
    out: &mut String,
    identity: &StoreIdentity,
    digests: Digests,
    totals: PlacementTotals,
) {
    let _ = write!(
        out,
        "\"store\":{{\"id\":{},\"name\":{},\"generation\":\"{}\",\"byte_len\":\"{}\"}},\"digests\":",
        identity.store.0,
        Quoted(&identity.name),
        identity.generation,
        identity.byte_len
    );
    write_digests_json(out, digests);
    let _ = write!(
        out,
        ",\"totals\":{{\"span_count\":\"{}\",\"total_bytes\":\"{}\",\"code_bytes\":\"{}\",\"typed_data_bytes\":\"{}\",\"data_bytes\":\"{}\",\"raw_fallback_bytes\":\"{}\",\"padding_bytes\":\"{}\",\"observed_bytes\":\"{}\",\"inferred_bytes\":\"{}\",\"user_bytes\":\"{}\",\"unknown_bytes\":\"{}\",\"label_count\":\"{}\",\"comment_count\":\"{}\"}}",
        totals.span_count,
        totals.total_bytes,
        totals.code_bytes,
        totals.typed_data_bytes,
        totals.data_bytes,
        totals.raw_fallback_bytes,
        totals.padding_bytes,
        totals.observed_bytes,
        totals.inferred_bytes,
        totals.user_bytes,
        totals.unknown_bytes,
        totals.label_count,
        totals.comment_count,
    );
}

fn write_span_json(out: &mut String, span: &PlacedSpan) {
    let _ = write!(
        out,
        "{{\"index\":\"{}\",\"start\":\"{}\",\"end\":\"{}\",\"len\":\"{}\",\"kind\":\"{}\",\"provenance\":\"{}\"",
        span.index,
        span.start,
        span.end,
        span.len(),
        span.kind.as_str(),
        provenance_name(span.provenance),
    );
    if let Some(data_type) = span.data_type {
        let _ = write!(out, ",\"data_type\":\"{}\"", data_type.as_str());
    }
    if let Some(producer) = span.producer {
        let _ = write!(out, ",\"producer\":{}", producer.0);
    }
    if let Some(logical_start) = span.logical_start {
        let _ = write!(out, ",\"logical_start\":\"{logical_start}\"");
    }
    if let Some(align) = span.align {
        let _ = write!(out, ",\"align\":{align}");
    }
    out.push_str(",\"digests\":");
    write_digests_json(out, span.digests);
    write_labels_json(out, &span.labels);
    write_comments_json(out, &span.comments);
    out.push('}');
}

impl AttachedLabel {
    /// Append this label in the same JSON representation as the manifest.
    pub fn write_json(&self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"offset\":\"{}\",\"name\":{},\"provenance\":\"{}\"",
            self.offset,
            Quoted(&self.name),
            provenance_name(self.provenance),
        );
        if let Some(producer) = self.producer {
            let _ = write!(out, ",\"producer\":{}", producer.0);
        }
        if let Some(logical_address) = self.logical_address {
            let _ = write!(out, ",\"logical_address\":\"{logical_address}\"");
        }
        if let Some(origin) = &self.origin {
            let _ = write!(out, ",\"origin\":{}", Quoted(origin));
        }
        out.push('}');
    }
}

fn write_labels_json(out: &mut String, labels: &[AttachedLabel]) {
    out.push_str(",\"labels\":[");
    for (idx, label) in labels.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        label.write_json(out);
    }
    out.push(']');
}

fn write_comments_json(out: &mut String, comments: &[AttachedComment]) {
    out.push_str(",\"comments\":[");
    for (idx, comment) in comments.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"offset\":\"{}\",\"text\":{},\"provenance\":\"{}\"}}",
            comment.offset,
            Quoted(&comment.text),
            provenance_name(comment.provenance),
        );
    }
    out.push(']');
}
