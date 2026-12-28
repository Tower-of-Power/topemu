// SPDX-License-Identifier: MPL-2.0
//! Select comparable suffixes of retained, interleaved instruction logs.

use alloc::vec::Vec;
use top_host_api::{SourceId, TraceEntry, TraceLogView};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gap {
    Disabled,
    EpochChanged,
    StartUnavailable,
    WrongCpu,
    Discontinuous,
}

/// Borrow the chosen CPU's instructions from an exact, inclusive anchor.
/// Sequence numbers belong to the whole ring. Verify continuity before
/// filtering so intervening instructions on other CPUs are accounted for.
///
/// # Errors
/// Returns a gap if the requested suffix cannot be established. Evictions
/// strictly before a retained anchor do not affect that suffix.
pub fn anchored(
    log: &TraceLogView,
    source: SourceId,
    seq: u64,
    epoch: Option<u64>,
) -> Result<Vec<&TraceEntry>, Gap> {
    if log.config.is_none() {
        return Err(Gap::Disabled);
    }
    if epoch.is_some_and(|expected| expected != log.epoch) {
        return Err(Gap::EpochChanged);
    }
    let mut suffix = log
        .entries
        .iter()
        .skip_while(|row| row.seq != seq)
        .peekable();
    if suffix.peek().ok_or(Gap::StartUnavailable)?.source != source {
        return Err(Gap::WrongCpu);
    }
    if log.total_recorded.checked_sub(log.dropped) != Some(log.entries.len() as u64) {
        return Err(Gap::Discontinuous);
    }
    let mut expected = Some(seq);
    let mut selected = Vec::new();
    for row in suffix {
        if Some(row.seq) != expected {
            return Err(Gap::Discontinuous);
        }
        expected = row.seq.checked_add(1);
        if row.source == source {
            selected.push(row);
        }
    }
    Ok(selected)
}

/// Elapsed reference edges are meaningful only within one clock domain.
/// A cut that predates its anchor cannot supply an elapsed time.
#[must_use]
pub fn elapsed(anchor: &TraceEntry, row: &TraceEntry) -> Option<u64> {
    if anchor.cut.domain != row.cut.domain {
        return None;
    }
    row.cut.edge.checked_sub(anchor.cut.edge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_host_api::{DomainId, MAX_TRACE_BYTES, Time, TraceConfig};

    fn row(seq: u64, cpu: u32) -> TraceEntry {
        TraceEntry {
            context: None,
            seq,
            source: SourceId(cpu),
            cut: Time::md(seq * 10),
            pc: 12,
            bank: None,
            bytes: [0; MAX_TRACE_BYTES],
            len: 1,
            registers: None,
            snes: None,
        }
    }

    #[test]
    fn anchors_precede_cpu_filtering_and_never_slide_past_a_gap() {
        let mut log = TraceLogView {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            config: Some(TraceConfig::default()),
            entries: vec![row(10, 1), row(11, 2), row(12, 1)],
            total_recorded: 5,
            dropped: 2,
            epoch: 4,
        };
        let cpu = SourceId(1);
        assert_eq!(
            anchored(&log, cpu, 10, Some(4)).unwrap(),
            [&row(10, 1), &row(12, 1)]
        );
        assert_eq!(anchored(&log, cpu, 9, None), Err(Gap::StartUnavailable));
        assert_eq!(anchored(&log, cpu, 11, None), Err(Gap::WrongCpu));
        assert_eq!(anchored(&log, cpu, 10, Some(3)), Err(Gap::EpochChanged));
        log.entries[2].seq += 1;
        assert_eq!(anchored(&log, cpu, 10, None), Err(Gap::Discontinuous));
        log.config = None;
        assert_eq!(anchored(&log, cpu, 10, None), Err(Gap::Disabled));
    }

    #[test]
    fn elapsed_ticks_require_one_domain_and_ordered_cuts() {
        let first = row(9, 1);
        let mut next = row(11, 1);
        assert_eq!(elapsed(&first, &next), Some(20));
        assert_eq!(elapsed(&next, &first), None);
        next.cut.domain = DomainId::SnesApu;
        assert_eq!(elapsed(&first, &next), None);
    }
}
