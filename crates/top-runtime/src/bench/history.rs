// SPDX-License-Identifier: MPL-2.0
//! Rewind of a whole bench (ADR-0040 §2.9).
//!
//! Every machine keeps its own ring of field captures, as it does alone. The
//! history adds one entry per bench turn: the bench's side of that cut and how
//! many captures each machine had made by then. Going back moves each machine
//! by the difference, so the machines meet again where they stood together.
//!
//! The time guard (ADR-0071 §5.3) measures the captures of each machine, and
//! acts for all of them. A spaced history keeps a cut only when every machine
//! is captured at it. So no machine runs more fields between two cuts than the
//! spacing, and the machines still share every cut.
use std::{collections::VecDeque, time::Duration};

use top_host_api::StateError;
use top_workbench::{Bench, BenchCut, BenchStatus, LoadError, SeatIndex};

use super::seat::FieldSeat;
use crate::{
    Clock, PlaybackConfig,
    driver::field_period,
    rewind_guard::{CaptureGuard, Verdict},
    rewind_worker::RewindWorker,
};

struct Entry {
    cut: BenchCut,
    /// Captures of each seat up to this cut.
    captures: Vec<u64>,
    /// Bench nanoseconds.
    at: u64,
}

#[derive(Default)]
struct Lane {
    /// Compresses captures. The rewind works without it.
    worker: Option<RewindWorker>,
    captures: u64,
    /// The machine stands at its newest capture.
    current: bool,
    /// Counts the fields and measures the captures of this machine. The
    /// spacing is the same in all lanes.
    guard: CaptureGuard,
    /// What the newest capture took.
    spent: Duration,
    period: Duration,
}

pub(super) struct Back {
    pub(super) moved: Vec<SeatIndex>,
    /// See [`Bench::rewind`].
    pub(super) surplus: u64,
}

#[derive(Default)]
pub(super) struct History {
    /// Zero keeps nothing.
    seconds: u32,
    /// For all the seats together.
    bytes: usize,
    lanes: Vec<Lane>,
    /// The newest is the present cut, or the one before the last change of
    /// the bench, unless `ahead`.
    entries: VecDeque<Entry>,
    /// The bench has run on from the newest entry.
    ahead: bool,
    available: bool,
    /// One cut for so many fields of a machine: 1, 2 or 4.
    every: u32,
    /// The captures were too slow. Only [`Self::configure`] ends this.
    stopped: bool,
}

type Failures = Vec<(SeatIndex, StateError)>;

impl History {
    pub(super) fn new(seconds: u32, bytes: usize) -> Self {
        let mut history = Self::default();
        history.configure(seconds, bytes);
        history
    }

    /// It counts from the next [`Self::restart`] on.
    pub(super) fn configure(&mut self, seconds: u32, bytes: usize) {
        self.seconds = seconds.min(PlaybackConfig::MAX_REWIND_SECONDS);
        self.bytes = bytes;
        self.every = 1;
        self.stopped = false;
    }

    /// How many cuts back it goes. `None` if it is off or a machine on the
    /// bench cannot rewind.
    pub(super) fn cuts(&self) -> Option<usize> {
        self.available.then(|| self.earlier())
    }

    /// Entries before the present cut.
    fn earlier(&self) -> usize {
        let present = usize::from(!self.ahead);
        self.entries.len().saturating_sub(present)
    }

    /// Fields of a machine between two cuts. Zero without a history.
    pub(super) fn spacing(&self) -> u32 {
        if self.available { self.every } else { 0 }
    }

    /// Whether the captures were too slow for the bench.
    pub(super) const fn stopped_for_time(&self) -> bool {
        self.stopped
    }

    /// How much bench time it goes back over, for the player to read. The
    /// timeline does not depend on it.
    pub(super) fn span(&self) -> Option<Duration> {
        let ends = self.entries.front().zip(self.entries.back());
        self.available.then(|| {
            ends.map_or(Duration::ZERO, |(oldest, newest)| {
                Duration::from_nanos(newest.at.saturating_sub(oldest.at))
            })
        })
    }

    /// Forget everything and begin at the present cut.
    pub(super) fn restart(
        &mut self,
        bench: &mut Bench<FieldSeat>,
        at: u64,
        clock: &dyn Clock,
    ) -> Failures {
        self.entries.clear();
        let seats: Vec<_> = bench.seats().map(|(seat, _)| seat).collect();
        self.lanes
            .resize_with(bench.identity().seats.len(), Lane::default);
        let on = self.seconds != 0 && !self.stopped;
        self.available = on && !seats.is_empty();
        let bytes = self.bytes / seats.len().max(1);
        for &seat in &seats {
            let Some(machine) = bench.seat_mut(seat) else {
                continue;
            };
            let rate = machine.session.core().av_info().fps;
            let fields = u128::from(self.seconds) * u128::from(rate.numerator)
                / u128::from(rate.denominator.get());
            // The entries decide what is too old. A machine keeps a few more.
            let fields = usize::try_from(fields)
                .unwrap_or(usize::MAX)
                .saturating_add(4);
            let configured = machine.session.rewind_session().is_some_and(|ring| {
                ring.disable_rewind();
                on && ring.configure_rewind(bytes, fields)
            });
            self.available &= configured;
            let lane = &mut self.lanes[usize::from(seat.0)];
            lane.captures = 0;
            lane.current = false;
            lane.guard = CaptureGuard::spaced(self.every);
            lane.period = field_period(rate);
            if configured && lane.worker.is_none() {
                lane.worker = RewindWorker::start().ok();
            }
        }
        self.keep(bench, &seats, at, clock)
    }

    /// `ran` took the last turn. Keep the present cut if one is due.
    pub(super) fn record(
        &mut self,
        bench: &mut Bench<FieldSeat>,
        ran: &[SeatIndex],
        at: u64,
        clock: &dyn Clock,
    ) -> Failures {
        if !self.available {
            return Vec::new();
        }
        self.ahead = true;
        for &seat in ran {
            self.lanes[usize::from(seat.0)].current = false;
        }
        // A machine inside a field captures nothing. It is asked again when
        // the field is complete.
        if matches!(bench.status(), BenchStatus::Interrupted(_)) {
            return Vec::new();
        }
        for &seat in ran {
            self.lanes[usize::from(seat.0)].guard.field();
        }
        let due = if self.every == 1 {
            ran.to_vec()
        } else {
            // Wait until the next machine would run past the spacing. An
            // early seat is inside its turn and cannot be captured.
            let next = bench.next_turn().map(|(seat, _)| seat);
            let wait = next.is_some_and(|seat| !self.lanes[usize::from(seat.0)].guard.due());
            if wait || bench.any_early() {
                return Vec::new();
            }
            bench
                .seats()
                .map(|(seat, _)| seat)
                .filter(|seat| !self.lanes[usize::from(seat.0)].current)
                .collect()
        };
        let failures = self.keep(bench, &due, at, clock);
        self.guard(bench, &due);
        failures
    }

    /// Space the cuts of the whole bench, or stop, when the captures of one
    /// machine are slow.
    fn guard(&mut self, bench: &mut Bench<FieldSeat>, captured: &[SeatIndex]) {
        let mut every = self.every;
        for seat in captured {
            let lane = &mut self.lanes[usize::from(seat.0)];
            match lane.guard.captured(lane.spent, lane.period) {
                Verdict::Keep => {}
                Verdict::Space => every = lane.guard.every(),
                Verdict::Stop => self.stopped = true,
            }
        }
        if self.stopped {
            self.available = false;
            self.entries.clear();
            self.lanes.clear();
            let seats: Vec<_> = bench.seats().map(|(seat, _)| seat).collect();
            for seat in seats {
                let machine = bench.seat_mut(seat);
                if let Some(ring) = machine.and_then(|seat| seat.session.rewind_session()) {
                    ring.disable_rewind();
                }
            }
        } else if every != self.every {
            // Every machine is measured afresh at the new spacing.
            self.every = every;
            for lane in &mut self.lanes {
                lane.guard = CaptureGuard::spaced(every);
            }
        }
    }

    /// Capture these machines, and keep the present cut if all stand at one.
    fn keep(
        &mut self,
        bench: &mut Bench<FieldSeat>,
        seats: &[SeatIndex],
        at: u64,
        clock: &dyn Clock,
    ) -> Failures {
        let mut failures = Vec::new();
        if !self.available {
            return failures;
        }
        self.ahead = true;
        for &seat in seats {
            let lane = &mut self.lanes[usize::from(seat.0)];
            let Some(ring) = bench
                .seat_mut(seat)
                .and_then(|machine| machine.session.rewind_session())
            else {
                continue;
            };
            let start = clock.now();
            if let Some(worker) = &mut lane.worker {
                worker.store(ring);
            }
            match ring.capture_rewind() {
                Ok(capture) => {
                    lane.captures += 1;
                    lane.current = true;
                    if let (Some(capture), Some(worker)) = (capture, &mut lane.worker) {
                        // The entries count the captures of each machine.
                        worker.offer(capture.keep_every_cut());
                    }
                }
                Err(error) => {
                    lane.current = false;
                    failures.push((seat, error));
                }
            }
            lane.spent = clock.now().saturating_sub(start);
        }
        let current = bench
            .seats()
            .all(|(seat, _)| self.lanes[usize::from(seat.0)].current);
        if current && let Ok(cut) = bench.cut() {
            self.entries.push_back(Entry {
                cut,
                captures: self.lanes.iter().map(|lane| lane.captures).collect(),
                at,
            });
            self.ahead = false;
        }
        self.trim(bench, at);
        failures
    }

    /// Drop what is too old and what a machine no longer has.
    fn trim(&mut self, bench: &mut Bench<FieldSeat>, at: u64) {
        // Nothing is too old before the bench has run that long. Several cuts
        // can share the first instant.
        if let Some(oldest) = at.checked_sub(u64::from(self.seconds) * 1_000_000_000) {
            while self.entries.get(1).is_some_and(|next| next.at <= oldest) {
                self.entries.pop_front();
            }
        }
        let seats: Vec<_> = bench.seats().map(|(seat, _)| seat).collect();
        for seat in seats {
            let index = usize::from(seat.0);
            let kept = bench
                .seat_mut(seat)
                .and_then(|machine| machine.session.rewind_session())
                .map_or(0, |ring| ring.rewind_available() as u64);
            // The newest capture is one of them if the machine has run on.
            let lane = &self.lanes[index];
            let first = (lane.captures + u64::from(!lane.current)).saturating_sub(kept);
            while self
                .entries
                .front()
                .is_some_and(|entry| entry.captures[index] < first)
            {
                self.entries.pop_front();
            }
        }
    }

    /// Go back to the newest cut at or before `at`, by one cut at least.
    /// `None` at the end of the history.
    pub(super) fn back(
        &mut self,
        bench: &mut Bench<FieldSeat>,
        at: u64,
    ) -> Option<Result<Back, LoadError>> {
        let newest = self.earlier().checked_sub(1)?;
        // In order of time.
        let earlier = self.entries.partition_point(|entry| entry.at <= at);
        let target = earlier.saturating_sub(1).min(newest);
        let entry = &self.entries[target];
        let mut moved = Vec::new();
        let result = bench.rewind(&entry.cut, |seat, machine| {
            let index = usize::from(seat.0);
            // A machine that has run on is not at its newest capture.
            let lane = &self.lanes[index];
            let fields = lane.captures - entry.captures[index] + u64::from(!lane.current);
            if fields != 0 {
                moved.push(seat);
                machine.rewind(usize::try_from(fields).unwrap_or(usize::MAX))?;
            }
            Ok(())
        });
        let surplus = match result {
            Ok(surplus) => surplus,
            Err(error) => {
                self.entries.clear();
                return Some(Err(error));
            }
        };
        for (lane, &captures) in self.lanes.iter_mut().zip(&entry.captures) {
            lane.captures = captures;
            lane.current = true;
        }
        self.entries.truncate(target + 1);
        self.ahead = false;
        Some(Ok(Back { moved, surplus }))
    }
}
