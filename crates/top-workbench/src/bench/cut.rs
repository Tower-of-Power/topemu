// SPDX-License-Identifier: MPL-2.0
//! Going back on the timeline with machine states that the host keeps.
use alloc::vec::Vec;

use top_host_api::StateError;

use super::{Bench, BenchStatus, LoadError, SaveError};
use crate::{CableState, InputRouter, Seat, SeatClock, SeatIndex};

/// Everything of a bench cut except the machines. A host that keeps cheap
/// captures of each seat, as for rewind, pairs them with this.
#[derive(Clone, Debug)]
pub struct BenchCut {
    turns: u64,
    router: InputRouter,
    seats: Vec<Option<SeatCut>>,
    cables: Vec<CableState>,
    /// Records made since power-on.
    records: u64,
}

#[derive(Clone, Copy, Debug)]
struct SeatCut {
    /// Anchored at the seat's cut.
    clock: SeatClock,
    ticks: u64,
    held: Option<u64>,
}

impl BenchCut {
    #[must_use]
    pub const fn turns(&self) -> u64 {
        self.turns
    }
}

impl<S: Seat> Bench<S> {
    /// The present cut, for [`Self::rewind`].
    ///
    /// # Errors
    /// Refuses a bench that is not at a cut it can continue from.
    pub fn cut(&self) -> Result<BenchCut, SaveError> {
        self.saveable()?;
        let seats = self.slots.iter().map(|slot| {
            slot.seat.as_ref().map(|seat| {
                let mut clock = slot.clock;
                let ticks = slot.at.ticks();
                clock.set_anchor(seat.cut().edge, ticks);
                SeatCut {
                    clock,
                    ticks,
                    held: slot.held,
                }
            })
        });
        Ok(BenchCut {
            turns: self.turns,
            router: self.router.clone(),
            seats: seats.collect(),
            cables: self.save_cables(),
            records: self.taken + self.log.records().len() as u64,
        })
    }

    /// Go back to an earlier cut of this same timeline. `back` moves one
    /// machine to where it stood then. The log keeps what led to that cut.
    /// A fault that came later is gone with it.
    ///
    /// Returns how many records of the log that [`Self::take_log`] had already
    /// handed over lie behind the cut. A host that records drops that many
    /// from the end of what it took.
    ///
    /// # Errors
    /// Refuses a bench inside a turn or with an early seat, and a cut with
    /// other seats than those on the bench now. If a machine does not arrive, the bench is
    /// [`BenchStatus::Broken`]: check beforehand that every capture is there.
    pub fn rewind(
        &mut self,
        cut: &BenchCut,
        mut back: impl FnMut(SeatIndex, &mut S) -> Result<(), StateError>,
    ) -> Result<u64, LoadError> {
        if self.any_early() {
            return Err(LoadError::MidTurn);
        }
        match self.status {
            BenchStatus::Interrupted(_) => return Err(LoadError::MidTurn),
            BenchStatus::Broken => return Err(LoadError::Broken),
            BenchStatus::Faulted(_) | BenchStatus::Ready => {}
        }
        if cut.seats.len() != self.slots.len() || cut.cables.len() != self.cables.len() {
            return Err(LoadError::Inconsistent);
        }
        for ((index, slot), then) in self.indexed().zip(&cut.seats) {
            if slot.seat.is_some() != then.is_some() {
                return Err(LoadError::Presence(index));
            }
        }
        // Behind this point a refusal cannot be undone.
        self.status = BenchStatus::Broken;
        for (index, then) in (0..=u8::MAX).map(SeatIndex).zip(&cut.seats) {
            let slot = &mut self.slots[usize::from(index.0)];
            let (Some(seat), Some(then)) = (&mut slot.seat, then) else {
                continue;
            };
            let (at, _) = then.clock.anchor();
            let arrived = back(index, seat).and_then(|()| {
                if seat.cut() == at {
                    Ok(())
                } else {
                    Err(StateError::Incompatible)
                }
            });
            arrived.map_err(|error| LoadError::Restore {
                seat: index,
                error,
                undone: false,
            })?;
            slot.clock = then.clock;
            slot.at = then.clock.at_ticks(then.ticks);
            slot.held = then.held;
        }
        self.restore_cables(cut.cables.iter().map(|cable| &cable.state[..]))
            .map_err(|refusal| match refusal {
                LoadError::Cable { cable, error, .. } => LoadError::Cable {
                    cable,
                    error,
                    undone: false,
                },
                other => other,
            })?;
        self.adopt_cables(&cut.cables);
        self.turns = cut.turns;
        self.router = cut.router.clone();
        self.sample = None;
        self.status = BenchStatus::Ready;

        let surplus = self.taken.saturating_sub(cut.records);
        self.taken -= surplus;
        let kept = usize::try_from(cut.records - self.taken).unwrap_or(usize::MAX);
        self.log.truncate(kept);
        Ok(surplus)
    }
}
