// SPDX-License-Identifier: MPL-2.0
//! Projection of one frozen ADR-0085 store image onto a gapless, verified
//! [`SourceLayout`] (`topemu.layout/1`, `RE-CORE-15`).

use std::collections::BTreeMap;

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags,
    evidence::{EvidenceImage, LocationScope, ProducerId, StoreDescriptor},
};
use top_probe::{
    layout::{
        AttachedLabel, MAX_LABELS_PER_SPAN, PlacedSpan, PlacementTotals, SourceLayout, SpanKind,
        SpanSpec, StoreIdentity, crc32_hex, sha256_hex,
    },
    symbols::{Provenance, QualifiedSymbols},
    vasm::{Dialect, Source},
};

use crate::{Result, ToolError, server::Output};

pub(crate) const SCHEMA: &str = top_probe::layout::SCHEMA;
const MAX_INLINE: usize = 256 * 1024;
// Leave half a page for the snapshot, filter, cursor and span metadata.
pub(crate) const MAX_LABEL_JSON: usize = MAX_INLINE / 2;
const EXECUTED: CdlFlags = CdlFlags::CODE.union(CdlFlags::OPERAND);
const DATA: CdlFlags = CdlFlags::DATA_READ.union(CdlFlags::DATA_WRITE);

/// One producer's combined classification of a single physical byte.
#[derive(Clone, Copy)]
pub(crate) struct ByteClaim {
    pub producer: ProducerId,
    pub start: u64,
    /// `(mapping_revision, logical_index, lane)` when event-time mapping exists.
    pub logical: Option<(u64, u64, u8)>,
    pub flags: CdlFlags,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    flags: CdlFlags,
    producer: Option<ProducerId>,
    shared: bool,
    logical: Option<(u64, u64, u8)>,
    logical_conflict: bool,
}

impl Cell {
    fn record(&mut self, claim: ByteClaim) {
        let seen_before = self.producer.is_some() || self.shared;
        self.flags |= claim.flags;
        if !self.shared {
            match self.producer {
                None => self.producer = Some(claim.producer),
                Some(prior) if prior == claim.producer => {}
                Some(_) => {
                    self.producer = None;
                    self.shared = true;
                    self.logical = None;
                    self.logical_conflict = true;
                }
            }
        }
        if !self.logical_conflict {
            match (self.logical, claim.logical) {
                (None, Some(next)) if !seen_before => self.logical = Some(next),
                (Some(prior), Some(next)) if prior == next => {}
                _ => {
                    self.logical = None;
                    self.logical_conflict = true;
                }
            }
        }
    }

    const fn classify(self) -> Option<(SpanKind, Provenance)> {
        if self.flags.intersects(EXECUTED) {
            Some((SpanKind::Code, Provenance::Observed))
        } else if self.flags.intersects(DATA) {
            Some((SpanKind::Data, Provenance::Observed))
        } else {
            None
        }
    }

    const fn logical_start(self) -> Option<u64> {
        match self.logical {
            Some((_, index, 0)) => Some(index),
            _ => None,
        }
    }
}

/// Partition one frozen store image into a validated, gapless [`SourceLayout`].
///
/// Executed bytes become [`SpanKind::Code`] (`observed`), read/written data
/// bytes become [`SpanKind::Data`] (`observed`), and untouched bytes become
/// [`SpanKind::RawFallback`] (`unknown`). Frozen physical labels attach at
/// their exact byte offset with [`Provenance::Unknown`] because `EvidenceCut`
/// does not carry symbol-source provenance.
///
/// # Errors
/// Returns [`ToolError`] if the image length mismatches the store, a claim is
/// out of bounds, or the resulting partition violates any [`SourceLayout`]
/// invariant.
pub(crate) fn build(
    store: &StoreDescriptor,
    image: &EvidenceImage,
    claims: impl IntoIterator<Item = ByteClaim>,
    bindings: Option<(LocationScope, &QualifiedSymbols)>,
) -> Result<SourceLayout> {
    let image_len = u64::try_from(image.bytes.len())
        .map_err(|_| ToolError::new("Frozen image length exceeds u64."))?;
    if store.byte_len != image_len || store.byte_len == 0 {
        return Err(ToolError::new(
            "Store length does not match frozen image bytes.",
        ));
    }

    let cells = collect_cells(store.byte_len, claims.into_iter().map(Ok))?;
    let mut spans = build_spans(store.byte_len, &cells);
    let labels = match bindings {
        Some((window, symbols)) => scoped_labels(&cells, window, symbols),
        None => flat_labels(&image.labels).collect(),
    };
    attach_labels(&mut spans, labels, |at| {
        cells.get(&at).and_then(|cell| cell.logical_start())
    })?;

    let identity = StoreIdentity {
        store: store.id,
        name: store.name.to_owned(),
        generation: image.generation,
        byte_len: store.byte_len,
    };
    SourceLayout::new(identity, &image.bytes, spans).map_err(|error| ToolError(error.to_string()))
}

pub(crate) fn partition(
    byte_len: u64,
    claims: impl IntoIterator<Item = Result<ByteClaim>>,
) -> Result<Vec<SpanSpec>> {
    Ok(build_spans(byte_len, &collect_cells(byte_len, claims)?))
}

fn collect_cells(
    byte_len: u64,
    claims: impl IntoIterator<Item = Result<ByteClaim>>,
) -> Result<BTreeMap<u64, Cell>> {
    let mut cells = BTreeMap::<u64, Cell>::new();
    for claim in claims {
        let claim = claim?;
        if claim.start >= byte_len {
            return Err(ToolError::new("Evidence claim lies outside store image."));
        }
        if !claim.flags.intersects(EXECUTED.union(DATA)) {
            continue;
        }
        cells.entry(claim.start).or_default().record(claim);
    }

    Ok(cells)
}

fn build_spans(byte_len: u64, cells: &BTreeMap<u64, Cell>) -> Vec<SpanSpec> {
    let mut spans: Vec<SpanSpec> = Vec::new();
    let mut cursor = 0u64;
    for (&offset, &cell) in cells {
        let Some((kind, provenance)) = cell.classify() else {
            continue;
        };
        if offset > cursor {
            spans.push(SpanSpec::new(
                cursor,
                offset,
                SpanKind::RawFallback,
                Provenance::Unknown,
            ));
        }
        if let Some(last) = spans.last_mut()
            && last.end == offset
            && last.kind == kind
            && last.provenance == provenance
            && last.producer == cell.producer
        {
            last.end = offset + 1;
        } else {
            let mut spec = SpanSpec::new(offset, offset + 1, kind, provenance);
            spec.producer = cell.producer;
            spec.logical_start = cell.logical_start();
            spans.push(spec);
        }
        cursor = offset + 1;
    }
    if cursor < byte_len {
        spans.push(SpanSpec::new(
            cursor,
            byte_len,
            SpanKind::RawFallback,
            Provenance::Unknown,
        ));
    }
    spans
}

pub(crate) fn flat_labels(labels: &[(u64, String)]) -> impl Iterator<Item = AttachedLabel> {
    labels
        .iter()
        .filter(|(_, name)| !name.chars().any(char::is_control))
        .map(|(offset, name)| AttachedLabel {
            offset: *offset,
            name: name.clone(),
            provenance: Provenance::Unknown,
            producer: None,
            logical_address: None,
            origin: None,
        })
}

// A merged byte with conflicting or missing event-time coordinates cannot
// prove a binding, even if a live CPU currently selects the same storage.
fn scoped_labels(
    cells: &BTreeMap<u64, Cell>,
    window: LocationScope,
    symbols: &QualifiedSymbols,
) -> Vec<AttachedLabel> {
    cells
        .iter()
        .filter_map(|(&offset, cell)| {
            let pc = cell.logical_start()?;
            let location = window.at(pc)?;
            if location.physical_offset() != offset
                || cell.producer != Some(window.plane().producer)
            {
                return None;
            }
            let label = symbols.aliases(location).first()?;
            Some(AttachedLabel {
                offset,
                name: label.name.to_string(),
                provenance: label.provenance,
                producer: cell.producer,
                logical_address: Some(pc),
                origin: Some(label.origin.to_string()),
            })
        })
        .collect()
}

pub(crate) fn attach_labels(
    spans: &mut Vec<SpanSpec>,
    labels: Vec<AttachedLabel>,
    logical_at: impl Fn(u64) -> Option<u64>,
) -> Result<()> {
    // Labels arrive in offset order. Keep all aliases at an offset together
    // so a split never leaves a name outside its half-open span.
    let mut pieces = Vec::with_capacity(spans.len());
    let mut pending = labels.into_iter().peekable();
    let mut encoded = String::new();
    let mut aliases = Vec::new();
    for mut span in spans.drain(..) {
        let mut bytes = 0;
        while let Some(label) = pending.next_if(|item| item.offset < span.end) {
            let offset = label.offset;
            aliases.push(label);
            while let Some(alias) = pending.next_if(|item| item.offset == offset) {
                aliases.push(alias);
            }
            encoded.clear();
            for alias in &aliases {
                alias.write_json(&mut encoded);
                encoded.push(',');
            }
            let cost = encoded.len();
            if aliases.len() > MAX_LABELS_PER_SPAN || cost > MAX_LABEL_JSON {
                return Err(ToolError::new(
                    "Labels at one offset exceed the span budget.",
                ));
            }
            if span.labels.len() + aliases.len() > MAX_LABELS_PER_SPAN
                || bytes + cost > MAX_LABEL_JSON
            {
                let mut next = SpanSpec::new(offset, span.end, span.kind, span.provenance);
                next.data_type = span.data_type;
                next.producer = span.producer;
                next.logical_start = logical_at(offset);
                next.align = span
                    .align
                    .filter(|&align| offset.checked_rem(align.into()) == Some(0));
                span.end = offset;
                pieces.push(span);
                span = next;
                bytes = 0;
            }
            bytes += cost;
            span.labels.append(&mut aliases);
        }
        pieces.push(span);
    }
    if pending.next().is_some() {
        return Err(ToolError::new("Frozen label lies outside layout spans."));
    }
    *spans = pieces;
    Ok(())
}

fn totals_json(totals: PlacementTotals) -> Value {
    json!({
        "span_count": totals.span_count.to_string(),
        "total_bytes": totals.total_bytes.to_string(),
        "code_bytes": totals.code_bytes.to_string(),
        "typed_data_bytes": totals.typed_data_bytes.to_string(),
        "data_bytes": totals.data_bytes.to_string(),
        "raw_fallback_bytes": totals.raw_fallback_bytes.to_string(),
        "padding_bytes": totals.padding_bytes.to_string(),
        "observed_bytes": totals.observed_bytes.to_string(),
        "inferred_bytes": totals.inferred_bytes.to_string(),
        "user_bytes": totals.user_bytes.to_string(),
        "unknown_bytes": totals.unknown_bytes.to_string(),
        "label_count": totals.label_count.to_string(),
        "comment_count": totals.comment_count.to_string(),
    })
}

fn span_json(span: &PlacedSpan) -> Result<Value> {
    serde_json::from_str(&span.to_json_string())
        .map_err(|error| ToolError(format!("Could not encode layout span: {error}")))
}

fn cursor_offset(cursor: &Value) -> Result<u64> {
    cursor["offset"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok().filter(|n| n.to_string() == s))
        .ok_or_else(|| ToolError::new("Stale or incompatible evidence cursor."))
}

fn header(layout: &SourceLayout, snapshot: &Value, effective: &Value) -> Value {
    let identity = layout.identity();
    let digests = layout.digests();
    json!({
        "schema": SCHEMA,
        "snapshot": snapshot,
        "filter": effective,
        "store": {
            "id": identity.store.0,
            "name": identity.name,
            "generation": identity.generation.to_string(),
            "byte_len": identity.byte_len.to_string(),
        },
        "digests": {
            "sha256": sha256_hex(&digests.sha256),
            "crc32": crc32_hex(digests.crc32),
        },
        "totals": totals_json(layout.totals()),
        "page": {
            "offset": "0",
            "total": layout.spans().len().to_string(),
        },
        "losses": [],
    })
}

fn make_cursor(page: &Value, offset: u64) -> Value {
    let mut cursor = json!({
        "snapshot": page["snapshot"]["id"],
        "schema": page["schema"],
        "filter": page["filter"],
        "offset": offset.to_string(),
    });
    if let Some(dialect) = page.get("dialect") {
        cursor["dialect"] = dialect.clone();
    }
    cursor
}

fn resume(page: &mut Value, cursor: Option<&Value>, total: u64) -> Result<u64> {
    let mut offset = 0;
    if let Some(given) = cursor {
        offset = cursor_offset(given)?;
        if *given != make_cursor(page, offset) || offset > total {
            return Err(ToolError::new("Stale or incompatible evidence cursor."));
        }
    }
    page["page"]["offset"] = offset.to_string().into();
    Ok(offset)
}

/// Emit one bounded JSON page of a validated [`SourceLayout`].
///
/// # Errors
/// Returns [`ToolError`] on a stale/incompatible cursor or when the header or
/// single span exceeds the inline response budget.
pub(crate) fn export_page(
    layout: &SourceLayout,
    snapshot: &Value,
    effective: &Value,
    cursor: Option<&Value>,
    limit: usize,
) -> Result<Output> {
    let spans = layout.spans();
    let mut page = header(layout, snapshot, effective);
    let offset = usize::try_from(resume(&mut page, cursor, spans.len() as u64)?)
        .map_err(|_| ToolError::new("Stale or incompatible evidence cursor."))?;
    let mut size = page.to_string().len() + 64;
    if size > MAX_INLINE {
        return Err(ToolError::new("Layout header exceeds the response budget."));
    }
    let mut result = Vec::new();
    for span in spans[offset..].iter().take(limit) {
        let value = span_json(span)?;
        size += value.to_string().len() + 1;
        if size > MAX_INLINE {
            break;
        }
        result.push(value);
    }
    let mut meta = json!({"topemu/totals": page["totals"]});
    let next = offset + result.len();
    if next < spans.len() {
        if result.is_empty() {
            return Err(ToolError::new("Layout span exceeds the response budget."));
        }
        page["page"]["next"] = next.to_string().into();
        meta["topemu/cursor"] = make_cursor(&page, next as u64);
    }
    page["spans"] = Value::Array(result);
    Ok(Output {
        value: page,
        image: None,
        meta: Some(meta),
    })
}

/// Whether the export format is the assembly source of one assembler.
pub(crate) fn is_source(format: Option<&str>) -> bool {
    Dialect::ALL.iter().any(|d| Some(d.format()) == format)
}

/// Whether the export covers one frozen unit, as a manifest or as source.
pub(crate) fn is_unit(format: Option<&str>) -> bool {
    format == Some("layout") || is_source(format)
}

/// Select one profile of the assembler that the export format names.
pub(crate) fn dialect(format: &str, name: Option<&str>) -> Result<Dialect> {
    let profiles = || {
        Dialect::ALL
            .into_iter()
            .filter(move |d| d.format() == format)
    };
    profiles().find(|d| Some(d.name()) == name).ok_or_else(|| {
        let names: Vec<_> = profiles().map(Dialect::name).collect();
        ToolError(format!("{format} requires dialect {}.", names.join(" or ")))
    })
}

pub(crate) fn source_file(source: &Source<'_>) -> Result<Vec<u8>> {
    let mut file = Vec::new();
    for row in source.rows_from(0) {
        if file.len() + row.source.len() > crate::evidence::MAX_FILE {
            return Err(ToolError(format!(
                "{} source exceeds the file budget.",
                source.dialect().format()
            )));
        }
        file.extend_from_slice(row.source.as_bytes());
    }
    Ok(file)
}

pub(crate) fn source_page(
    source: &Source<'_>,
    snapshot: &Value,
    effective: &Value,
    cursor: Option<&Value>,
    limit: usize,
) -> Result<Output> {
    let layout = source.layout();
    let format = source.dialect().format();
    let mut page = header(layout, snapshot, effective);
    page["schema"] = format!("topemu.{format}/1").into();
    page["dialect"] = source.dialect().name().into();
    let total = layout.identity().byte_len;
    page["page"]["total"] = total.to_string().into();
    let mut next = resume(&mut page, cursor, total)?;
    let mut size = page.to_string().len() + 64;
    if size > MAX_INLINE {
        return Err(ToolError(format!(
            "{format} header exceeds the response budget."
        )));
    }
    let mut text = String::new();
    let mut losses = Vec::new();
    for row in source.rows_from(next).take(limit) {
        let loss = row.fallback.map(|reason| {
            json!({
                "span": row.span.to_string(), "start": row.start.to_string(),
                "end": row.end.to_string(), "reason": reason.as_str(),
            })
        });
        size += json!(row.source).to_string().len()
            + loss.as_ref().map_or(0, |v| v.to_string().len() + 1);
        if size > MAX_INLINE {
            break;
        }
        losses.extend(loss);
        text.push_str(&row.source);
        next = row.end;
    }
    let mut meta = json!({"topemu/totals": page["totals"]});
    if next < total {
        if text.is_empty() {
            return Err(ToolError(format!(
                "{format} row exceeds the response budget."
            )));
        }
        page["page"]["next"] = next.to_string().into();
        meta["topemu/cursor"] = make_cursor(&page, next);
    }
    page["source"] = text.into();
    page["losses"] = losses.into();
    Ok(Output {
        value: page,
        image: None,
        meta: Some(meta),
    })
}

#[test]
fn dense_labels_split_one_code_span_without_losing_names_or_bytes() {
    use top_host_api::evidence::StoreId;
    let store = StoreDescriptor {
        id: StoreId(2),
        name: "Synthetic",
        byte_len: 600,
    };
    let mut labels: Vec<_> = (0..300).map(|i| (2 * i, format!("Label{i}"))).collect();
    labels[3].1 = "bad\0name".into();
    let image = EvidenceImage {
        store: store.id,
        generation: 1,
        writable: false,
        bytes: vec![0; 600].into(),
        labels: labels.into(),
    };
    let claims = (0..600).map(|start| ByteClaim {
        producer: ProducerId(1),
        start,
        logical: Some((1, start, 0)),
        flags: CdlFlags::CODE,
    });
    let layout = build(&store, &image, claims, None).unwrap();
    assert_eq!(layout.totals().label_count, 299);
    assert_eq!(layout.totals().code_bytes, 600);
    assert_eq!(layout.spans().len(), 2);
    let source = Source::new(&layout, &image.bytes, Dialect::M68kMot).unwrap();
    let text = String::from_utf8(source_file(&source).unwrap()).unwrap();
    assert!(text.contains("Label299"));
    assert!(!text.contains('\0'));
}

#[test]
fn split_keeps_aliases_together_when_only_one_more_label_would_fit() {
    let mut spans = vec![SpanSpec::new(0, 256, SpanKind::Data, Provenance::Observed)];
    let mut labels: Vec<_> = (0..256).map(|i| (i, format!("Label{i}"))).collect();
    labels.push((255, "Alias".into()));
    attach_labels(&mut spans, flat_labels(&labels).collect(), |at| {
        Some(0x400 + at)
    })
    .unwrap();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].end, 255);
    assert_eq!(spans[0].labels.len(), 255);
    assert_eq!(spans[1].start, 255);
    assert_eq!(spans[1].logical_start, Some(0x4ff));
    assert_eq!(spans[1].labels.len(), 2);
}

#[test]
fn split_typed_data_keeps_its_type_and_any_alignment_that_still_holds() {
    use top_host_api::evidence::StoreId;
    use top_probe::layout::DataType;

    // The 257th label starts the second span, at $200 or at $100.
    for (step, align) in [(2, Some(4)), (1, Some(4)), (2, None)] {
        let mut span = SpanSpec::new(0, 0x400, SpanKind::TypedData, Provenance::User);
        span.data_type = Some(DataType::Word);
        span.align = align;
        let mut spans = vec![span];
        let labels: Vec<_> = (0..300).map(|i| (step * i, format!("Word{i}"))).collect();
        attach_labels(&mut spans, flat_labels(&labels).collect(), |_| None).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[1].start, 256 * step);
        assert_eq!(spans[1].data_type, Some(DataType::Word));
        assert_eq!(spans[1].align, align);
    }
    let mut span = SpanSpec::new(0, 0x400, SpanKind::TypedData, Provenance::User);
    span.data_type = Some(DataType::Word);
    span.align = Some(0x200);
    let mut spans = vec![span];
    let labels: Vec<_> = (0..300).map(|i| (i, format!("Byte{i}"))).collect();
    attach_labels(&mut spans, flat_labels(&labels).collect(), |_| None).unwrap();
    assert_eq!(spans[1].start, 0x100);
    assert_eq!(spans[1].data_type, Some(DataType::Word));
    assert_eq!(spans[1].align, None);

    let bytes: Vec<_> = (0..=u8::MAX).cycle().take(0x400).collect();
    let identity = StoreIdentity {
        store: StoreId(2),
        name: "Synthetic".into(),
        generation: 1,
        byte_len: 0x400,
    };
    let layout = SourceLayout::new(identity, &bytes, spans).unwrap();
    assert_eq!(layout.totals().typed_data_bytes, 0x400);
}

#[test]
fn long_scoped_labels_page_with_escaped_names_and_origins() {
    use top_host_api::evidence::StoreId;
    use top_probe::layout::{MAX_LABEL_NAME_BYTES, MAX_ORIGIN_BYTES};

    let identity = StoreIdentity {
        store: StoreId(2),
        name: "Synthetic".into(),
        generation: 1,
        byte_len: 512,
    };
    let mut spans = vec![SpanSpec::new(0, 512, SpanKind::Code, Provenance::Observed)];
    spans[0].producer = Some(ProducerId(1));
    let labels = (0..256)
        .map(|i| AttachedLabel {
            offset: 2 * i,
            name: format!("{i:03}{}", "\"".repeat(MAX_LABEL_NAME_BYTES - 3)),
            provenance: Provenance::User,
            producer: Some(ProducerId(1)),
            logical_address: Some(2 * i),
            origin: Some("\\".repeat(MAX_ORIGIN_BYTES)),
        })
        .collect();
    attach_labels(&mut spans, labels, |_| None).unwrap();
    let layout = SourceLayout::new(identity, &[0; 512], spans).unwrap();
    assert_eq!(layout.totals().code_bytes, 512);
    assert!(layout.spans().len() > 1);
    let mut cursor = None;
    let mut count = 0;
    for _ in 0..layout.spans().len() {
        let page = export_page(
            &layout,
            &json!({"id":"cut"}),
            &json!({}),
            cursor.as_ref(),
            256,
        )
        .unwrap();
        assert!(page.value.to_string().len() <= MAX_INLINE);
        for span in page.value["spans"].as_array().unwrap() {
            let rows = span["labels"].as_array().unwrap();
            assert!(span["labels"].to_string().len() <= MAX_LABEL_JSON + 2);
            for row in rows {
                let offset = row["offset"].as_str().unwrap().parse::<usize>().unwrap();
                assert_eq!(offset, 2 * count);
                assert_eq!(row["origin"].as_str().unwrap().len(), MAX_ORIGIN_BYTES);
                count += 1;
            }
        }
        cursor = page.meta.unwrap().get("topemu/cursor").cloned();
        if cursor.is_none() {
            break;
        }
    }
    assert!(cursor.is_none());
    assert_eq!(count, 256);
}
