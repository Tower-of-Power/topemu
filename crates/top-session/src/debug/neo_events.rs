// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Events" collector (T-NEO-DBG4).
//!
//! # Overview
//!
//! The board reports facts ([`top_core::NeoBusEvent`]), the same stream the bus panel
//! reads ([`super::neo_bus`]); this module keeps the ones the line × dot viewer shows
//! ([`NeoBusEvent::feeds_events`]) and places each on the beam of the board's grid. It
//! owns the ring and the view of [`top_host_api::NeoEventsView`]. It knows nothing of a
//! board: a board supplies a [`NeoEventsProfile`] and a time constructor and emits the
//! same facts, so the Neo Geo CD and the cartridge boards share it.
//!
//! # Retention
//!
//! Host-only session metadata, disabled by default, never serialized. A run's facts are
//! collected by the observer into a pass-local list that rewinds with it (ADR-0013), and
//! folded here once, by [`NeoEventsLog::fold`], after the run retained its prefix. Facts
//! at or after the retained cut are dropped: the next run produces them again. A
//! discarded or replayed pass therefore never duplicates an event.
//!
//! # Position
//!
//! The beam position is a pure function of the fact's tick and the board's grid
//! ([`top_host_api::NeoBeamGrid::beam`]); nothing is sampled from the video chip, so the
//! collector cannot disturb it.
//!
//! # Gaps
//!
//! [`NeoEventsLog::gap`] counts a stretch the log did not see (play between two observed
//! runs). The first observation after enabling is an anchor, not a gap.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::NeoBusEvent;
use top_host_api::NeoGeoProducerPc;
use top_host_api::{MAX_NEO_EVENTS, NeoEvent, NeoEventKind, NeoEventsProfile, NeoEventsView, Time};

pub(crate) struct NeoEventsLog {
    profile: NeoEventsProfile,
    time: fn(u64) -> Time,
    epoch: u64,
    events: VecDeque<NeoEvent>,
    dropped: u64,
    next: u64,
    gaps: u64,
    anchored: bool,
}

impl NeoEventsLog {
    pub(crate) fn new(profile: NeoEventsProfile, time: fn(u64) -> Time, epoch: u64) -> Self {
        Self {
            profile,
            time,
            epoch,
            events: VecDeque::new(),
            dropped: 0,
            next: 0,
            gaps: 0,
            anchored: false,
        }
    }

    /// Clear the events and counters and start a new epoch.
    pub(crate) fn clear(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.events.clear();
        self.dropped = 0;
        self.next = 0;
        self.gaps = 0;
    }

    /// The timeline was replaced (a load, a rewind): the events go.
    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch);
        self.anchored = false;
    }

    /// A run starts where the previous one did not end. The first call after enabling
    /// anchors the log and is not a gap.
    pub(crate) fn gap(&mut self) {
        if self.anchored {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.anchored = true;
    }

    fn push(&mut self, producer: Option<NeoGeoProducerPc>, at: u64, kind: NeoEventKind) {
        if self.events.len() >= MAX_NEO_EVENTS {
            self.events.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        let seq = self.next;
        self.next = seq.wrapping_add(1);
        self.events.push_back(NeoEvent {
            producer,
            seq,
            at: (self.time)(at),
            beam: self.profile.grid.beam(at),
            kind,
        });
    }

    /// Fold the facts of one retained run. Facts at or after `cut` belong to the next run.
    #[cfg(test)]
    fn fold(&mut self, facts: &[NeoBusEvent], cut: u64) {
        self.fold_with_pcs(facts, cut, &[]);
    }

    pub(crate) fn fold_with_pcs(
        &mut self,
        facts: &[NeoBusEvent],
        cut: u64,
        pcs: &[Option<NeoGeoProducerPc>],
    ) {
        for (i, fact) in facts.iter().enumerate().filter(|(_, fact)| fact.at() < cut) {
            if let Some(kind) = Self::kind(*fact) {
                self.push(pcs.get(i).copied().flatten(), fact.at(), kind);
            }
        }
    }

    /// The event a fact shows, or `None` for a fact that is the bus panel's.
    const fn kind(fact: NeoBusEvent) -> Option<NeoEventKind> {
        Some(match fact {
            NeoBusEvent::LspcWrite { port, value, .. } => NeoEventKind::LspcWrite { port, value },
            NeoBusEvent::PaletteWrite {
                offset,
                value,
                lanes,
                ..
            } => NeoEventKind::PaletteWrite {
                offset,
                value,
                lanes,
            },
            NeoBusEvent::YmWrite { port, value, .. } => NeoEventKind::YmWrite { port, value },
            NeoBusEvent::Ipl { level, sources, .. } => NeoEventKind::Irq { level, sources },
            NeoBusEvent::IrqAccept { level, vector, .. } => {
                NeoEventKind::IrqAccepted { level, vector }
            }
            NeoBusEvent::CommandPost { value, nmi, .. } => {
                NeoEventKind::CommandPosted { value, nmi }
            }
            NeoBusEvent::CommandRead { value, .. } => NeoEventKind::CommandRead { value },
            NeoBusEvent::ReplyPost { value, .. } => NeoEventKind::ReplyPosted { value },
            NeoBusEvent::ReplyRead { value, .. } => NeoEventKind::ReplyRead { value },
            NeoBusEvent::Dma {
                target,
                from_decoder,
                words,
                release,
                ..
            } => NeoEventKind::Dma {
                target,
                from_decoder,
                words,
                release,
            },
            NeoBusEvent::CdSector { lba, .. } => NeoEventKind::CdSector { lba },
            NeoBusEvent::Reset { cause, .. } => NeoEventKind::Reset { cause },
            // The bus panel's: waits, the sound-bus request, the NMI gate, the watchdog and
            // the CD DMA provenance (the viewer has `Dma` and `CdSector` for those).
            NeoBusEvent::Wait { .. }
            | NeoBusEvent::NmiRaised { .. }
            | NeoBusEvent::NmiAccepted { .. }
            | NeoBusEvent::CommandClear { .. }
            | NeoBusEvent::SoundReset { .. }
            | NeoBusEvent::SoundBus { .. }
            | NeoBusEvent::NmiGate { .. }
            | NeoBusEvent::WatchdogKick { .. }
            | NeoBusEvent::WatchdogArm { .. }
            | NeoBusEvent::CdDma { .. }
            | NeoBusEvent::CdSectorBuffered { .. } => return None,
        })
    }

    pub(crate) fn view(&self) -> NeoEventsView {
        NeoEventsView {
            enabled: true,
            profile: Some(self.profile),
            events: self.events.iter().copied().collect::<Vec<_>>(),
            dropped: self.dropped,
            gaps: self.gaps,
            epoch: self.epoch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::{NeoDmaTarget, NeoResetCause};
    use top_host_api::NeoBeamGrid;

    /// 10 ticks per dot, 8 dots, 4 lines, the field starts on physical line 2.
    const PROFILE: NeoEventsProfile = NeoEventsProfile {
        board: "test board",
        grid: NeoBeamGrid::new(10, 8, 4, 2),
        cd: true,
    };

    fn log() -> NeoEventsLog {
        NeoEventsLog::new(PROFILE, Time::ngcd, 0)
    }

    #[test]
    fn a_fact_is_placed_on_the_beam_of_its_tick() {
        let mut log = log();
        // Tick 95 is row 1 (80 ticks per line), 15 ticks in: dot 1.
        log.fold(
            &[NeoBusEvent::YmWrite {
                port: 2,
                value: 0x2a,
                at: 95,
            }],
            u64::MAX,
        );
        let view = log.view();
        let [event] = view.events.as_slice() else {
            panic!("one event");
        };
        assert_eq!(event.at, Time::ngcd(95));
        assert_eq!(event.beam.row, 1);
        assert_eq!(event.beam.line, 3);
        assert_eq!(event.beam.dot, 1);
        assert_eq!(
            event.kind,
            NeoEventKind::YmWrite {
                port: 2,
                value: 0x2a
            }
        );
    }

    #[test]
    fn the_bus_panels_facts_are_not_events() {
        let mut log = log();
        log.fold(
            &[
                NeoBusEvent::WatchdogKick { at: 1 },
                NeoBusEvent::SoundBus { held: true, at: 2 },
                NeoBusEvent::NmiGate {
                    enabled: true,
                    at: 3,
                },
                NeoBusEvent::Reset {
                    cause: NeoResetCause::Host,
                    at: 4,
                },
            ],
            u64::MAX,
        );
        let kinds: Vec<_> = log.view().events.iter().map(|event| event.kind).collect();
        assert_eq!(
            kinds,
            [NeoEventKind::Reset {
                cause: NeoResetCause::Host
            }]
        );
    }

    #[test]
    fn facts_at_or_after_the_cut_wait_for_the_next_run() {
        let mut log = log();
        log.fold(
            &[
                NeoBusEvent::CdSector { lba: 7, at: 10 },
                NeoBusEvent::CdSector { lba: 8, at: 20 },
            ],
            20,
        );
        let kinds: Vec<_> = log.view().events.iter().map(|event| event.kind).collect();
        assert_eq!(kinds, [NeoEventKind::CdSector { lba: 7 }]);
    }

    #[test]
    fn the_ring_evicts_its_oldest_event_and_counts_it() {
        let mut log = log();
        let facts: Vec<_> = (0..u64::try_from(MAX_NEO_EVENTS).unwrap() + 3)
            .map(|at| NeoBusEvent::CdSector { lba: 0, at })
            .collect();
        log.fold(&facts, u64::MAX);
        let view = log.view();
        assert_eq!(view.events.len(), MAX_NEO_EVENTS);
        assert_eq!(view.dropped, 3);
        assert_eq!(view.events[0].seq, 3);
    }

    #[test]
    fn the_first_observation_anchors_and_later_ones_are_gaps() {
        let mut log = log();
        log.gap();
        assert_eq!(log.view().gaps, 0);
        log.gap();
        assert_eq!(log.view().gaps, 1);
        log.discontinuity(5);
        log.gap();
        let view = log.view();
        assert_eq!((view.gaps, view.epoch), (0, 5));
    }

    #[test]
    fn a_dma_keeps_its_target_and_release() {
        let mut log = log();
        log.fold(
            &[NeoBusEvent::Dma {
                target: NeoDmaTarget::Palette,
                from_decoder: false,
                words: 32,
                release: 500,
                at: 100,
            }],
            u64::MAX,
        );
        assert_eq!(
            log.view().events[0].kind,
            NeoEventKind::Dma {
                target: NeoDmaTarget::Palette,
                from_decoder: false,
                words: 32,
                release: 500,
            }
        );
    }
}
