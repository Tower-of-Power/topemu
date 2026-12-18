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
//!
//! # Gaps
//!
//! Everything that needs the past (an open interval, an unread value, a held bus, the last
//! kick) is lost when continuity is: [`NeoBusLog::gap`] drops it and counts the gap. The
//! first observation after enabling is an anchor, not a gap. A record that would have
//! used the lost value reports `None` or is not made.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{NeoBusEvent, NeoResetCause};
use top_host_api::{
    MAX_NEO_BUS_RECORDS, NeoBusProfile, NeoBusSnapshot, NeoBusTotals, NeoBusView, NeoIrq,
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
}

pub(crate) struct NeoBusLog {
    profile: NeoBusProfile,
    time: fn(u64) -> Time,
    epoch: u64,
    totals: NeoBusTotals,
    waits: VecDeque<NeoWait>,
    irqs: VecDeque<NeoIrq>,
    mailbox: VecDeque<NeoMailbox>,
    watchdog: VecDeque<NeoWatchdog>,
    dropped: [u64; 4],
    next: [u64; 4],
    gaps: u64,
    anchored: bool,
    live: Live,
}

const WAITS: usize = 0;
const IRQS: usize = 1;
const MAILBOX: usize = 2;
const WATCHDOG: usize = 3;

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
            dropped: [0; 4],
            next: [0; 4],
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
        self.dropped = [0; 4];
        self.next = [0; 4];
        self.gaps = 0;
    }

    /// The timeline was replaced (a load, a rewind): records and the open state go.
    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch);
        self.live = Live::default();
        self.anchored = false;
    }

    /// A run starts where the previous one did not end. The first call after enabling
    /// anchors the log and is not a gap.
    pub(crate) fn gap(&mut self) {
        if self.anchored {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.live = Live::default();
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

    fn mail(&mut self, at: u64, kind: NeoMailboxKind) {
        let record = NeoMailbox {
            seq: self.seq(MAILBOX),
            at: (self.time)(at),
            kind,
        };
        push(&mut self.mailbox, &mut self.dropped[MAILBOX], record);
    }

    fn dog(&mut self, at: u64, kind: NeoWatchdogKind) {
        let record = NeoWatchdog {
            seq: self.seq(WATCHDOG),
            at: (self.time)(at),
            kind,
        };
        push(&mut self.watchdog, &mut self.dropped[WATCHDOG], record);
    }

    /// Fold the facts of one retained run. Facts at or after `cut` belong to the next run.
    pub(crate) fn fold(&mut self, events: &[NeoBusEvent], cut: u64) {
        for event in events.iter().filter(|event| event.at() < cut) {
            self.record(*event);
        }
    }

    #[allow(clippy::too_many_lines)] // One match over the family's facts.
    fn record(&mut self, event: NeoBusEvent) {
        match event {
            NeoBusEvent::Wait {
                master,
                cause,
                request,
                grant,
            } => self.wait(master, cause_of(cause), request, grant),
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
                self.mail(at, NeoMailboxKind::ReplyPosted { value, dropped });
            }
            NeoBusEvent::ReplyRead { value, at } => {
                if let Some((_, written)) = self.live.unread_reply.take() {
                    self.totals.replies_read += 1;
                    self.mail(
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
                    self.mail(at, NeoMailboxKind::NmiGate { enabled });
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
                self.dog(at, NeoWatchdogKind::Kick { gap_ticks: gap });
            }
            NeoBusEvent::WatchdogArm { armed, at } => {
                // Arming clears the elapsed count, as a kick does.
                if armed {
                    self.live.last_kick = Some(at);
                }
                if self.live.watchdog_armed.replace(armed) != Some(armed) {
                    self.dog(
                        at,
                        if armed {
                            NeoWatchdogKind::Armed
                        } else {
                            NeoWatchdogKind::Disarmed
                        },
                    );
                }
            }
            // The event viewer's facts (T-NEO-DBG4): the bus panel has nothing to pair.
            NeoBusEvent::LspcWrite { .. }
            | NeoBusEvent::PaletteWrite { .. }
            | NeoBusEvent::YmWrite { .. }
            | NeoBusEvent::Dma { .. }
            | NeoBusEvent::CdSector { .. } => {}
            NeoBusEvent::Reset { cause, at } => {
                // The pins, the latches and the sound-bus request restart.
                self.end_irq(at, NeoIrqOutcome::Withdrawn, None);
                self.live.sound_bus_since = None;
                self.live.unread_command = None;
                self.live.unread_reply = None;
                self.live.nmi_enabled = None;
                match cause {
                    NeoResetCause::Watchdog => {
                        self.totals.watchdog_resets += 1;
                        self.live.last_kick = Some(at);
                        self.dog(at, NeoWatchdogKind::Reset);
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
            },
            waits: self.waits.iter().copied().collect::<Vec<_>>(),
            irqs: self.irqs.iter().copied().collect(),
            mailbox: self.mailbox.iter().copied().collect(),
            watchdog: self.watchdog.iter().copied().collect(),
            gaps: self.gaps,
            dropped_waits: self.dropped[WAITS],
            dropped_irqs: self.dropped[IRQS],
            dropped_mailbox: self.dropped[MAILBOX],
            dropped_watchdog: self.dropped[WATCHDOG],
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
}
