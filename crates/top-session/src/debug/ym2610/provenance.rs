// SPDX-License-Identifier: MPL-2.0
//! Join committed sound strobes in board order. Only the provisional prefix
//! participates in observer rewind. All latch and ring changes happen after
//! retention, with CD opcode generations resolved from that same prefix.
//!
//! The cartridge link can raise an edge long after a post, or overwrite the
//! latch without another edge. CD can raise several before one acceptance.
//! Match the hardware edge ID independently of the mailbox consumed later.
//! See `crates/top-neogeo/src/link.rs:62-136`, `crates/top-core/src/ngcd/board.rs:1069-1082`,
//! `crates/top-z80/src/engine.rs:1566-1590` and `crates/top-opnb/src/lib.rs:1799-1806,1844-1854`.

use super::BoardMeta;
use crate::{neogeo::mapping::Shadow, ngcd::capture::Capture};
use alloc::{collections::VecDeque, vec::Vec};
use top_core::NeoBusEvent as Fact;
use top_host_api::{
    MAX_YM2610_PROVENANCE as CAPACITY, MAX_YM2610_PROVENANCE_PAGE as PAGE, NeoGeoProducerPc as Pc,
    Time, Ym2610Epoch as Epoch, Ym2610ProvenancePage as Page, Ym2610ProvenanceQuery as Query,
    Ym2610ProvenanceRow as Row, Ym2610ProvenanceStatus as Status, Ym2610SoundEvent as Event,
};

struct Sample {
    fact: Fact,
    origin: Option<(usize, u64, Pc)>,
}

// Only new edges compete for space here, never reply polls or YM writes.
const MAX_OUTSTANDING_NMIS: usize = 64;

struct Raised {
    edge: u64,
    tick: u64,
    epoch: Option<Epoch>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Mark {
    len: usize,
    lost: u64,
    first_loss: u64,
}

pub(crate) struct Log {
    pass: Vec<Sample>,
    mark: Mark,
    rows: VecDeque<Row>,
    outstanding: VecDeque<Raised>,
    status: Status,
    next: u64,
    gate: Option<bool>,
    reply: Option<(u64, u8, Option<Epoch>)>,
    selected: Option<(u8, u8)>,
}

impl Log {
    pub(crate) fn new(start: u64, gate: bool, selected: (u8, u8)) -> Self {
        Self {
            pass: Vec::new(),
            mark: Mark::default(),
            rows: VecDeque::new(),
            outstanding: VecDeque::new(),
            status: Status {
                recording: true,
                start,
                end: start,
                gaps: u64::from(start != 0),
                ..Status::default()
            },
            next: 1,
            gate: Some(gate),
            reply: None,
            selected: Some(selected),
        }
    }

    pub(crate) fn recording(&self) -> bool {
        self.status.recording
    }

    pub(crate) fn stop(&mut self, cut: u64) {
        if self.recording() {
            self.status.recording = false;
            self.status.end = cut;
            self.pass = Vec::new();
        }
    }

    pub(crate) fn mark(&self) -> Mark {
        self.mark
    }

    pub(crate) fn rewind(&mut self, mark: Mark) {
        self.mark = mark;
        self.pass.truncate(mark.len);
    }

    pub(crate) fn stage(&mut self, fact: Fact, shadow: Option<&Shadow>) {
        let cpu = match fact {
            Fact::CommandPost { .. } | Fact::ReplyRead { .. } => Some(0),
            Fact::CommandRead { .. }
            | Fact::CommandClear { .. }
            | Fact::ReplyPost { .. }
            | Fact::NmiGate { .. }
            | Fact::YmWrite { .. } => Some(1),
            Fact::Reset { .. }
            | Fact::SoundReset { .. }
            | Fact::NmiRaised { .. }
            | Fact::NmiAccepted { .. } => None,
            _ => return,
        };
        if self.pass.len() == CAPACITY * 2 {
            if self.mark.lost == 0 {
                self.mark.first_loss = fact.at();
            }
            self.mark.lost += 1;
            return;
        }
        let origin = cpu.and_then(|id| {
            let (start, pc) = shadow?.instruction(id)?;
            Some((id, start, pc))
        });
        self.pass.push(Sample { fact, origin });
        self.mark.len += 1;
    }

    pub(crate) fn finish(&mut self, cut: u64, retained: bool, cd: Option<&Capture>) {
        if retained {
            for index in 0..self.pass.len() {
                let sample = &self.pass[index];
                if sample.fact.at() >= cut {
                    continue;
                }
                let producer = sample.origin.map(|(cpu, start, mut pc)| {
                    if let Some(capture) = cd {
                        pc.mapping = capture.mapping(cpu, start);
                    }
                    pc
                });
                self.fold(sample.fact, producer);
            }
            if self.mark.lost != 0 && self.mark.first_loss < cut {
                self.status.lost += self.mark.lost;
                self.selected = None;
                self.gate = None;
                self.break_chain(self.mark.first_loss, Event::Gap);
            }
            self.status.end = cut;
        }
        self.rewind(Mark::default());
    }

    fn push(&mut self, tick: u64, producer: Option<Pc>, epoch: Option<Epoch>, event: Event) {
        if self.rows.len() == CAPACITY {
            self.rows.pop_front();
            self.status.evicted += 1;
        }
        self.rows.push_back(Row {
            sequence: self.next,
            tick,
            producer,
            epoch,
            event,
        });
        self.next += 1;
        self.status.retained = self.rows.len();
    }

    fn break_chain(&mut self, tick: u64, event: Event) {
        self.status.gaps += 1;
        self.status.active = None;
        self.outstanding.clear();
        self.reply = None;
        let pending = self.status.pending.take();
        self.push(tick, None, pending, event);
    }

    pub(crate) fn host(&mut self, tick: u64, command: Option<u8>) {
        if !self.recording() {
            return;
        }
        if let Some(value) = command {
            self.overwrite(tick);
            self.break_chain(tick, Event::HostCommand { value });
        } else {
            self.gate = Some(false);
            self.break_chain(tick, Event::Reset);
        }
    }

    fn overwrite(&mut self, tick: u64) {
        if let Some(old) = self.status.pending.take() {
            self.status.overwritten += 1;
            self.push(tick, None, Some(old), Event::Overwritten);
        }
    }

    // Another CD command can raise a newer edge between the input sample
    // and its commit. Never join acceptance to just the newest post.
    fn accepted(&mut self, edge: u64, sample: u64) -> Option<Epoch> {
        let index = self
            .outstanding
            .iter()
            .rposition(|rise| rise.edge == edge)?;
        if self.outstanding[index].tick >= sample {
            return None;
        }
        // The CPU has advanced past any earlier unsampled edges.
        let epoch = self.outstanding[index].epoch;
        self.outstanding.drain(..=index);
        epoch
    }

    fn fold(&mut self, fact: Fact, producer: Option<Pc>) {
        let tick = fact.at();
        let (epoch, event) = match fact {
            Fact::CommandPost { value, nmi, .. } => {
                self.overwrite(tick);
                self.status.disabled_posts += u64::from(self.gate == Some(false));
                let epoch = Epoch {
                    sequence: self.next,
                    command: value,
                };
                self.status.pending = Some(epoch);
                (
                    Some(epoch),
                    Event::Post {
                        nmi,
                        enabled: self.gate,
                    },
                )
            }
            Fact::CommandClear { port, .. } => (self.status.pending.take(), Event::Clear { port }),
            Fact::CommandRead { value, .. } => {
                let pending = self.status.pending.take();
                let epoch = pending.filter(|e| e.command == value);
                if epoch.is_none() {
                    self.status.unmatched_reads += 1;
                }
                // A poll of the already acknowledged latch cannot start an epoch.
                if pending.is_some() {
                    self.status.active = epoch;
                }
                (epoch, Event::Read { value })
            }
            Fact::NmiGate { enabled, .. } => {
                self.gate = Some(enabled);
                (self.status.pending, Event::Gate { enabled })
            }
            Fact::NmiRaised { edge, .. } => {
                if self.outstanding.len() == MAX_OUTSTANDING_NMIS {
                    self.outstanding.pop_front();
                }
                self.outstanding.push_back(Raised {
                    edge,
                    tick,
                    epoch: self.status.pending,
                });
                (self.status.pending, Event::Raised { edge })
            }
            Fact::NmiAccepted { edge, sample, .. } => {
                let epoch = self.accepted(edge, sample);
                self.status.unmatched_nmis += u64::from(epoch.is_none());
                (epoch, Event::Accepted { edge, sample })
            }
            Fact::ReplyPost { value, .. } => {
                self.reply = Some((self.next, value, self.status.active));
                (self.status.active, Event::Reply { value })
            }
            Fact::ReplyRead { value, .. } => {
                let source = self.reply.filter(|(_, byte, _)| *byte == value);
                (
                    source.and_then(|r| r.2),
                    Event::ReplyRead {
                        value,
                        reply: source.map(|r| r.0),
                    },
                )
            }
            Fact::YmWrite { port, value, .. } => (self.status.active, self.ym(port, value)),
            Fact::Reset { .. } | Fact::SoundReset { .. } => {
                if matches!(fact, Fact::Reset { .. }) {
                    self.selected = Some((0, 0));
                    self.gate = Some(false);
                } else if let Fact::SoundReset { enabled, .. } = fact {
                    self.gate = Some(enabled);
                }
                self.break_chain(tick, Event::Reset);
                return;
            }
            _ => return,
        };
        if !matches!(event, Event::Raised { .. } | Event::Accepted { .. })
            && producer.and_then(|pc| pc.mapping).is_none()
        {
            self.status.unqualified += 1;
        }
        self.push(tick, producer, epoch, event);
    }

    fn ym(&mut self, port: u8, value: u8) -> Event {
        let bank = port / 2;
        if port & 1 == 0 {
            self.selected = Some((bank, value));
            return Event::Select { bank, reg: value };
        }
        let Some((selected, reg)) = self.selected else {
            return Event::UnknownSelection { bank, value };
        };
        if selected != bank {
            return Event::IgnoredData { bank, value };
        }
        if self.status.active.is_none() {
            self.status.unmatched_writes += 1;
        }
        Event::Write { bank, reg, value }
    }
}

fn matches_query(row: &Row, q: &Query) -> bool {
    if row.sequence <= q.after
        || q.command
            .is_some_and(|byte| row.epoch.map(|e| e.command) != Some(byte))
        || q.epoch
            .is_some_and(|id| row.epoch.map(|e| e.sequence) != Some(id))
    {
        return false;
    }
    if q.writes_only || q.bank.is_some() || q.reg.is_some() {
        let Event::Write { bank, reg, .. } = row.event else {
            return false;
        };
        return q.bank.is_none_or(|b| bank == b) && q.reg.is_none_or(|r| reg == r);
    }
    true
}

impl BoardMeta {
    pub(crate) fn provenance(self, log: Option<&Log>, cut: Time, query: &Query) -> Page {
        let mut page = Page {
            cut,
            board_name: self.name,
            tick_hz: self.tick_hz,
            available: log.is_some(),
            status: Status::default(),
            oldest: None,
            rows: Vec::new(),
            more: false,
        };
        if let Some(log) = log {
            page.status = log.status;
            page.oldest = log.rows.front().map(|row| row.sequence);
            if query.limit != 0 {
                let mut rows = log
                    .rows
                    .iter()
                    .filter(|row| matches_query(row, query))
                    .skip(query.offset);
                page.rows
                    .extend(rows.by_ref().take(query.limit.min(PAGE)).copied());
                page.more = rows.next().is_some();
            }
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(at: u64, value: u8, nmi: bool) -> Fact {
        Fact::CommandPost { value, nmi, at }
    }

    fn data(at: u64) -> Fact {
        Fact::YmWrite {
            port: 1,
            value: 7,
            at,
        }
    }

    #[test]
    fn overwritten_edge_and_consumed_byte_have_independent_identities() {
        let mut log = Log::new(0, true, (0, 8));
        for fact in [
            post(1, 42, true),
            Fact::NmiRaised { edge: 1, at: 1 },
            post(2, 42, false),
            Fact::NmiAccepted {
                edge: 1,
                sample: 2,
                at: 3,
            },
            data(4),
            Fact::CommandRead { value: 42, at: 5 },
            Fact::ReplyPost { value: 12, at: 6 },
            post(7, 99, true),
            data(8),
            Fact::CommandRead { value: 99, at: 9 },
            Fact::ReplyRead { value: 12, at: 10 },
            data(11),
        ] {
            log.stage(fact, None);
        }
        log.finish(12, true, None);
        let epoch = |i: usize| log.rows[i].epoch.map(|e| e.sequence);
        assert_eq!(log.status.overwritten, 1);
        assert_eq!(log.rows[2].event, Event::Overwritten);
        assert_eq!(epoch(2), Some(1));
        assert_eq!(epoch(4), Some(1)); // acceptance of the original edge
        assert_eq!(epoch(5), None);
        assert_eq!(log.status.unmatched_writes, 1);
        assert_eq!(epoch(6), Some(4));
        assert_eq!(epoch(9), Some(4)); // a post alone cannot change the active command
        assert_eq!(epoch(11), Some(4)); // reply still belongs to the old command
        assert_eq!(epoch(12), Some(9));
    }

    #[test]
    fn reply_polls_cannot_evict_an_outstanding_nmi() {
        let mut log = Log::new(0, true, (0, 8));
        log.fold(post(1, 42, true), None);
        log.fold(Fact::NmiRaised { edge: 1, at: 1 }, None);
        let sample = CAPACITY as u64 + 2;
        for at in 2..sample {
            log.fold(Fact::ReplyRead { value: 0, at }, None);
        }
        assert_eq!(log.status.evicted, 2);
        assert_eq!(log.accepted(1, 1), None);
        log.fold(
            Fact::NmiAccepted {
                edge: 1,
                sample,
                at: sample + 1,
            },
            None,
        );
        assert_eq!(
            log.rows.back().unwrap().epoch,
            Some(Epoch {
                sequence: 1,
                command: 42
            })
        );
        assert_eq!(log.status.unmatched_nmis, 0);
        assert!(log.outstanding.is_empty());
    }

    #[test]
    fn acceptance_matches_the_sample_even_when_a_newer_edge_has_arrived() {
        let mut log = Log::new(0, true, (0, 8));
        for fact in [
            post(1, 10, true),
            Fact::NmiRaised { edge: 1, at: 1 },
            post(3, 20, true),
            Fact::NmiRaised { edge: 2, at: 3 },
            Fact::NmiAccepted {
                edge: 1,
                sample: 2,
                at: 4,
            },
            Fact::CommandRead { value: 20, at: 5 },
            data(6),
        ] {
            log.stage(fact, None);
        }
        log.finish(7, true, None);
        assert_eq!(log.rows[5].epoch.unwrap().command, 10);
        assert_eq!(log.rows[7].epoch.unwrap().command, 20);
    }

    #[test]
    fn gaps_clears_and_disabled_gate_never_create_consumption() {
        let mut log = Log::new(9, false, (0, 8));
        for fact in [
            Fact::CommandRead { value: 42, at: 10 },
            post(11, 42, false),
            Fact::CommandClear { port: 0xc0, at: 12 },
            Fact::CommandRead { value: 0, at: 13 },
            data(14),
            post(15, 42, false),
            Fact::NmiGate {
                enabled: true,
                at: 16,
            },
            Fact::NmiRaised { edge: 1, at: 16 },
            Fact::CommandRead { value: 42, at: 17 },
            Fact::SoundReset {
                enabled: false,
                at: 18,
            },
            data(19),
            post(20, 1, false),
        ] {
            log.stage(fact, None);
        }
        log.finish(21, true, None);
        assert_eq!(log.status.disabled_posts, 3);
        assert_eq!(log.status.unmatched_reads, 2);
        assert_eq!(log.status.unmatched_writes, 2);
        assert_eq!(log.status.gaps, 2);
        assert_eq!(log.rows[7].epoch, log.rows[5].epoch);
        assert_eq!(log.rows[8].epoch, log.rows[5].epoch);
        assert_eq!(log.rows[10].epoch, None);
        assert_eq!(log.status.pending.unwrap().command, 1);
        log.host(21, Some(1));
        log.fold(Fact::CommandRead { value: 1, at: 22 }, None);
        assert_eq!(log.status.active, None);
        assert_eq!(log.status.pending, None);
    }

    #[test]
    fn replay_retracts_discovery_overflow_and_excludes_the_cut() {
        let mut log = Log::new(0, true, (0, 8));
        log.stage(post(1, 10, true), None);
        let mark = log.mark();
        for _ in 0..=2 * CAPACITY {
            log.stage(data(2), None);
        }
        log.rewind(mark);
        log.stage(Fact::CommandRead { value: 10, at: 2 }, None);
        log.stage(data(3), None);
        log.stage(post(4, 20, true), None);
        log.finish(4, true, None);
        assert_eq!(log.status.lost, 0);
        assert_eq!(log.rows.len(), 3);
        assert_eq!(log.rows[2].epoch, log.rows[0].epoch);
        assert_eq!(log.status.pending, None);
        log.stage(post(5, 20, true), None);
        log.finish(6, false, None);
        assert_eq!(log.rows.len(), 3);
        for _ in 0..=2 * CAPACITY {
            log.stage(data(7), None);
        }
        log.finish(8, true, None);
        assert_eq!(log.rows.len(), CAPACITY);
        assert_eq!(log.status.evicted, CAPACITY as u64 + 4);
        assert_eq!(log.rows[0].epoch.unwrap().sequence, 1);
        assert_eq!(log.status.lost, 1);
        assert_eq!(log.rows.back().unwrap().event, Event::Gap);
        assert_eq!(log.status.active, None);
    }
}
