// SPDX-License-Identifier: MPL-2.0
//! Serial execution of the two cooperative SH contexts. The board remains
//! chronological. A private window may finish beyond its caller's cut.
//!
//! A CPU waiting on a timed board grant keeps its private cursor at the
//! next tick. That cursor is a deadline for `peer_turns`, but by itself
//! it has no bus phase for the adapter. `board_frontier` leaves those
//! ticks inside `Sh2Pair::run` until the first possible action. The pair
//! still visits every waiting tick and uses the ordinary turn countdown.
//! An observer keeps the original per-tick board visits for comparison.
use super::{
    CHIP, Cycle, CycleKind, CycleReq, CycleStatus, Exec, Execution, Master, NEVER, Receipt,
    RecordPhase, Retry, SLOTS, SampleAt, Sh2Pair, Storage, TICK, Timing, Transaction, record_cycle,
    sdram_effect, sdram_offset, storage, target_timing,
};
#[cfg(feature = "x32-bench")]
use super::{count_private_completion, count_sdram_effect};
use crate::x32::peer::{FILL_CLOCKS, Fill, PERIOD};

pub(super) fn private_target(req: &CycleReq, target: Storage, wired: bool) -> bool {
    match target {
        Storage::X32Sdram | Storage::X32BootRom => true,
        Storage::X32Sh2Io => {
            // These writes can retime an exact SH output before this turn ends.
            !(req.kind.is_write()
                && ((0xffff_fe80..=0xffff_fe83).contains(&req.addr)
                    || req.addr == 0xffff_fe91
                    || wired && (0xffff_fe00..=0xffff_fe04).contains(&req.addr)))
        }
        _ => false,
    }
}

impl Sh2Pair {
    /// The serial adapter also owns the MD and device deadlines. Keep a
    /// timed wait inside the pair only while neither SH can do any work.
    pub(in crate::x32) fn board_frontier(&self, at: u64) -> u64 {
        let next = self.cooperative_frontier(at);
        let chip = usize::from(self.turns.active);
        if next != at || self.turns.clocks[chip] != at {
            return next;
        }
        let Some(effect) = self.records[chip].pending_effect() else {
            return at;
        };
        if effect <= at || self.peer_private(chip) {
            return at;
        }
        // This grant excludes all other outward grants. If the waiting
        // CPU leads from a tie, its peer can only catch up one tick at a
        // time. Otherwise stop where the two cursors meet.
        let other = chip ^ 1;
        let peer = if self.turns.clocks[other] == at && self.turns.catch_up.is_none() {
            self.chip_front(other, at)
                .min(self.chip_front(other + CHIP, at))
        } else {
            self.turns.clocks[other]
        };
        self.pin_frontier(
            effect
                .min(peer)
                .min(self.chip_front(chip + CHIP, at))
                .min(super::super::input::boundary(at)),
        )
        .max(at)
    }

    /// All private phases up to both cursors have already executed. Board
    /// time can pass those ticks until an actual select, receipt or pin edge.
    pub(in crate::x32) fn cooperative_frontier(&self, at: u64) -> u64 {
        if !self.released {
            return NEVER;
        }
        let mut next = self.turns.clocks[0].min(self.turns.clocks[1]);
        if next <= at {
            return at;
        }
        let mut posted = NEVER;
        let mut granted = false;
        for (slot, record) in self.records.iter().enumerate() {
            if record.phase() == RecordPhase::Idle || self.peer_private(slot) {
                continue;
            }
            if record.phase() == RecordPhase::Granted {
                granted = true;
                next = next.min(record.pending_effect().unwrap_or(NEVER));
            } else {
                posted = posted.min(record.req().request.edge);
            }
        }
        if !granted {
            next = next.min(posted);
        }
        self.pin_frontier(next).max(at)
    }

    fn pin_frontier(&self, next: u64) -> u64 {
        self.sci_deadlines()
            .into_iter()
            .chain(self.watchdog_deadlines())
            .chain([self.input_frontier()])
            .fold(next, u64::min)
    }

    pub(super) fn peer_private(&self, slot: usize) -> bool {
        let req = self.records[slot].req();
        private_target(
            req,
            storage(req, slot, self.fixture, self.boot_len, self.cartridge_slot),
            self.sci_link,
        )
    }

    fn peer_locked(&self, slot: usize) -> bool {
        self.turns
            .tas_owner
            .is_some_and(|owner| usize::from(owner) != slot)
            && storage(
                self.records[slot].req(),
                slot,
                self.fixture,
                self.boot_len,
                self.cartridge_slot,
            ) == Storage::X32Sdram
    }

    fn private_grant<X: Exec>(&mut self, slot: usize, at: u64, exec: &mut Execution<'_, X>) {
        let req = *self.records[slot].req();
        let target = storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot);
        let beat = self.cpu.get(slot).and_then(|cpu| cpu.state().fill_beat());
        let end = if target == Storage::X32Sdram {
            if req.kind == CycleKind::RmwRead {
                self.turns.tas_owner = Some(u8::try_from(slot).unwrap());
            }
            if beat == Some(0) {
                let base = sdram_offset(slot, &req, self.fixture) & !15;
                let data = &self.sdram.bytes()[base as usize..base as usize + 16];
                let ready = at.saturating_add(FILL_CLOCKS * TICK);
                self.turns.fills[slot] = Some(Fill {
                    base,
                    data: core::array::from_fn(|i| {
                        u32::from_be_bytes(data[4 * i..4 * i + 4].try_into().unwrap())
                    }),
                    ready,
                });
                ready
            } else {
                at
            }
        } else {
            target_timing(&req, beat, at, target).end.unwrap()
        };
        if end == at {
            let offset = sdram_offset(slot, &req, self.fixture);
            let data = if beat.is_some() {
                self.turns.fills[slot]
                    .expect("remaining beats consume the captured line")
                    .data[((offset & 15) / 4) as usize]
            } else {
                sdram_effect(&mut self.sdram, req, offset as usize, exec)
            };
            let cycle = Cycle {
                grant: at,
                effect: at,
                end: at,
                sample: SampleAt::None,
                data,
                status: CycleStatus::Ok,
            };
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                count_sdram_effect(exec, &req, beat, false);
                count_private_completion(exec, target);
            }
            super::provenance::sdram(exec, &self.cpu[slot % CHIP], &req, at, offset, data);
            record_cycle(exec, req, cycle, target);
            self.records[slot] = Transaction::default();
            self.run_slot(slot, Some(Receipt::Private(req, cycle)), at, at + 1, exec);
            if slot >= CHIP {
                self.wake_after(slot - CHIP, at);
            }
            if beat == Some(3) {
                self.turns.fills[slot] = None;
            }
            if req.kind == CycleKind::RmwWrite {
                self.turns.tas_owner = None;
            }
            return;
        }
        let timing = Timing {
            grant: at,
            effect: Some(end),
            end: Some(end),
            sample: SampleAt::None,
        };
        assert!(self.records[slot].grant(target as u16, timing, 1));
        self.run_slot(
            slot,
            Some(Receipt::Grant(Retry::new(&req, at), timing)),
            at,
            at + 1,
            exec,
        );
    }

    fn peer_receipt<X: Exec>(&mut self, slot: usize, at: u64, exec: &mut Execution<'_, X>) {
        let req = *self.records[slot].req();
        let beat = self.cpu.get(slot).and_then(|cpu| cpu.state().fill_beat());
        let retry = Retry::new(&req, at);
        if let Some((_, _, cycle)) = self.settle_with_targets(retry, exec, &mut ()) {
            self.run_slot(slot, Some(Receipt::Effect(retry, cycle)), at, at + 1, exec);
        }
        if slot >= CHIP {
            self.wake_after(slot - CHIP, at);
        }
        if slot < CHIP && (beat == Some(3) || self.cpu[slot].state().fill_beat().is_none()) {
            self.turns.fills[slot] = None;
        }
        if req.kind == CycleKind::RmwWrite && self.turns.tas_owner.map(usize::from) == Some(slot) {
            self.turns.tas_owner = None;
        }
    }

    fn chip_front(&self, slot: usize, start: u64) -> u64 {
        let record = &self.records[slot];
        match record.phase() {
            RecordPhase::Posted if self.peer_private(slot) && !self.peer_locked(slot) => {
                record.req().request.edge.max(start)
            }
            RecordPhase::Granted if self.peer_private(slot) => {
                record.pending_effect().unwrap_or(NEVER)
            }
            RecordPhase::Idle if slot >= CHIP => self.cpu[slot - CHIP]
                .calendar_dma_start(start, ())
                .unwrap_or(NEVER),
            RecordPhase::Idle if self.dormant[slot] => self.cpu[slot]
                .dormant_deadline()
                .min(self.wake[slot].unwrap_or(NEVER))
                .max(self.cpu[slot].now())
                .max(start),
            RecordPhase::Idle => self.cpu[slot].now().max(start),
            _ => NEVER,
        }
    }

    /// The first outward issue suspends the turn at its actual select. The
    /// request remains in the normal board slot for collection with MD.
    fn private_turn<X: Exec>(
        &mut self,
        chip: usize,
        mut start: u64,
        end: u64,
        exec: &mut Execution<'_, X>,
    ) -> u64 {
        while start < end {
            let cpu = self.chip_front(chip, start);
            let dma = self.chip_front(chip + CHIP, start);
            let at = cpu.min(dma);
            if at >= end {
                break;
            }
            let slot = if cpu == at { chip } else { chip + CHIP };
            match self.records[slot].phase() {
                RecordPhase::Idle => self.run_slot(slot, None, at, at + 1, exec),
                RecordPhase::Posted => self.private_grant(slot, at, exec),
                RecordPhase::Granted => self.peer_receipt(slot, at, exec),
                RecordPhase::Effected => unreachable!(),
            }
            if self.records[slot].phase() == RecordPhase::Posted && !self.peer_private(slot) {
                return at + 1;
            }
            start = at;
        }
        end
    }

    fn peer_turns<X: Exec>(&mut self, cut: u64, cap: u64, exec: &mut Execution<'_, X>) {
        while self.turns.clocks.iter().any(|&at| at < cut) {
            let chip = usize::from(self.turns.active);
            let other = chip ^ 1;
            let start = self.turns.clocks[chip];
            let clocks = self.turns.remaining[chip].max(1);
            let expiry = (start / TICK + u64::from(clocks)).saturating_mul(TICK);
            // When the chip is waiting on the board it cannot look past an
            // unknown receipt. Its on-chip DMA can still run up to the meet.
            let waiting = [chip, chip + CHIP].into_iter().any(|slot| {
                self.records[slot].phase() != RecordPhase::Idle && !self.peer_private(slot)
            });
            let board = if waiting { cut } else { cap };
            let end = expiry
                .min(cap)
                .min(board)
                .min(self.turns.catch_up.unwrap_or(NEVER));
            if end <= start {
                self.turns.active ^= 1;
                self.turns.catch_up = Some(start);
                continue;
            }
            let at = self.private_turn(chip, start, end, exec);
            self.turns.clocks[chip] = at;
            let elapsed = u8::try_from(at / TICK - start / TICK).unwrap();
            let expired = at == expiry;
            self.turns.remaining[chip] = if expired { PERIOD } else { clocks - elapsed };
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                use crate::structural::{PeerStop, Record};
                let stop = if expired {
                    exec.structural(Record::Count("peer.checks", 1));
                    PeerStop::Countdown
                } else if at < end {
                    PeerStop::OutwardSelect
                } else if at == super::super::input::boundary(start) {
                    PeerStop::Grid
                } else if at == cap {
                    PeerStop::Milestone
                } else if waiting {
                    PeerStop::Blocked
                } else {
                    PeerStop::CatchUp
                };
                exec.structural(Record::PeerWindow {
                    slot: chip,
                    at: start,
                    now: at,
                    stop,
                });
            }
            if self.turns.catch_up.is_some_and(|target| at >= target) {
                self.turns.active ^= 1;
                self.turns.catch_up = None;
            } else if self.turns.clocks[other] < at {
                self.turns.catch_up = Some(at);
                self.turns.active ^= 1;
            }
        }
    }

    pub(super) fn run_cooperative<X: Exec>(
        &mut self,
        at: u64,
        cap: u64,
        exec: &mut Execution<'_, X>,
    ) {
        let sci = self.sci_deadlines_counted(exec);
        let watchdog = self.watchdog_deadlines_counted(exec);
        let mut frontier = self.cpu_frontiers();
        let due = self.receive_inputs(at, &mut frontier, exec);
        for (chip, changed) in due.into_iter().enumerate() {
            if changed && self.dormant[chip] {
                self.wake[chip] = Some(at);
            }
        }
        self.service_serial(at, sci, &mut frontier, exec);
        // A shared strobe is irrevocable. Settle it before watchdog capture,
        // then let CPU reset revoke its DMAC before giving the DMAC a receipt.
        let outward = (0..SLOTS)
            .find(|&slot| {
                self.records[slot].pending_effect() == Some(at) && !self.peer_private(slot)
            })
            .and_then(|slot| {
                let retry = Retry::new(self.records[slot].req(), at);
                self.settle_with_targets(retry, exec, &mut ())
            });
        let mut retained = None;
        let resets = self.service_watchdogs(at, watchdog, exec);
        if let Some((slot, req, cycle)) =
            outward.filter(|(slot, _, _)| *slot < CHIP && !resets[*slot])
        {
            self.run_slot(
                slot,
                Some(Receipt::Effect(Retry::new(&req, at), cycle)),
                at,
                at + 1,
                exec,
            );
            if self.cpu[slot]
                .state()
                .fill_beat()
                .is_some_and(|beat| beat != 0)
            {
                retained = Some(slot);
            }
        }
        for (chip, changed) in due.into_iter().enumerate() {
            if changed && !resets[chip] && self.cpu[chip].external_reset_pending(&self.lines[chip])
            {
                self.run_slot(chip, None, at, at + 1, exec);
            }
            if resets[chip] || changed {
                if resets[chip] && self.turns.tas_owner.map(usize::from) == Some(chip) {
                    self.turns.tas_owner = None;
                }
                if self.records[chip].phase() == RecordPhase::Idle {
                    self.turns.fills[chip] = None;
                }
            }
        }
        if let Some((slot, req, cycle)) = outward.filter(|(slot, _, _)| {
            *slot >= CHIP
                && !resets[*slot - CHIP]
                && self.cpu[*slot - CHIP].state().pending_transfers()[1].is_some()
        }) {
            self.run_slot(
                slot,
                Some(Receipt::Effect(Retry::new(&req, at), cycle)),
                at,
                at + 1,
                exec,
            );
            if self.cpu[slot - CHIP].dma_retains_bus() {
                retained = Some(slot);
            }
            self.wake_after(slot - CHIP, at);
        }
        let limit = self
            .sci_deadlines()
            .into_iter()
            .chain(self.watchdog_deadlines())
            .chain([self.input_frontier()])
            .filter(|&t| t > at)
            .fold(cap, u64::min);
        self.peer_turns(at + 1, limit, exec);
        self.grant_with_targets(at, retained, exec, &mut ());
    }
}
