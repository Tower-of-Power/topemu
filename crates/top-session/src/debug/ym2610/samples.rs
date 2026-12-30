// SPDX-License-Identifier: MPL-2.0
//! Sample bytes the YM2610 actually fetched (RE-NG-22b).
//!
//! The core reports each fetch through `Observer::neo_pcm_read`. One bounded
//! buffer holds the fetches of a run and rewinds with the observer. Only the
//! retained prefix reaches the two consumers, the V-store coverage of the CDL
//! and the key-on rows of the sound log. The canonical run never sees either.

use alloc::vec::Vec;
use top_core::{NeoPcmRead, observe::StoreId};
use top_host_api::{
    Ym2610ReadCoverage, Ym2610ReadRange,
    evidence::{OccurrenceId, PhysicalSpan, ProducerId},
};

/// A run ends at each field end at the latest. The chip fetches at most
/// `6 × f / 864` ADPCM-A bytes and `f / 288` ADPCM-B bytes each second
/// (`crates/top-opnb/src/lib.rs`, one nibble for each 432 and 144 input
/// clocks). That is about 1 390 bytes in a 60 Hz field at 8 MHz, and 1 670 in
/// a 50 Hz one.
const MAX_READS: usize = 2048;
/// Contiguous runs kept for each capture. Playback of whole samples needs one
/// run for each sample, so a normal game stays far below this.
const MAX_RUNS: usize = 2048;

/// Bytes both bounded lists can hold, for the evidence budgets.
pub(crate) const BUDGET: usize = MAX_READS * size_of::<Read>() + MAX_RUNS * size_of::<Run>();

#[derive(Clone, Copy)]
pub(crate) struct Read {
    pub(crate) event: NeoPcmRead,
    /// Sound facts staged before the fetch, in the pass of the sound log.
    pub(crate) order: usize,
    /// CD evidence rows staged before the fetch, while the capture is whole.
    pub(crate) prefix: Option<usize>,
    /// The installation of the byte, when it is known.
    pub(crate) generation: Option<OccurrenceId>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Mark {
    len: usize,
    lost: u64,
    last_loss: (u64, u64),
}

/// The provisional fetches of one run.
#[derive(Default)]
pub(crate) struct Reads {
    pub(crate) rows: Vec<Read>,
    pub(crate) lost: u64,
    /// Tick of the latest loss, and the losses before that tick. A cut only
    /// takes back its own tick, so this is all a settled count needs.
    last_loss: (u64, u64),
}

impl Reads {
    pub(crate) fn push(&mut self, event: NeoPcmRead, order: usize, prefix: Option<usize>) {
        if self.rows.len() == MAX_READS {
            if self.lost == 0 || self.last_loss.0 != event.at {
                self.last_loss = (event.at, self.lost);
            }
            self.lost += 1;
            return;
        }
        self.rows.push(Read {
            event,
            order,
            prefix,
            generation: None,
        });
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark {
            len: self.rows.len(),
            lost: self.lost,
            last_loss: self.last_loss,
        }
    }

    pub(crate) fn rewind(&mut self, mark: Mark) {
        self.rows.truncate(mark.len);
        self.lost = mark.lost;
        self.last_loss = mark.last_loss;
    }

    /// Keep only what the run retained. Fetches from the cut on run again.
    pub(crate) fn settle(&mut self, cut: u64, retained: bool) {
        if !retained {
            self.clear();
            return;
        }
        self.rows.retain(|read| read.event.at < cut);
        if self.lost != 0 && self.last_loss.0 >= cut {
            self.lost = self.last_loss.1;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.rewind(Mark::default());
    }
}

/// Fetched bytes `start..end` of one installation of one store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Run {
    producer: ProducerId,
    store: StoreId,
    generation: Option<u64>,
    start: u32,
    end: u32,
}

impl Run {
    fn key(&self) -> (ProducerId, StoreId, Option<u64>) {
        (self.producer, self.store, self.generation)
    }
}

/// The union of the fetched bytes, as sorted runs that never touch.
#[derive(Default)]
pub(crate) struct Coverage {
    runs: Vec<Run>,
    lost: u64,
    unbacked: u64,
}

impl Coverage {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Add one settled pass. Producer `a` fetched on bus A, `b` on bus B.
    pub(crate) fn fold(&mut self, reads: &Reads, a: ProducerId, b: ProducerId) {
        self.lost += reads.lost;
        for read in &reads.rows {
            let Some(store) = read.event.store else {
                self.unbacked += 1;
                continue;
            };
            let byte = Run {
                producer: if read.event.voice.is_some() { a } else { b },
                store,
                generation: read.generation.map(|id| id.ordinal),
                start: read.event.address,
                end: read.event.address + 1,
            };
            self.insert(byte);
        }
    }

    fn insert(&mut self, byte: Run) {
        let at = self
            .runs
            .partition_point(|run| (run.key(), run.start) <= (byte.key(), byte.start));
        let joins = |run: &Run| run.key() == byte.key();
        let before = at.checked_sub(1).filter(|&i| joins(&self.runs[i]));
        if before.is_some_and(|i| self.runs[i].end >= byte.end) {
            return;
        }
        let before = before.filter(|&i| self.runs[i].end == byte.start);
        let after = self
            .runs
            .get(at)
            .is_some_and(|run| joins(run) && run.start == byte.end);
        match (before, after) {
            (Some(i), true) => {
                self.runs[i].end = self.runs[at].end;
                self.runs.remove(at);
            }
            (Some(i), false) => self.runs[i].end = byte.end,
            (None, true) => self.runs[at].start = byte.start,
            (None, false) if self.runs.len() < MAX_RUNS => self.runs.insert(at, byte),
            (None, false) => self.lost += 1,
        }
    }

    pub(crate) fn stores(&self, store: StoreId) -> bool {
        self.runs.iter().any(|run| run.store == store)
    }

    /// Whether `producer`, or any device when it is absent, fetched the byte.
    pub(crate) fn contains(&self, producer: Option<ProducerId>, store: StoreId, at: u64) -> bool {
        self.runs.iter().any(|run| {
            run.store == store
                && producer.is_none_or(|id| id == run.producer)
                && (u64::from(run.start)..u64::from(run.end)).contains(&at)
        })
    }

    pub(crate) fn view(&self) -> Ym2610ReadCoverage {
        let ranges = self
            .runs
            .iter()
            .map(|run| Ym2610ReadRange {
                producer: run.producer,
                span: PhysicalSpan {
                    store: run.store,
                    start: run.start.into(),
                    end: run.end.into(),
                },
                generation: run.generation,
            })
            .collect();
        Ym2610ReadCoverage {
            ranges,
            lost: self.lost,
            unbacked: self.unbacked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::evidence::ContinuitySegment;

    const A: ProducerId = ProducerId(2);
    const B: ProducerId = ProducerId(3);

    fn read(voice: Option<u8>, address: u32, at: u64) -> NeoPcmRead {
        NeoPcmRead {
            voice,
            address,
            store: Some(StoreId(12)),
            at,
        }
    }

    fn fold(coverage: &mut Coverage, reads: &mut Reads, cut: u64) {
        reads.settle(cut, true);
        coverage.fold(reads, A, B);
        reads.clear();
    }

    fn spans(coverage: &Coverage) -> Vec<(u16, u64, u64)> {
        let view = coverage.view();
        view.ranges
            .iter()
            .map(|r| (r.producer.0, r.span.start, r.span.end))
            .collect()
    }

    #[test]
    fn coverage_joins_neighbours_and_keeps_the_engines_apart() {
        let mut coverage = Coverage::default();
        let mut reads = Reads::default();
        for address in [4, 6, 5, 5, 0xff_ffff, 3] {
            reads.push(read(Some(1), address, 1), 0, None);
        }
        reads.push(read(None, 7, 1), 0, None);
        reads.push(
            NeoPcmRead {
                store: None,
                ..read(Some(0), 9, 1)
            },
            0,
            None,
        );
        fold(&mut coverage, &mut reads, 2);
        assert_eq!(
            spans(&coverage),
            [(2, 3, 7), (2, 0xff_ffff, 0x100_0000), (3, 7, 8)]
        );
        assert_eq!(coverage.view().unbacked, 1);
        assert!(coverage.contains(Some(A), StoreId(12), 6));
        assert!(!coverage.contains(Some(A), StoreId(12), 7));
        assert!(coverage.contains(None, StoreId(12), 7));
        assert!(!coverage.contains(None, StoreId(13), 7));
    }

    #[test]
    fn a_new_installation_is_a_separate_run() {
        let mut coverage = Coverage::default();
        let mut reads = Reads::default();
        for (address, generation) in [(1, Some(4)), (2, Some(5)), (3, Some(5)), (4, None)] {
            reads.push(read(Some(0), address, 1), 0, None);
            reads.rows.last_mut().unwrap().generation = generation.map(|ordinal| OccurrenceId {
                segment: ContinuitySegment(1),
                ordinal,
            });
        }
        fold(&mut coverage, &mut reads, 2);
        assert_eq!(spans(&coverage), [(2, 4, 5), (2, 1, 2), (2, 2, 4)]);
    }

    #[test]
    fn retracted_and_uncommitted_reads_never_reach_the_coverage() {
        let mut coverage = Coverage::default();
        let mut reads = Reads::default();
        reads.push(read(Some(0), 1, 1), 0, None);
        let mark = reads.mark();
        for address in 0..=2 * u32::try_from(MAX_READS).unwrap() {
            reads.push(read(Some(0), 0x100 + address, 2), 0, None);
        }
        assert_ne!(reads.lost, 0);
        reads.rewind(mark);
        reads.push(read(Some(0), 2, 3), 0, None);
        fold(&mut coverage, &mut reads, 3);
        assert_eq!(spans(&coverage), [(2, 1, 2)]);
        reads.push(read(Some(0), 8, 4), 0, None);
        reads.settle(5, false);
        coverage.fold(&reads, A, B);
        assert_eq!(spans(&coverage), [(2, 1, 2)]);
        assert_eq!(coverage.view().lost, 0);
    }

    #[test]
    fn a_cut_takes_back_only_the_losses_of_its_own_tick() {
        let mut reads = Reads::default();
        for _ in 0..MAX_READS + 2 {
            reads.push(read(Some(0), 0, 9), 0, None);
        }
        let mark = reads.mark();
        for _ in 0..3 {
            reads.push(read(Some(0), 0, 10), 0, None);
        }
        assert_eq!(reads.lost, 5);
        reads.settle(10, true);
        assert_eq!((reads.lost, reads.rows.len()), (2, MAX_READS));
        reads.push(read(Some(0), 0, 10), 0, None);
        reads.rewind(mark);
        reads.settle(9, true);
        assert_eq!((reads.lost, reads.rows.len()), (0, 0));
    }

    #[test]
    fn both_bounds_report_what_they_drop() {
        let mut coverage = Coverage::default();
        let mut reads = Reads::default();
        for i in 0..=u32::try_from(MAX_READS).unwrap() {
            reads.push(read(Some(0), 2 * i, 1), 0, None);
        }
        fold(&mut coverage, &mut reads, 2);
        assert_eq!(coverage.view().lost, 1);
        assert_eq!(coverage.runs.len(), MAX_RUNS);
        reads.push(read(Some(0), 0x10_0000, 3), 0, None);
        reads.push(read(Some(0), 1, 3), 0, None);
        fold(&mut coverage, &mut reads, 4);
        assert_eq!(coverage.view().lost, 2);
        assert_eq!(coverage.runs.len(), MAX_RUNS - 1);
        assert_eq!(spans(&coverage)[0], (2, 0, 3));
    }
}
