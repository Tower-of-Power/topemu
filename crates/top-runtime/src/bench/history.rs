// SPDX-License-Identifier: MPL-2.0
//! Rewind of a whole bench (ADR-0040 §2.9).
//!
//! Every machine keeps its own ring of field captures, as it does alone. The
//! history adds one entry per bench turn: the bench's side of that cut and how
//! many captures each machine had made by then. Going back moves each machine
//! by the difference, so the machines meet again where they stood together.
use std::{collections::VecDeque, time::Duration};

use top_host_api::StateError;
use top_workbench::{Bench, BenchCut, LoadError, SeatIndex};

use super::seat::FieldSeat;
use crate::{PlaybackConfig, rewind_worker::RewindWorker};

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
    /// the bench.
    entries: VecDeque<Entry>,
    available: bool,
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
    }

    /// How many cuts back it goes. `None` if it is off or a machine on the
    /// bench cannot rewind.
    pub(super) fn cuts(&self) -> Option<usize> {
        self.available.then(|| self.entries.len().saturating_sub(1))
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
    pub(super) fn restart(&mut self, bench: &mut Bench<FieldSeat>, at: u64) -> Failures {
        self.entries.clear();
        let seats: Vec<_> = bench.seats().map(|(seat, _)| seat).collect();
        self.lanes
            .resize_with(bench.identity().seats.len(), Lane::default);
        self.available = self.seconds != 0 && !seats.is_empty();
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
                self.seconds != 0 && ring.configure_rewind(bytes, fields)
            });
            self.available &= configured;
            let lane = &mut self.lanes[usize::from(seat.0)];
            lane.captures = 0;
            lane.current = false;
            if configured && lane.worker.is_none() {
                lane.worker = RewindWorker::start().ok();
            }
        }
        self.record(bench, &seats, at)
    }

    /// Keep the present cut. `ran` took the last turn.
    pub(super) fn record(
        &mut self,
        bench: &mut Bench<FieldSeat>,
        ran: &[SeatIndex],
        at: u64,
    ) -> Failures {
        let mut failures = Vec::new();
        if !self.available {
            return failures;
        }
        for &seat in ran {
            let lane = &mut self.lanes[usize::from(seat.0)];
            let Some(ring) = bench
                .seat_mut(seat)
                .and_then(|machine| machine.session.rewind_session())
            else {
                continue;
            };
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
            let first = self.lanes[index].captures.saturating_sub(kept);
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
        let newest = self.entries.len().checked_sub(2)?;
        // In order of time.
        let earlier = self.entries.partition_point(|entry| entry.at <= at);
        let target = earlier.saturating_sub(1).min(newest);
        let entry = &self.entries[target];
        let mut moved = Vec::new();
        let result = bench.rewind(&entry.cut, |seat, machine| {
            let index = usize::from(seat.0);
            let fields = self.lanes[index].captures - entry.captures[index];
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
        Some(Ok(Back { moved, surplus }))
    }
}
