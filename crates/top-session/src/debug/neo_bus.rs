// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Bus / IRQ" collector (T-NEO-DBG2).
//!
//! # Overview
//!
//! The board reports facts ([`top_core::NeoBusEvent`]); this module keeps them. It owns
//! the rings, the totals, the live state that pairs a request with its acknowledge, and
//! the view of [`top_host_api::NeoBusView`]. It knows nothing of a board: a board supplies
//! a [`NeoBusProfile`] and a time constructor and emits the same facts, so the Neo Geo CD
//! and the cartridge boards share it.
//!
//! # Retention
//!
//! Host-only session metadata, disabled by default, never serialized. A run's facts are
//! collected by the observer into a pass-local list that rewinds with it (ADR-0013), and
//! folded here once, by [`NeoBusLog::fold`], after the run retained its prefix. Facts at
//! or after the retained cut are dropped: the next run produces them again. A discarded
//! or replayed pass therefore never duplicates a record, a total or a pairing.
//!
//! # Pairing
//!
//! - An interrupt interval opens when the 68000's level pins move to a non-zero level and
//!   closes at the acknowledge of that level (`Accepted`), a lower or zero level
//!   (`Withdrawn`), a higher level (`Preempted`) or a reset (`Withdrawn`). An
//!   acknowledge with no open interval at that level counts as unmatched.
//! - A command or reply is unread from its write to the first read after it. A write over an
//!   unread value drops it. A read that finds nothing unread is a poll: counted, not
//!   recorded, because a guest that polls a latch every loop would flood the ring.
//! - The Z80's wait is the interval the sound bus was held, recorded when it ends.
//! - A kick gap runs from the previous kick (or the arming write) to this kick.
//! - A program DMA record opens at the start and is closed by the DMA-hold wait that ends at
//!   its release edge (the 68000's parked cycle), which gives `parked_ticks`. A fold whose
//!   cut lies past the release without such a wait closes the record with zero: the 68000
//!   posted no cycle during the hold. A hold still open at the cut stays `None` and is
//!   reported as the bus owner in the snapshot.
//! - A decoder-sourced DMA is attributed to the newest buffered sector whose 2,352-byte block
//!   covers its first byte and its last byte. The log keeps where each sector landed
//!   (64 of them) and drops them with every gap, load, rewind and reset, because
//!   an unobserved publication could have overwritten any of them.
//!
//! # Gaps
//!
//! Everything that needs the past (an open interval, an unread value, a held bus, the last
//! kick) is lost when continuity is: [`NeoBusLog::gap`] drops it and counts the gap. The
//! first observation after enabling is an anchor, not a gap. A record that would have
//! used the lost value reports `None` or is not made.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{NeoBusEvent, NeoDmaOutcome, NeoDmaSource, NeoResetCause};
use top_host_api::NeoGeoProducerPc;
use top_host_api::{
    MAX_NEO_BUS_RECORDS, NeoBusProfile, NeoBusSnapshot, NeoBusTotals, NeoBusView, NeoDma, NeoIrq,
    NeoIrqOutcome, NeoMailbox, NeoMailboxKind, NeoPendingIrq, NeoWait, NeoWaitCause, NeoWatchdog,
    NeoWatchdogKind, SourceId, Time,
};

use super::{M68K, Z80};

/// What the log holds open between runs.
#[derive(Clone, Copy, Debug, Default)]
struct Live {
    /// The level the pins present: `(level, sources, since)`.
    ipl: Option<(u8, u8, u64)>,
    sound_bus_since: Option<u64>,
    unread_command: Option<(u8, u64)>,
    unread_reply: Option<(u8, u64)>,
    nmi_enabled: Option<bool>,
    watchdog_armed: Option<bool>,
    /// The previous kick, or the arming write.
    last_kick: Option<u64>,
    /// The program DMA record whose hold has not been paired yet: `(seq, release)`.
    dma_open: Option<(u64, u64)>,
    /// The cut of the last fold.
    cut: u64,
}

/// How many published sectors the log remembers. The decoder's buffer holds 27 whole
/// sectors, so older ones are overwritten unless the guest moved the write pointer.
const SECTORS: usize = 64;
/// Bytes a published sector occupies in the buffer: sync pattern, header and payload.
const SECTOR_BLOCK: u32 = 2352;
/// Bytes of sync pattern before the header position.
const SYNC: u16 = 12;

pub(crate) struct NeoBusLog {
    profile: NeoBusProfile,
    time: fn(u64) -> Time,
    epoch: u64,
    totals: NeoBusTotals,
    waits: VecDeque<NeoWait>,
    irqs: VecDeque<NeoIrq>,
    mailbox: VecDeque<NeoMailbox>,
    watchdog: VecDeque<NeoWatchdog>,
    dma: VecDeque<NeoDma>,
    /// Where each published sector's header landed, oldest first.
    sectors: VecDeque<(u16, Option<u32>)>,
    dropped: [u64; 5],
    next: [u64; 5],
    gaps: u64,
    anchored: bool,
    live: Live,
}

const WAITS: usize = 0;
const IRQS: usize = 1;
const MAILBOX: usize = 2;
const WATCHDOG: usize = 3;
const DMA: usize = 4;

fn push<T>(ring: &mut VecDeque<T>, dropped: &mut u64, record: T) {
    if ring.len() >= MAX_NEO_BUS_RECORDS {
        ring.pop_front();
        *dropped = dropped.saturating_add(1);
    }
    ring.push_back(record);
}

impl NeoBusLog {
    pub(crate) fn new(profile: NeoBusProfile, time: fn(u64) -> Time, epoch: u64) -> Self {
        Self {
            profile,
            time,
            epoch,
            totals: NeoBusTotals::default(),
            waits: VecDeque::new(),
            irqs: VecDeque::new(),
            mailbox: VecDeque::new(),
            watchdog: VecDeque::new(),
            dma: VecDeque::new(),
            sectors: VecDeque::new(),
            dropped: [0; 5],
            next: [0; 5],
            gaps: 0,
            anchored: false,
            live: Live::default(),
        }
    }

    /// Clear the records and totals. What is open still closes.
    pub(crate) fn clear(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.totals = NeoBusTotals::default();
        self.waits.clear();
        self.irqs.clear();
        self.mailbox.clear();
        self.watchdog.clear();
        self.dma.clear();
        self.dropped = [0; 5];
        self.next = [0; 5];
        self.gaps = 0;
    }

    /// The timeline was replaced (a load, a rewind): records and the open state go.
    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch);
        self.live = Live::default();
        self.sectors.clear();
        self.anchored = false;
    }

    /// A run starts where the previous one did not end. The first call after enabling
    /// anchors the log and is not a gap.
    pub(crate) fn gap(&mut self) {
        if self.anchored {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.live = Live::default();
        self.sectors.clear();
        self.anchored = true;
    }

    fn source(master: u8) -> SourceId {
        if master == 0 { M68K } else { Z80 }
    }

    fn seq(&mut self, ring: usize) -> u64 {
        let seq = self.next[ring];
        self.next[ring] = seq.wrapping_add(1);
        seq
    }

    fn wait(&mut self, master: u8, cause: NeoWaitCause, request: u64, grant: u64) {
        let ticks = grant.saturating_sub(request);
        if master == 0 {
            self.totals.m68k.add(cause, ticks);
        } else {
            self.totals.z80.add(cause, ticks);
        }
        let record = NeoWait {
            seq: self.seq(WAITS),
            source: Self::source(master),
            cause,
            wait_ticks: ticks,
            request_edge: request,
            grant_edge: grant,
            at: (self.time)(grant),
        };
        push(&mut self.waits, &mut self.dropped[WAITS], record);
    }

    /// Close the open interrupt interval at `at`.
    fn end_irq(&mut self, at: u64, outcome: NeoIrqOutcome, vector: Option<u8>) {
        let Some((level, sources, since)) = self.live.ipl.take() else {
            return;
        };
        match outcome {
            NeoIrqOutcome::Accepted => self.totals.irqs_accepted += 1,
            NeoIrqOutcome::Withdrawn => self.totals.irqs_withdrawn += 1,
            NeoIrqOutcome::Preempted => self.totals.irqs_preempted += 1,
        }
        let record = NeoIrq {
            seq: self.seq(IRQS),
            level,
            sources,
            asserted_at: (self.time)(since),
            ended_at: (self.time)(at),
            latency_ticks: at.saturating_sub(since),
            outcome,
            vector,
        };
        push(&mut self.irqs, &mut self.dropped[IRQS], record);
    }

    /// The newest buffered sector whose block covers the buffer address `byte`. `None` when
    /// none does, and when the newest to cover it is a CD-DA block.
    fn sector_at(&self, byte: u16) -> Option<u32> {
        self.sectors
            .iter()
            .rev()
            .find_map(|&(position, lba)| {
                let offset = u32::from(byte.wrapping_sub(position.wrapping_sub(SYNC)));
                (offset < SECTOR_BLOCK).then_some(lba)
            })
            .flatten()
    }

    /// Record a program DMA start and open its hold for pairing.
    #[allow(clippy::too_many_arguments)] // The fact's own fields.
    fn cd_dma(
        &mut self,
        outcome: NeoDmaOutcome,
        mode: Option<top_core::NeoDmaMode>,
        target: Option<top_core::NeoDmaTarget>,
        source: NeoDmaSource,
        destination: u32,
        programmed: u32,
        words: u32,
        release: u64,
        at: u64,
    ) {
        // A hold that ended before this start with no parked cycle reported charged nobody.
        if self.live.dma_open.is_some_and(|(_, open)| open <= at) {
            self.close_dma(0);
        }
        let applied = outcome == NeoDmaOutcome::Applied;
        let (source_lba, source_last_lba) = match source {
            NeoDmaSource::Decoder { dac, .. } if applied && words != 0 => {
                // One decoder word per iteration: the last byte read is `2 * words - 1` on.
                let [lo, hi, ..] = (u64::from(words) * 2 - 1).to_le_bytes();
                let last = dac.wrapping_add(u16::from_le_bytes([lo, hi]));
                (self.sector_at(dac), self.sector_at(last))
            }
            _ => (None, None),
        };
        let hold_ticks = release.saturating_sub(at);
        let record = NeoDma {
            seq: self.seq(DMA),
            outcome,
            mode,
            target,
            source,
            source_lba,
            source_last_lba,
            destination,
            programmed,
            words,
            at: (self.time)(at),
            release_edge: release,
            hold_ticks,
            parked_ticks: None,
        };
        let totals = &mut self.totals.dma;
        if applied {
            totals.transfers += 1;
            totals.stored_words += record.stored_words();
            totals.hold_ticks = totals.hold_ticks.saturating_add(hold_ticks);
            totals.longest_hold_ticks = totals.longest_hold_ticks.max(hold_ticks);
            if matches!(source, NeoDmaSource::Decoder { .. }) {
                totals.from_decoder += 1;
                totals.unattributed += u64::from(source_lba.is_none());
            }
            self.live.dma_open = Some((record.seq, release));
        } else {
            totals.rejected += 1;
            self.live.dma_open = None;
        }
        push(&mut self.dma, &mut self.dropped[DMA], record);
    }

    /// Settle the open program DMA record's contention. `parked` is the 68000's wait.
    fn close_dma(&mut self, parked: u64) {
        let Some((seq, _)) = self.live.dma_open.take() else {
            return;
        };
        let totals = &mut self.totals.dma;
        totals.parked_ticks = totals.parked_ticks.saturating_add(parked);
        totals.contended += u64::from(parked != 0);
        if let Some(record) = self.dma.iter_mut().rev().find(|record| record.seq == seq) {
            record.parked_ticks = Some(parked);
        }
    }

    fn mail(&mut self, producer: Option<NeoGeoProducerPc>, at: u64, kind: NeoMailboxKind) {
        let record = NeoMailbox {
            producer,
            seq: self.seq(MAILBOX),
            at: (self.time)(at),
            kind,
        };
        push(&mut self.mailbox, &mut self.dropped[MAILBOX], record);
    }

    fn dog(&mut self, producer: Option<NeoGeoProducerPc>, at: u64, kind: NeoWatchdogKind) {
        let record = NeoWatchdog {
            producer,
            seq: self.seq(WATCHDOG),
            at: (self.time)(at),
            kind,
        };
        push(&mut self.watchdog, &mut self.dropped[WATCHDOG], record);
    }

    /// Fold the facts of one retained run. Facts at or after `cut` belong to the next run.
    #[cfg(test)]
    fn fold(&mut self, events: &[NeoBusEvent], cut: u64) {
        self.fold_with_pcs(events, cut, &[]);
    }

    pub(crate) fn fold_with_pcs(
        &mut self,
        events: &[NeoBusEvent],
        cut: u64,
        pcs: &[Option<NeoGeoProducerPc>],
    ) {
        for (i, event) in events
            .iter()
            .enumerate()
            .filter(|(_, event)| event.at() < cut)
        {
            self.record(*event, pcs.get(i).copied().flatten());
        }
        // A hold that ended before the cut with no parked cycle charged the 68000 nothing:
        // the wait fact sits at the release edge, which this fold has seen.
        if self.live.dma_open.is_some_and(|(_, release)| release < cut) {
            self.close_dma(0);
        }
        self.live.cut = cut;
    }

    #[allow(clippy::too_many_lines)] // One match over the family's facts.
    fn record(&mut self, event: NeoBusEvent, producer: Option<NeoGeoProducerPc>) {
        match event {
            NeoBusEvent::Wait {
                master,
                cause,
                request,
                grant,
            } => {
                let cause = cause_of(cause);
                self.wait(master, cause, request, grant);
                if master == 0
                    && cause == NeoWaitCause::DmaHold
                    && self
                        .live
                        .dma_open
                        .is_some_and(|(_, release)| release == grant)
                {
                    self.close_dma(grant.saturating_sub(request));
                }
            }
            NeoBusEvent::SoundBus { held: true, at } => {
                self.live.sound_bus_since.get_or_insert(at);
            }
            NeoBusEvent::SoundBus { held: false, at } => {
                if let Some(since) = self.live.sound_bus_since.take() {
                    self.wait(1, NeoWaitCause::SoundBusHold, since, at);
                }
            }
            NeoBusEvent::Ipl { level, sources, at } => {
                if let Some((open, ..)) = self.live.ipl {
                    let outcome = if level > open {
                        NeoIrqOutcome::Preempted
                    } else {
                        NeoIrqOutcome::Withdrawn
                    };
                    self.end_irq(at, outcome, None);
                }
                if level > 0 {
                    self.totals.irqs_asserted += 1;
                    self.live.ipl = Some((level, sources, at));
                }
            }
            NeoBusEvent::IrqAccept { level, vector, at } => match (self.live.ipl, vector) {
                (Some((open, ..)), Some(_)) if open == level => {
                    self.end_irq(at, NeoIrqOutcome::Accepted, vector);
                }
                _ => self.totals.irq_accepts_unmatched += 1,
            },
            NeoBusEvent::CommandPost { value, nmi, at } => {
                let dropped = self.live.unread_command.replace((value, at)).is_some();
                self.totals.commands_posted += 1;
                self.totals.commands_dropped += u64::from(dropped);
                self.totals.nmis_raised += u64::from(nmi);
                self.mail(
                    producer,
                    at,
                    NeoMailboxKind::CommandPosted {
                        value,
                        nmi,
                        dropped,
                    },
                );
            }
            NeoBusEvent::CommandRead { value, at } => {
                if let Some((_, written)) = self.live.unread_command.take() {
                    self.totals.commands_read += 1;
                    self.mail(
                        producer,
                        at,
                        NeoMailboxKind::CommandRead {
                            value,
                            delay_ticks: Some(at.saturating_sub(written)),
                        },
                    );
                } else {
                    self.totals.command_polls += 1;
                }
            }
            NeoBusEvent::ReplyPost { value, at } => {
                let dropped = self.live.unread_reply.replace((value, at)).is_some();
                self.totals.replies_posted += 1;
                self.totals.replies_dropped += u64::from(dropped);
                self.mail(producer, at, NeoMailboxKind::ReplyPosted { value, dropped });
            }
            NeoBusEvent::ReplyRead { value, at } => {
                if let Some((_, written)) = self.live.unread_reply.take() {
                    self.totals.replies_read += 1;
                    self.mail(
                        producer,
                        at,
                        NeoMailboxKind::ReplyRead {
                            value,
                            delay_ticks: Some(at.saturating_sub(written)),
                        },
                    );
                } else {
                    self.totals.reply_polls += 1;
                }
            }
            NeoBusEvent::NmiGate { enabled, at } => {
                if self.live.nmi_enabled.replace(enabled) != Some(enabled) {
                    self.mail(producer, at, NeoMailboxKind::NmiGate { enabled });
                }
            }
            NeoBusEvent::WatchdogKick { at } => {
                let gap = self
                    .live
                    .last_kick
                    .replace(at)
                    .map(|last| at.saturating_sub(last));
                self.totals.watchdog_kicks += 1;
                if let Some(gap) = gap {
                    self.totals.longest_kick_gap_ticks =
                        self.totals.longest_kick_gap_ticks.max(gap);
                }
                self.dog(producer, at, NeoWatchdogKind::Kick { gap_ticks: gap });
            }
            NeoBusEvent::WatchdogArm { armed, at } => {
                // Arming clears the elapsed count, as a kick does.
                if armed {
                    self.live.last_kick = Some(at);
                }
                if self.live.watchdog_armed.replace(armed) != Some(armed) {
                    self.dog(
                        producer,
                        at,
                        if armed {
                            NeoWatchdogKind::Armed
                        } else {
                            NeoWatchdogKind::Disarmed
                        },
                    );
                }
            }
            NeoBusEvent::CdDma {
                outcome,
                mode,
                target,
                source,
                destination,
                programmed,
                words,
                release,
                at,
            } => self.cd_dma(
                outcome,
                mode,
                target,
                source,
                destination,
                programmed,
                words,
                release,
                at,
            ),
            NeoBusEvent::CdSectorBuffered { lba, position, .. } => {
                self.totals.dma.sectors_buffered += 1;
                if self.sectors.len() >= SECTORS {
                    self.sectors.pop_front();
                }
                self.sectors.push_back((position, lba));
            }
            // The event viewer's facts (T-NEO-DBG4): the bus panel has nothing to pair.
            NeoBusEvent::LspcWrite { .. }
            | NeoBusEvent::PaletteWrite { .. }
            | NeoBusEvent::NmiRaised { .. }
            | NeoBusEvent::NmiAccepted { .. }
            | NeoBusEvent::CommandClear { .. }
            | NeoBusEvent::SoundReset { .. }
            | NeoBusEvent::YmWrite { .. }
            | NeoBusEvent::Dma { .. }
            | NeoBusEvent::CdSector { .. } => {}
            NeoBusEvent::Reset { cause, at } => {
                // The pins, the latches and the sound-bus request restart.
                self.live.dma_open = None;
                self.sectors.clear();
                self.end_irq(at, NeoIrqOutcome::Withdrawn, None);
                self.live.sound_bus_since = None;
                self.live.unread_command = None;
                self.live.unread_reply = None;
                self.live.nmi_enabled = None;
                match cause {
                    NeoResetCause::Watchdog => {
                        self.totals.watchdog_resets += 1;
                        self.live.last_kick = Some(at);
                        self.dog(producer, at, NeoWatchdogKind::Reset);
                    }
                    NeoResetCause::Host => {
                        self.totals.host_resets += 1;
                        self.live.last_kick = None;
                    }
                }
            }
        }
    }

    pub(crate) fn view(&self) -> NeoBusView {
        let live = &self.live;
        let time = self.time;
        NeoBusView {
            enabled: true,
            profile: Some(self.profile),
            totals: self.totals,
            snapshot: NeoBusSnapshot {
                pending_irq: live.ipl.map(|(level, sources, since)| NeoPendingIrq {
                    level,
                    sources,
                    asserted_at: time(since),
                }),
                sound_bus_held: live.sound_bus_since.is_some(),
                sound_bus_held_since: live.sound_bus_since.map(time),
                unread_command: live.unread_command.map(|(v, at)| (v, time(at))),
                unread_reply: live.unread_reply.map(|(v, at)| (v, time(at))),
                nmi_enabled: live.nmi_enabled,
                watchdog_armed: live.watchdog_armed,
                last_kick: live.last_kick.map(time),
                dma_hold_until: live
                    .dma_open
                    .filter(|&(_, release)| release > live.cut)
                    .map(|(_, release)| time(release)),
            },
            waits: self.waits.iter().copied().collect::<Vec<_>>(),
            irqs: self.irqs.iter().copied().collect(),
            mailbox: self.mailbox.iter().copied().collect(),
            watchdog: self.watchdog.iter().copied().collect(),
            dma: self.dma.iter().copied().collect(),
            gaps: self.gaps,
            dropped_waits: self.dropped[WAITS],
            dropped_irqs: self.dropped[IRQS],
            dropped_mailbox: self.dropped[MAILBOX],
            dropped_watchdog: self.dropped[WATCHDOG],
            dropped_dma: self.dropped[DMA],
            epoch: self.epoch,
        }
    }
}

const fn cause_of(cause: top_core::NeoWaitCause) -> NeoWaitCause {
    match cause {
        top_core::NeoWaitCause::SoundBusHold => NeoWaitCause::SoundBusHold,
        // `DmaHold`, and any cause a later board adds until the panel names it.
        _ => NeoWaitCause::DmaHold,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: NeoBusProfile = NeoBusProfile {
        board: "test board",
        watchdog_period_ticks: 1_000,
        dma_hold: true,
        sound_bus_request: true,
    };

    fn log() -> NeoBusLog {
        NeoBusLog::new(PROFILE, Time::ngcd, 0)
    }

    fn fold(log: &mut NeoBusLog, events: &[NeoBusEvent]) {
        log.fold(events, u64::MAX);
    }

    #[test]
    fn interrupt_latency_runs_from_the_pins_to_the_acknowledge() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::Ipl {
                    level: 1,
                    sources: 1,
                    at: 100,
                },
                NeoBusEvent::IrqAccept {
                    level: 1,
                    vector: Some(0x1a),
                    at: 160,
                },
                // The acknowledge cleared the request: the pins fall at the same tick.
                NeoBusEvent::Ipl {
                    level: 0,
                    sources: 0,
                    at: 160,
                },
            ],
        );
        let view = log.view();
        assert_eq!(view.irqs.len(), 1);
        let irq = view.irqs[0];
        assert_eq!((irq.level, irq.sources, irq.latency_ticks), (1, 1, 60));
        assert_eq!(irq.outcome, NeoIrqOutcome::Accepted);
        assert_eq!(irq.vector, Some(0x1a));
        assert_eq!(view.totals.irqs_asserted, 1);
        assert_eq!(view.totals.irqs_accepted, 1);
        assert_eq!(view.totals.irq_accepts_unmatched, 0);
        assert!(view.snapshot.pending_irq.is_none());
    }

    #[test]
    fn a_higher_level_preempts_and_a_software_acknowledge_withdraws() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::Ipl {
                    level: 1,
                    sources: 1,
                    at: 10,
                },
                NeoBusEvent::Ipl {
                    level: 3,
                    sources: 3,
                    at: 20,
                },
                NeoBusEvent::Ipl {
                    level: 0,
                    sources: 0,
                    at: 50,
                },
            ],
        );
        let view = log.view();
        assert_eq!(view.irqs.len(), 2);
        assert_eq!(view.irqs[0].outcome, NeoIrqOutcome::Preempted);
        assert_eq!(view.irqs[0].latency_ticks, 10);
        assert_eq!(view.irqs[1].outcome, NeoIrqOutcome::Withdrawn);
        assert_eq!(view.irqs[1].level, 3);
        assert_eq!(view.irqs[1].latency_ticks, 30);
        assert_eq!(view.totals.irqs_asserted, 2);
        assert_eq!(view.totals.irqs_preempted, 1);
        assert_eq!(view.totals.irqs_withdrawn, 1);
    }

    #[test]
    fn an_acknowledge_with_nothing_open_or_without_a_vector_is_unmatched() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::IrqAccept {
                    level: 2,
                    vector: Some(0x15),
                    at: 5,
                },
                NeoBusEvent::Ipl {
                    level: 2,
                    sources: 0x20,
                    at: 10,
                },
                NeoBusEvent::IrqAccept {
                    level: 2,
                    vector: None,
                    at: 12,
                },
                NeoBusEvent::IrqAccept {
                    level: 3,
                    vector: Some(0x19),
                    at: 13,
                },
            ],
        );
        let view = log.view();
        assert_eq!(view.totals.irq_accepts_unmatched, 3);
        assert!(view.irqs.is_empty());
        assert_eq!(view.snapshot.pending_irq.map(|p| p.level), Some(2));
    }

    #[test]
    fn mailbox_pairs_writes_with_reads_and_counts_drops_and_polls() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::CommandRead { value: 0, at: 1 },
                NeoBusEvent::CommandPost {
                    value: 7,
                    nmi: true,
                    at: 10,
                },
                NeoBusEvent::CommandPost {
                    value: 8,
                    nmi: false,
                    at: 20,
                },
                NeoBusEvent::CommandRead { value: 8, at: 35 },
                NeoBusEvent::CommandRead { value: 8, at: 40 },
                NeoBusEvent::ReplyPost { value: 1, at: 50 },
                NeoBusEvent::ReplyPost { value: 2, at: 60 },
                NeoBusEvent::ReplyRead { value: 2, at: 90 },
                NeoBusEvent::ReplyRead { value: 2, at: 95 },
            ],
        );
        let view = log.view();
        let t = view.totals;
        assert_eq!(
            (t.commands_posted, t.commands_read, t.commands_dropped),
            (2, 1, 1)
        );
        assert_eq!((t.command_polls, t.nmis_raised), (2, 1));
        assert_eq!(
            (t.replies_posted, t.replies_read, t.replies_dropped),
            (2, 1, 1)
        );
        assert_eq!(t.reply_polls, 1);
        let kinds: Vec<_> = view.mailbox.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                NeoMailboxKind::CommandPosted {
                    value: 7,
                    nmi: true,
                    dropped: false
                },
                NeoMailboxKind::CommandPosted {
                    value: 8,
                    nmi: false,
                    dropped: true
                },
                NeoMailboxKind::CommandRead {
                    value: 8,
                    delay_ticks: Some(15)
                },
                NeoMailboxKind::ReplyPosted {
                    value: 1,
                    dropped: false
                },
                NeoMailboxKind::ReplyPosted {
                    value: 2,
                    dropped: true
                },
                NeoMailboxKind::ReplyRead {
                    value: 2,
                    delay_ticks: Some(30)
                },
            ]
        );
        assert!(view.snapshot.unread_command.is_none());
    }

    #[test]
    fn the_z80_wait_is_the_sound_bus_hold_and_the_dma_wait_is_the_parked_cycle() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::SoundBus {
                    held: true,
                    at: 100,
                },
                NeoBusEvent::Wait {
                    master: 0,
                    cause: top_core::NeoWaitCause::DmaHold,
                    request: 120,
                    grant: 180,
                },
                NeoBusEvent::SoundBus {
                    held: true,
                    at: 130,
                },
                NeoBusEvent::SoundBus {
                    held: false,
                    at: 400,
                },
                NeoBusEvent::SoundBus {
                    held: false,
                    at: 410,
                },
            ],
        );
        let view = log.view();
        assert_eq!(view.totals.m68k.dma_hold_ticks, 60);
        assert_eq!(view.totals.z80.sound_bus_hold_ticks, 300);
        assert_eq!(view.totals.z80.waits, 1);
        assert_eq!(view.waits.len(), 2);
        for wait in &view.waits {
            assert_eq!(wait.grant_edge - wait.request_edge, wait.wait_ticks);
        }
        assert!(!view.snapshot.sound_bus_held);
    }

    #[test]
    fn kick_gaps_run_from_the_previous_kick_or_the_arming_write() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::WatchdogKick { at: 5 },
                NeoBusEvent::WatchdogArm {
                    armed: true,
                    at: 10,
                },
                NeoBusEvent::WatchdogKick { at: 40 },
                NeoBusEvent::WatchdogKick { at: 100 },
                NeoBusEvent::Reset {
                    cause: NeoResetCause::Watchdog,
                    at: 200,
                },
                NeoBusEvent::WatchdogKick { at: 230 },
            ],
        );
        let view = log.view();
        let gaps: Vec<_> = view
            .watchdog
            .iter()
            .filter_map(|w| match w.kind {
                NeoWatchdogKind::Kick { gap_ticks } => Some(gap_ticks),
                _ => None,
            })
            .collect();
        assert_eq!(gaps, [None, Some(30), Some(60), Some(30)]);
        assert_eq!(view.totals.longest_kick_gap_ticks, 60);
        assert_eq!(view.totals.watchdog_kicks, 4);
        assert_eq!(view.totals.watchdog_resets, 1);
    }

    #[test]
    fn a_reset_closes_what_was_open() {
        let mut log = log();
        fold(
            &mut log,
            &[
                NeoBusEvent::Ipl {
                    level: 1,
                    sources: 1,
                    at: 10,
                },
                NeoBusEvent::SoundBus { held: true, at: 12 },
                NeoBusEvent::CommandPost {
                    value: 1,
                    nmi: false,
                    at: 14,
                },
                NeoBusEvent::Reset {
                    cause: NeoResetCause::Host,
                    at: 30,
                },
            ],
        );
        let view = log.view();
        assert_eq!(view.irqs.len(), 1);
        assert_eq!(view.irqs[0].outcome, NeoIrqOutcome::Withdrawn);
        assert_eq!(view.irqs[0].latency_ticks, 20);
        assert!(!view.snapshot.sound_bus_held);
        assert!(view.snapshot.unread_command.is_none());
        assert_eq!(view.totals.host_resets, 1);
        // A host reset is not a watchdog event.
        assert!(view.watchdog.is_empty());
    }

    #[test]
    fn facts_at_or_after_the_retained_cut_wait_for_the_next_run() {
        let mut log = log();
        let events = [
            NeoBusEvent::CommandPost {
                value: 1,
                nmi: false,
                at: 9,
            },
            NeoBusEvent::CommandPost {
                value: 2,
                nmi: false,
                at: 10,
            },
        ];
        log.fold(&events, 10);
        assert_eq!(log.view().totals.commands_posted, 1);
        log.fold(&events[1..], 20);
        assert_eq!(log.view().totals.commands_posted, 2);
    }

    #[test]
    fn a_gap_drops_the_open_state_and_the_first_one_only_anchors() {
        let mut log = log();
        log.gap();
        assert_eq!(log.view().gaps, 0);
        fold(
            &mut log,
            &[NeoBusEvent::Ipl {
                level: 1,
                sources: 1,
                at: 1,
            }],
        );
        log.gap();
        let view = log.view();
        assert_eq!(view.gaps, 1);
        assert!(view.snapshot.pending_irq.is_none());
        // A clear keeps what is open; a discontinuity drops it and the anchor.
        fold(
            &mut log,
            &[NeoBusEvent::Ipl {
                level: 2,
                sources: 2,
                at: 5,
            }],
        );
        log.clear(7);
        assert!(log.view().snapshot.pending_irq.is_some());
        assert_eq!(log.view().epoch, 7);
        log.discontinuity(8);
        assert!(log.view().snapshot.pending_irq.is_none());
        log.gap();
        assert_eq!(log.view().gaps, 0);
    }

    #[test]
    fn rings_evict_the_oldest_and_totals_keep_counting() {
        let mut log = log();
        let events: Vec<_> = (0..300u64)
            .map(|i| NeoBusEvent::WatchdogKick { at: i * 10 })
            .collect();
        fold(&mut log, &events);
        let view = log.view();
        assert_eq!(view.watchdog.len(), MAX_NEO_BUS_RECORDS);
        assert_eq!(view.dropped_watchdog, 44);
        assert_eq!(view.totals.watchdog_kicks, 300);
        assert_eq!(view.watchdog[0].seq, 44);
    }

    fn buffered(lba: u32, position: u16, at: u64) -> NeoBusEvent {
        NeoBusEvent::CdSectorBuffered {
            lba: Some(lba),
            position,
            at,
        }
    }

    fn decoder_dma(dac: u16, words: u32, release: u64, at: u64) -> NeoBusEvent {
        NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            mode: Some(top_core::NeoDmaMode::DecoderCopy),
            target: Some(top_core::NeoDmaTarget::Program),
            source: NeoDmaSource::Decoder { dac, dbc: 2047 },
            destination: 0x800,
            programmed: words,
            words,
            release,
            at,
        }
    }

    fn dma_wait(request: u64, grant: u64) -> NeoBusEvent {
        NeoBusEvent::Wait {
            master: 0,
            cause: top_core::NeoWaitCause::DmaHold,
            request,
            grant,
        }
    }

    #[test]
    fn a_decoder_dma_names_its_sectors_and_the_wait_it_cost() {
        let mut log = log();
        // The sector block spans 12 bytes of sync before the header position.
        log.fold(
            &[
                buffered(100, 0x0100, 10),
                buffered(101, 0x0100 + 2352, 20),
                decoder_dma(0x0104, 1024, 5_000, 100),
                dma_wait(2_000, 5_000),
                // The second read starts in sector 100's tail and ends in sector 101.
                decoder_dma(0x0a1c, 8, 6_000, 5_500),
            ],
            5_800,
        );
        let view = log.view();
        assert_eq!(view.dma.len(), 2);
        let first = view.dma[0];
        assert_eq!(
            (first.source_lba, first.source_last_lba),
            (Some(100), Some(100))
        );
        assert_eq!(first.hold_ticks, 4_900);
        assert_eq!(first.parked_ticks, Some(3_000));
        assert_eq!(first.stored_words(), 1024);
        assert_eq!(first.destination, 0x800);
        let second = view.dma[1];
        assert_eq!(
            (second.source_lba, second.source_last_lba),
            (Some(100), Some(101))
        );
        // The second hold has no wait yet: still open at the cut.
        assert_eq!(second.parked_ticks, None);
        let t = view.totals.dma;
        assert_eq!((t.transfers, t.from_decoder, t.rejected), (2, 2, 0));
        assert_eq!(t.stored_words, 1024 + 8);
        assert_eq!(t.hold_ticks, 4_900 + 500);
        assert_eq!(t.longest_hold_ticks, 4_900);
        assert_eq!((t.parked_ticks, t.contended), (3_000, 1));
        assert_eq!((t.sectors_buffered, t.unattributed), (2, 0));
        // The DMA wait itself is still a wait of the 68000.
        assert_eq!(view.totals.m68k.dma_hold_ticks, 3_000);
    }

    #[test]
    fn a_hold_open_at_the_cut_owns_the_bus_and_closes_with_zero_past_it() {
        let mut log = log();
        let dma = NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            mode: Some(top_core::NeoDmaMode::Fill),
            target: Some(top_core::NeoDmaTarget::Sprite),
            source: NeoDmaSource::Generated,
            destination: 0xe0_0000,
            programmed: 4,
            words: 4,
            release: 500,
            at: 100,
        };
        log.fold(&[dma], 300);
        let view = log.view();
        assert_eq!(view.snapshot.dma_hold_until.map(|t| t.edge), Some(500));
        assert_eq!(view.dma[0].parked_ticks, None);
        assert_eq!(view.totals.dma.hold_ticks, 400);
        // Past the release, with no parked cycle reported, the 68000 lost nothing.
        log.fold(&[], 600);
        let view = log.view();
        assert!(view.snapshot.dma_hold_until.is_none());
        assert_eq!(view.dma[0].parked_ticks, Some(0));
        assert_eq!(view.totals.dma.contended, 0);
        assert_eq!(view.dma[0].source_lba, None);
        assert_eq!(view.totals.dma.unattributed, 0);
    }

    #[test]
    fn a_wait_that_does_not_end_at_the_release_is_not_paired() {
        let mut log = log();
        log.fold(
            &[
                decoder_dma(0x0000, 4, 500, 100),
                // A DMA-hold wait from before the start, and the Z80's wait.
                dma_wait(50, 90),
                NeoBusEvent::Wait {
                    master: 1,
                    cause: top_core::NeoWaitCause::SoundBusHold,
                    request: 100,
                    grant: 500,
                },
            ],
            300,
        );
        assert_eq!(log.view().dma[0].parked_ticks, None);
        log.fold(&[dma_wait(450, 500)], 600);
        assert_eq!(log.view().dma[0].parked_ticks, Some(50));
    }

    #[test]
    fn a_gap_a_reset_or_a_cd_da_block_leaves_the_sector_unknown() {
        let read = decoder_dma(0x0104, 16, 900, 800);
        // Observation lost continuity after the sector arrived.
        let mut log = log();
        fold(&mut log, &[buffered(100, 0x0100, 10)]);
        log.gap();
        fold(&mut log, &[read]);
        let view = log.view();
        assert_eq!(view.dma[0].source_lba, None);
        assert_eq!(view.totals.dma.unattributed, 1);
        // A board reset empties the decoder's buffer.
        let mut log = self::log();
        fold(
            &mut log,
            &[
                buffered(100, 0x0100, 10),
                NeoBusEvent::Reset {
                    cause: NeoResetCause::Host,
                    at: 20,
                },
                read,
            ],
        );
        assert_eq!(log.view().dma[0].source_lba, None);
        // A CD-DA block overwrote the sector.
        let mut log = self::log();
        fold(
            &mut log,
            &[
                buffered(100, 0x0100, 10),
                NeoBusEvent::CdSectorBuffered {
                    lba: None,
                    position: 0x0100,
                    at: 20,
                },
                read,
            ],
        );
        assert_eq!(log.view().dma[0].source_lba, None);
        assert_eq!(log.view().totals.dma.sectors_buffered, 2);
    }

    #[test]
    fn a_next_start_closes_the_previous_hold_that_parked_nothing() {
        let mut log = log();
        fold(
            &mut log,
            &[decoder_dma(0, 4, 500, 100), decoder_dma(0, 4, 900, 600)],
        );
        let view = log.view();
        assert_eq!(view.dma[0].parked_ticks, Some(0));
        // The second hold ended before the cut with no wait: closed at the fold's end.
        assert_eq!(view.dma[1].parked_ticks, Some(0));
        assert_eq!(view.totals.dma.contended, 0);
    }

    #[test]
    fn a_start_that_stores_nothing_is_counted_and_holds_nothing() {
        let mut log = log();
        fold(
            &mut log,
            &[NeoBusEvent::CdDma {
                outcome: NeoDmaOutcome::Unarmed,
                mode: Some(top_core::NeoDmaMode::DecoderCopy),
                target: None,
                source: NeoDmaSource::Decoder { dac: 0, dbc: 0 },
                destination: 0x800,
                programmed: 3,
                words: 0,
                release: 40,
                at: 40,
            }],
        );
        let view = log.view();
        let t = view.totals.dma;
        assert_eq!(
            (t.transfers, t.rejected, t.from_decoder, t.hold_ticks),
            (0, 1, 0, 0)
        );
        assert_eq!(view.dma[0].hold_ticks, 0);
        assert_eq!(view.dma[0].parked_ticks, None);
        assert!(view.snapshot.dma_hold_until.is_none());
    }

    #[test]
    fn the_dma_ring_evicts_the_oldest_and_totals_keep_counting() {
        let mut log = log();
        let events: Vec<_> = (0..300u64)
            .map(|i| NeoBusEvent::CdDma {
                outcome: NeoDmaOutcome::ZeroCount,
                mode: None,
                target: None,
                source: NeoDmaSource::Generated,
                destination: 0,
                programmed: 0,
                words: 0,
                release: i * 10,
                at: i * 10,
            })
            .collect();
        fold(&mut log, &events);
        let view = log.view();
        assert_eq!(view.dma.len(), MAX_NEO_BUS_RECORDS);
        assert_eq!(view.dropped_dma, 44);
        assert_eq!(view.totals.dma.rejected, 300);
        log.clear(1);
        assert!(log.view().dma.is_empty());
    }
}
