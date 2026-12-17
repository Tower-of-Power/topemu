// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::{Cpu, Profile};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
#[repr(u8)]
pub enum AccessKind {
    #[default]
    Opcode = 0,
    DiscardedOpcode = 1,
    Operand = 2,
    DataRead = 3,
    DummyRead = 4,
    DataWrite = 5,
    DummyWrite = 6,
    StackPush = 7,
    StackPull = 8,
    Vector = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Read,
    Write(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Proposal {
    pub id: u64,
    pub logical_address: u16,
    pub pin_address: u16,
    pub direction: Direction,
    pub kind: AccessKind,
    pub logical_sync: bool,
    pub pin_sync: Option<bool>,
    pub hold_eligible: bool,
}

impl Proposal {
    #[must_use]
    pub const fn would_read_now(self) -> bool {
        matches!(self.direction, Direction::Read) && self.hold_eligible
    }
}

/// Active-low input pins, represented by whether each line is asserted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
pub struct Lines {
    #[id(1)]
    pub irq_low: bool,
    #[id(2)]
    pub nmi_low: bool,
    #[id(3)]
    pub so_low: bool,
}

/// Absolute board ticks. Open timing may specify some edges before the end
/// is known. The board owns readiness publication and schedules reissue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
pub struct Timing {
    #[id(1)]
    pub effect: Option<u64>,
    #[id(2)]
    pub sample: Option<u64>,
    #[id(3)]
    pub end: Option<u64>,
}

impl Timing {
    #[must_use]
    pub const fn timed(effect: u64, sample: u64, end: u64) -> Self {
        Self {
            effect: Some(effect),
            sample: Some(sample),
            end: Some(end),
        }
    }

    pub(crate) fn valid(self, grant: u64) -> bool {
        self.end.is_none_or(|end| end > grant)
            && [self.effect, self.sample]
                .into_iter()
                .flatten()
                .all(|edge| edge >= grant && self.end.is_none_or(|end| edge < end))
    }

    fn extends(self, old: Self, now: u64) -> bool {
        [
            (self.effect, old.effect),
            (self.sample, old.sample),
            (self.end, old.end),
        ]
        .into_iter()
        .all(|(new, old)| match old {
            Some(_) => new == old,
            None => new.is_none_or(|edge| edge >= now),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
pub(crate) struct Receipt {
    #[id(1)]
    pub(crate) grant: u64,
    #[id(2)]
    pub(crate) timing: Timing,
    #[id(3)]
    pub(crate) data: Option<u8>,
    #[id(4)]
    pub(crate) lines: Option<Lines>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub proposal: Proposal,
    pub data: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusError {
    WrongRequest,
    IneligibleHold,
    InvalidTiming,
    PhaseNotDue,
}

impl<P: Profile> Cpu<P> {
    /// Record a denied pre-access attempt and its line sample. No bus effect
    /// occurs here. The board may use the proposal to drive separate wait strobes.
    ///
    /// # Errors
    /// The request must be pending and eligible for a hold.
    pub fn hold(&mut self, id: u64, lines: Lines) -> Result<(), BusError> {
        let request = self.pending(id)?;
        debug_assert!(request.hold_eligible);
        if !request.hold_eligible {
            return Err(BusError::IneligibleHold);
        }
        self.on_hold(lines);
        Ok(())
    }

    /// Install a receipt at the winning board edge. Charge a start once here.
    ///
    /// # Errors
    /// The request must be pending and the supplied edges must be valid.
    pub fn grant(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        self.pending(id)?;
        if !timing.valid(at) {
            return Err(BusError::InvalidTiming);
        }
        self.state.receipt = Some(Receipt {
            grant: at,
            timing,
            ..Receipt::default()
        });
        Ok(())
    }

    /// Adopt newly resolved edges by reissuing the occupied request.
    /// Consumed edges and previously scheduled edges retain their values.
    ///
    /// # Errors
    /// The receipt must be live and new timing must extend the earlier timing.
    pub fn reissue(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        let receipt = self.receipt_mut(id)?;
        if at < receipt.grant || !timing.valid(receipt.grant) || !timing.extends(receipt.timing, at)
        {
            return Err(BusError::InvalidTiming);
        }
        receipt.timing = timing;
        Ok(())
    }

    /// Capture the board's line levels without advancing the CPU.
    ///
    /// # Errors
    /// The requested sample must be due and previously unconsumed.
    pub fn sample(&mut self, id: u64, at: u64, lines: Lines) -> Result<(), BusError> {
        let receipt = self.receipt_mut(id)?;
        if receipt.timing.sample != Some(at) || receipt.lines.is_some() {
            return Err(BusError::PhaseNotDue);
        }
        receipt.lines = Some(lines);
        Ok(())
    }

    /// Apply one board strobe. The callback commits a write or captures a
    /// read byte before any read side effect. Its return value is used on reads.
    ///
    /// # Errors
    /// The effect must be due and previously unapplied. Invalid calls never
    /// invoke the callback.
    pub fn effect(
        &mut self,
        id: u64,
        at: u64,
        apply: impl FnOnce(Proposal) -> u8,
    ) -> Result<Transfer, BusError> {
        let proposal = self.current_request();
        let receipt = self.receipt_mut(id)?;
        if receipt.timing.effect != Some(at) || receipt.data.is_some() {
            return Err(BusError::PhaseNotDue);
        }
        let read = apply(proposal);
        let data = match proposal.direction {
            Direction::Read => read,
            Direction::Write(value) => value,
        };
        receipt.data = Some(data);
        Ok(Transfer { proposal, data })
    }

    /// Deliver the captured byte and lines once, returning elapsed board
    /// service in ticks. The board has already accounted for those ticks.
    ///
    /// # Errors
    /// Both sample and effect must have happened and the end must be due.
    pub fn complete(&mut self, id: u64, at: u64) -> Result<u64, BusError> {
        let receipt = self.receipt_mut(id)?;
        let (Some(data), Some(lines)) = (receipt.data, receipt.lines) else {
            return Err(BusError::PhaseNotDue);
        };
        if receipt.timing.end != Some(at) {
            return Err(BusError::PhaseNotDue);
        }
        let cost = at - receipt.grant;
        self.state.receipt = None;
        self.advance(data, lines);
        Ok(cost)
    }

    /// Timing of an occupied cycle, including open edges, for scheduling.
    #[must_use]
    pub fn in_flight(&self) -> Option<(Proposal, u64, Timing)> {
        self.state
            .receipt
            .map(|receipt| (self.current_request(), receipt.grant, receipt.timing))
    }

    fn pending(&self, id: u64) -> Result<Proposal, BusError> {
        self.proposal()
            .filter(|proposal| proposal.id == id)
            .ok_or(BusError::WrongRequest)
    }

    fn receipt_mut(&mut self, id: u64) -> Result<&mut Receipt, BusError> {
        self.state
            .receipt
            .as_mut()
            .filter(|_| self.state.id == id)
            .ok_or(BusError::WrongRequest)
    }
}
