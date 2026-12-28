// SPDX-License-Identifier: MPL-2.0
use alloc::collections::VecDeque;
use core::num::{NonZeroU8, NonZeroU32, NonZeroU64};

use super::{Endpoint, Exchange, Wire};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimingError {
    Backward,
    Duplicate,
    SkippedArrival,
    Busy,
    Horizon,
}

/// A fixed frame format on an integer clock. Keep the exact end in units
/// of 1/baud of a tick so consecutive frames pay for rounding only once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameClock {
    period: u128,
    baud: u128,
    end: u128,
}

impl FrameClock {
    /// Returns `None` if a whole frame takes less than one tick.
    #[must_use]
    pub fn new(hz: NonZeroU64, baud: NonZeroU32, bits: NonZeroU8) -> Option<Self> {
        let period = u128::from(hz.get()) * u128::from(bits.get());
        let baud = u128::from(baud.get());
        (period >= baud).then_some(Self {
            period,
            baud,
            end: 0,
        })
    }

    /// Schedule one frame and return its completion cut. An idle gap
    /// starts a new burst. A failed launch leaves the old phase intact.
    ///
    /// # Errors
    /// Returns `Busy` for overlap and `Horizon` for an unrepresentable cut.
    pub fn launch(&mut self, at: u64) -> Result<u64, TimingError> {
        let start = match u128::from(at).cmp(&self.end.div_ceil(self.baud)) {
            core::cmp::Ordering::Less => return Err(TimingError::Busy),
            core::cmp::Ordering::Equal => self.end,
            core::cmp::Ordering::Greater => u128::from(at) * self.baud,
        };
        // At most a 64 by 32 bit product plus a 64 by 8 bit product.
        let end = start + self.period;
        let cut = u64::try_from(end.div_ceil(self.baud)).map_err(|_| TimingError::Horizon)?;
        self.end = end;
        Ok(cut)
    }

    pub fn reset(&mut self) {
        self.end = 0;
    }
}

struct Arrival<T> {
    at: u64,
    inputs: [Option<T>; 2],
}

/// Reference schedule for two endpoints at a common cut. Advance both
/// endpoint models to the next cut (including their own deadlines), call
/// `advance_to` to admit due inputs, then `drive` once if either end acts.
/// Additional idle cuts have no effect. Never nest this queue in a bench
/// cable, which already gets propagation from the workbench.
pub struct Harness<X: Exchange, W> {
    exchange: X,
    wire: W,
    latency: NonZeroU64,
    cut: u64,
    driven: bool,
    pending: VecDeque<Arrival<X::Input>>,
}

impl<X: Exchange, W: Wire> Harness<X, W> {
    #[must_use]
    pub fn new(exchange: X, wire: W, latency: NonZeroU64) -> Self {
        Self {
            exchange,
            wire,
            latency,
            cut: 0,
            driven: false,
            pending: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn next_arrival(&self) -> Option<u64> {
        self.pending.front().map(|arrival| arrival.at)
    }

    /// Admit the batch due at this cut, in receiver order.
    ///
    /// # Errors
    /// Refuses backward travel or stepping over an outstanding arrival.
    pub fn advance_to(
        &mut self,
        at: u64,
        a: &mut impl Endpoint<X>,
        b: &mut impl Endpoint<X>,
    ) -> Result<(), TimingError> {
        if at < self.cut {
            return Err(TimingError::Backward);
        }
        if self.next_arrival().is_some_and(|due| due < at) {
            return Err(TimingError::SkippedArrival);
        }
        if self.cut != at {
            self.cut = at;
            self.driven = false;
        }
        if self.next_arrival() == Some(at) {
            let arrival = self
                .pending
                .pop_front()
                .ok_or(TimingError::SkippedArrival)?;
            let [first, second] = arrival.inputs;
            if let Some(input) = first {
                a.receive(at, input);
            }
            if let Some(input) = second {
                b.receive(at, input);
            }
        }
        Ok(())
    }

    /// Sample both ends at the current cut and enqueue their exchange.
    ///
    /// # Errors
    /// Rejects a second drive batch or tick overflow before sampling.
    pub fn drive(
        &mut self,
        a: &mut impl Endpoint<X>,
        b: &mut impl Endpoint<X>,
    ) -> Result<(), TimingError> {
        if self.driven {
            return Err(TimingError::Duplicate);
        }
        let at = self
            .cut
            .checked_add(self.latency.get())
            .ok_or(TimingError::Horizon)?;
        let drives = [a.drive(self.cut), b.drive(self.cut)];
        let inputs = self.exchange.settle(&self.wire, drives);
        if inputs.iter().any(Option::is_some) {
            self.pending.push_back(Arrival { at, inputs });
        }
        self.driven = true;
        Ok(())
    }

    pub fn reset(&mut self, a: &mut impl Endpoint<X>, b: &mut impl Endpoint<X>) {
        self.cut = 0;
        self.driven = false;
        self.pending.clear();
        a.reset();
        b.reset();
    }
}
