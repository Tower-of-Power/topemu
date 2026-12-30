// SPDX-License-Identifier: MPL-2.0
//! Bounded history reads and historical listings. Stopped captures use
//! the same revocable lease as the corresponding CDL export.
use super::{
    Args, DebugError, EvidenceBacking, EvidenceKind, Output, Result, Session, ToolError,
    check_access,
};
use crate::Server;
use serde_json::json;
use top_host_api::{MdOverlays, evidence::OccurrenceId};

fn history(session: &mut Session) -> Result<MdOverlays> {
    if !session.coverage.running {
        if let Some(frozen) = session.evidence.current() {
            check_access(&frozen.access)?;
            return frozen
                .data
                .md_history
                .clone()
                .ok_or_else(|| DebugError::Unsupported.into());
        }
    }
    session.probe(|probe| {
        Ok(probe
            .md_ext()
            .ok_or(DebugError::Unsupported)?
            .md_overlays()?)
    })
}

pub(crate) fn page(server: &mut Server, args: &Args) -> Result<Output> {
    let from =
        usize::try_from(args.int("from").unwrap_or(0)).map_err(|_| DebugError::InvalidTarget)?;
    let limit = usize::try_from(args.count("limit", 16, 64)?).unwrap_or(64);
    let store = args.int("store");
    let selection = crate::ngcd::selection(args)?;
    let history = history(server.session()?)?;
    if store.is_some_and(|id| !history.stores.iter().any(|s| u64::from(s.0) == id)) {
        return Err(ToolError::new(
            "Choose an executable RAM store on this board.",
        ));
    }
    let selected: Vec<_> = history
        .images
        .iter()
        .filter(|i| {
            store.is_none_or(|s| s == u64::from(i.span.store.0))
                && selection.is_none_or(|id| id == i.generation.occurrence)
        })
        .collect();
    if selection.is_some() && selected.is_empty() {
        return Err(ToolError::new("Unknown or unavailable RAM installation."));
    }
    let records: Vec<_> = selected
        .iter()
        .skip(from)
        .take(limit)
        .map(|i| {
            let mut row = crate::ngcd::installation(i, history.lost_continuity);
            row["bytes"] = crate::inspect::hex(&i.bytes).into();
            row["origin"]["clock_domain"] = format!("{:?}", i.event.at.domain).into();
            row
        })
        .collect();
    let next = from.saturating_add(records.len());
    Ok(
        json!({"cut":history.cut.edge.to_string(),"segment":history.segment.0.to_string(),
        "stores":history.stores.iter().map(|s|s.0).collect::<Vec<_>>(),
        "retained":selected.len(),"from":from,"next":(next<selected.len()).then_some(next),
        "dropped":history.dropped.to_string(),"evicted":history.evicted.to_string(),
        "lost_continuity":history.lost_continuity,"records":records})
        .into(),
    )
}

/// Resolve a historical logical PC only through the retained consumer.
/// No bank, alias or packed-dot translation is inferred from today's map.
pub(crate) fn listing(
    session: &mut Session,
    id: OccurrenceId,
    cpu: top_host_api::SourceId,
    pc: u32,
    count: usize,
) -> Result<Vec<top_host_api::ListingLine>> {
    use top_host_api::{ListingLine, evidence::ProducerKind};
    use top_probe::listing::{self, Cpu, sh2};
    let fresh = if session.coverage.running {
        let symbols = session.symbols.clone();
        session.probe(move |probe| super::freeze(probe, &symbols))?
    } else {
        None
    };
    let frozen = fresh
        .as_ref()
        .or_else(|| session.evidence.current())
        .ok_or(DebugError::Unavailable)?;
    check_access(&frozen.access)?;
    let data = &frozen.data;
    let producer = data
        .producers
        .iter()
        .find(|p| p.source == Some(cpu))
        .ok_or(DebugError::InvalidTarget)?;
    let image = data
        .md_history
        .as_ref()
        .and_then(|h| h.images.iter().find(|i| i.generation.occurrence == id))
        .ok_or(DebugError::InvalidTarget)?;
    let mut offsets = data.records.iter().zip(&data.origins).filter_map(|(r, o)| {
        let EvidenceBacking::Physical(span) = r.backing else {
            return None;
        };
        (matches!(r.kind, EvidenceKind::Instruction { .. })
            && r.part.byte == 0
            && r.logical == u64::from(pc)
            && r.part.event.producer == producer.id
            && o.generation == Some(id.ordinal)
            && span.store == image.span.store
            && image
                .bytes
                .get(usize::try_from(span.start.checked_sub(image.span.start)?).ok()?)
                == Some(&r.data.to_le_bytes()[0]))
        .then_some(span.start)
    });
    let start = offsets.next().ok_or(DebugError::InvalidTarget)?;
    if offsets.any(|s| s != start) {
        return Err(DebugError::InvalidTarget.into());
    }
    let offset =
        usize::try_from(start - image.span.start).map_err(|_| DebugError::InvalidTarget)?;
    let mut bytes = &image.bytes[offset..];
    let mut lines = Vec::new();
    if producer.kind == (ProducerKind::Cpu { isa: "sh2" }) {
        let read = |addr: u32| {
            bytes
                .get(usize::try_from(addr.checked_sub(pc)?).ok()?)
                .copied()
        };
        for row in sh2::listing(pc, count, sh2::Context::Ordinary, read, |_| None) {
            lines.push(ListingLine {
                pc: row.pc,
                bytes: row.bytes.to_vec(),
                text: row.instruction,
                label: None,
                target: None,
            });
        }
    } else {
        let decoder = match producer.kind {
            ProducerKind::Cpu { isa: "m68000" } => Cpu::M68k,
            ProducerKind::Cpu { isa: "z80" } => Cpu::Z80,
            _ => return Err(DebugError::Unsupported.into()),
        };
        let mut address = pc;
        for _ in 0..count {
            let Some(row) = listing::decode(decoder, address, bytes) else {
                break;
            };
            lines.push(ListingLine {
                pc: address,
                bytes: row.bytes.to_vec(),
                text: row.instruction,
                label: None,
                target: None,
            });
            bytes = &bytes[row.bytes.len()..];
            address += u32::try_from(row.bytes.len()).map_err(|_| DebugError::InvalidTarget)?;
        }
    }
    if lines.is_empty() {
        return Err(ToolError::new(
            "No complete instruction in the retained extent.",
        ));
    }
    Ok(lines)
}

/// Only the sequence-to-context join survives detaching CDL. The trace
/// itself remains the live bounded ring, including its normal evictions.
pub(crate) struct Trace {
    access: std::sync::Weak<()>,
    epoch: u64,
    contexts: top_host_api::evidence::ContextDictionary,
    entries: Vec<(u64, top_host_api::evidence::ContextId)>,
}

impl Trace {
    pub(crate) fn pin(
        probe: &dyn top_host_api::Probe,
        frozen: Option<&super::Frozen>,
    ) -> Option<std::sync::Arc<Self>> {
        let frozen = frozen.filter(|f| f.data.md_history.is_some())?;
        let log = probe.trace_log().ok()?;
        let entries: Vec<_> = log
            .entries
            .iter()
            .filter_map(|e| Some((e.seq, e.context?)))
            .collect();
        if entries.is_empty() {
            return None;
        }
        Some(std::sync::Arc::new(Self {
            access: frozen.access.clone(),
            epoch: log.epoch,
            contexts: log.contexts,
            entries,
        }))
    }

    pub(crate) fn apply(&self, log: &mut top_host_api::TraceLogView) {
        if self.epoch != log.epoch || self.access.strong_count() == 0 {
            return;
        }
        log.contexts = self.contexts.clone();
        for entry in &mut log.entries {
            if let Ok(index) = self.entries.binary_search_by_key(&entry.seq, |e| e.0) {
                entry.context = Some(self.entries[index].1);
            }
        }
    }
}
