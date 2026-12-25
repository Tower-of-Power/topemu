// SPDX-License-Identifier: MPL-2.0
use core::fmt;

use top_state::Pod;

use crate::{Cpu, Profile, Sally};

/// The role of a transfer in the CPU microsequence, independent of its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AccessKind {
    /// Fetch an opcode for execution.
    Opcode = 0,
    /// Fetch at interrupt or reset entry without executing the byte.
    DiscardedOpcode = 1,
    /// Read an instruction operand from the program stream.
    Operand = 2,
    /// Read memory data, including an indirect address byte.
    DataRead = 3,
    /// Perform a read strobe whose byte the CPU discards.
    DummyRead = 4,
    /// Write a store value or the result of a read-modify-write.
    DataWrite = 5,
    /// Write back the original byte during a read-modify-write.
    DummyWrite = 6,
    /// Write a byte to the stack.
    StackPush = 7,
    /// Read a value from the stack.
    StackPull = 8,
    /// Read an interrupt or reset vector byte.
    Vector = 9,
}

/// Bus direction and the driven byte for a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// The board supplies the byte at the effect edge.
    Read,
    /// The CPU supplies the byte at proposal time.
    Write(u8),
}

/// One CPU request, visible before board arbitration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Proposal {
    /// CPU-local request identity, stable across holds and receipt reissues.
    pub id: u64,
    /// The CPU's full 16-bit address for this cycle.
    pub logical_address: u16,
    /// Current address on the board pins, including the profile's address mask.
    pub pin_address: u16,
    /// Bus direction and write data, if any.
    pub direction: Direction,
    /// CPU access role, independent of board address decoding.
    pub kind: AccessKind,
    /// Whether this cycle is an opcode fetch, including a discarded fetch.
    pub logical_sync: bool,
    /// Driven SYNC level. `None` means the profile has no SYNC pin.
    pub pin_sync: Option<bool>,
    /// Whether the board may deny this proposal before grant.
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

/// Arbitration inputs at the start of a cycle, separate from the lines
/// sampled during the cycle. HALT is connected on SALLY.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrantPins {
    pub rdy_low: bool,
    pub halt_low: bool,
}

impl GrantPins {
    pub const RELEASED: Self = Self {
        rdy_low: false,
        halt_low: false,
    };
}

/// Absolute board ticks for a granted access. A `None` edge is still open.
/// The board owns readiness publication and installs resolved edges via
/// [`Cpu::reissue`] before consuming them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
pub struct Timing {
    /// Transfer effect edge for the bus strobe.
    #[id(1)]
    pub effect: Option<u64>,
    /// Input pin sample edge.
    #[id(2)]
    pub sample: Option<u64>,
    /// Exclusive end edge at which the CPU consumes the captured result.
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

/// The actual transfer at the effect edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// The request as driven at this effect.
    pub proposal: Proposal,
    /// The byte sampled on a read or driven on a write.
    pub data: u8,
}

/// A board call that violates the CPU request or receipt protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusError {
    /// The request identity does not match the proposal or receipt owed by the call.
    WrongRequest,
    /// The board attempted to deny a proposal that must proceed.
    IneligibleHold,
    /// The supplied edges fall outside the grant or conflict with known timing.
    InvalidTiming,
    /// The requested phase is premature, at the wrong tick, or already consumed.
    PhaseNotDue,
}

impl fmt::Display for BusError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::WrongRequest => "no matching CPU request or receipt",
            Self::IneligibleHold => "CPU proposal cannot be held",
            Self::InvalidTiming => "invalid grant or reissue timing",
            Self::PhaseNotDue => "CPU bus phase is not due",
        })
    }
}

impl core::error::Error for BusError {}

impl<P: Profile> Cpu<P> {
    /// Record a denied pre-access attempt and its line sample. No bus effect
    /// occurs here. The board may use the proposal to drive separate wait strobes.
    ///
    /// # Errors
    /// The request must be pending and eligible for a hold.
    pub fn hold(&mut self, id: u64, lines: Lines) -> Result<(), BusError> {
        // Every request of a HALT profile can wait, so skip building it.
        if P::HOLD_WRITES {
            if !self.offers(id) {
                return Err(BusError::WrongRequest);
            }
        } else {
            let request = self.pending(id)?;
            debug_assert!(request.hold_eligible);
            if !request.hold_eligible {
                return Err(BusError::IneligibleHold);
            }
        }
        self.on_hold(lines);
        Ok(())
    }

    /// Install a receipt at the winning board edge. Charge a start once here.
    ///
    /// # Errors
    /// The request must be pending and the supplied edges must be valid.
    pub fn grant(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        // As `pending`, without rebuilding the proposal that is not read.
        if !self.offers(id) {
            return Err(BusError::WrongRequest);
        }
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
        if proposal.id != id {
            return Err(BusError::WrongRequest);
        }
        self.effect_on(proposal, at, apply)
    }

    /// [`Self::effect`] for a board that still holds the request it read
    /// from [`Self::in_flight`] at this same edge.
    ///
    /// # Errors
    /// As [`Self::effect`].
    #[inline]
    pub fn effect_on(
        &mut self,
        proposal: Proposal,
        at: u64,
        apply: impl FnOnce(Proposal) -> u8,
    ) -> Result<Transfer, BusError> {
        debug_assert_eq!(proposal, self.current_request());
        let receipt = self.effect_receipt(proposal.id, at)?;
        let read = apply(proposal);
        let data = match proposal.direction {
            Direction::Read => read,
            Direction::Write(value) => value,
        };
        receipt.data = Some(data);
        Ok(Transfer { proposal, data })
    }

    /// Record the byte from a strobe the board already decoded and applied.
    /// For writes the caller passes the byte driven by the proposal.
    ///
    /// # Errors
    /// The identified effect must be due and previously unconsumed.
    pub fn capture_effect(&mut self, id: u64, at: u64, data: u8) -> Result<(), BusError> {
        self.effect_receipt(id, at)?.data = Some(data);
        Ok(())
    }

    fn effect_receipt(&mut self, id: u64, at: u64) -> Result<&mut Receipt, BusError> {
        let receipt = self.receipt_mut(id)?;
        if receipt.timing.effect != Some(at) || receipt.data.is_some() {
            return Err(BusError::PhaseNotDue);
        }
        Ok(receipt)
    }

    /// Deliver the captured byte and lines once, returning elapsed board
    /// service in ticks. The board has already accounted for those ticks.
    ///
    /// # Errors
    /// Both sample and effect must have happened and the end must be due.
    #[allow(clippy::inline_always)]
    // The board loop calls this per bus cycle from one Play and one observed instantiation. Both must keep it inline.
    #[inline(always)]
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

    /// Deliver the sampled byte and lines of the current occupied cycle.
    ///
    /// # Errors
    /// The board must have captured the effect and sample, and the cycle
    /// must end at this tick.
    #[inline]
    pub fn complete_current(&mut self, at: u64) -> Result<u64, BusError> {
        self.complete(self.state.id, at)
    }

    /// Complete a cycle whose board grant, strobe and line sample are settled.
    /// Pass the sampled read byte or the byte driven by the write proposal.
    /// The resulting CPU state is bit-identical to grant, sample, effect
    /// and completion of the same cycle, including the empty receipt and
    /// the next proposal. The board must keep the completion edge strictly
    /// inside its current observation boundary.
    ///
    /// # Errors
    /// Returns `WrongRequest` for reset, an occupied receipt, or a stale
    /// proposal identity. Returns `PhaseNotDue` if RDY holds the read or
    /// SALLY's HALT input is asserted. An error leaves the CPU unchanged.
    #[inline]
    pub fn complete_uninterrupted(
        &mut self,
        id: u64,
        data: u8,
        lines: Lines,
        pins: GrantPins,
    ) -> Result<(), BusError> {
        if !self.offers(id) {
            return Err(BusError::WrongRequest);
        }
        if (P::ID == Sally::ID && pins.halt_low)
            || (pins.rdy_low && self.current_request().would_read_now())
        {
            return Err(BusError::PhaseNotDue);
        }
        self.advance(data, lines);
        Ok(())
    }

    /// The id of an occupied cycle, without rebuilding its request.
    #[must_use]
    pub const fn occupied(&self) -> Option<u64> {
        if self.state.receipt.is_some() {
            Some(self.state.id)
        } else {
            None
        }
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

impl Cpu<Sally> {
    /// Begin an uninterrupted, pre-arbitrated slot. The board must have
    /// granted the bus, released RES and included both halves in the run.
    /// Any previous receipt must have both its byte and lines captured and
    /// be due at `at`. Finish with [`Self::sample_granted_slot`] before
    /// exposing CPU state or making any other CPU call.
    ///
    /// # Panics
    /// Panics if the previous occupied cycle has no effect byte or line sample.
    #[must_use]
    #[allow(clippy::inline_always)]
    // Two boards instantiate the arbiter loop. A separate copy raised the 5200's cost per field.
    #[inline(always)]
    pub fn begin_granted_slot(&mut self, at: u64) -> (u16, Direction) {
        if let Some(receipt) = &self.state.receipt {
            debug_assert_eq!(receipt.timing.end, Some(at));
            if let (Some(data), Some(lines)) = (receipt.data, receipt.lines) {
                self.state.receipt = None;
                self.advance(data, lines);
            } else {
                unreachable!("previous SALLY transfer must be sampled");
            }
        }
        debug_assert!(self.offers(self.state.id));
        let (address, direction, _) = self.request_access();
        (self.driven_address(address), direction)
    }

    /// Record the effect byte and pin sample of a slot begun with
    /// [`Self::begin_granted_slot`]. Pass the byte driven by the CPU for a
    /// write and its sampled bus byte for a read. Both effects occur at
    /// `phi2`, with `at <= phi2 < end`.
    ///
    /// # Panics
    /// Debug builds check that the CPU can grant a cycle and the edges are ordered.
    #[inline]
    pub fn sample_granted_slot(&mut self, at: u64, phi2: u64, end: u64, data: u8, lines: Lines) {
        debug_assert!(self.offers(self.state.id));
        debug_assert!(at <= phi2 && phi2 < end);
        self.state.receipt = Some(Receipt {
            grant: at,
            timing: Timing::timed(phi2, phi2, end),
            data: Some(data),
            lines: Some(lines),
        });
    }

    /// Sample a denied slot without constructing its bus pins. SALLY can
    /// hold every offered cycle, and offers none while RES is asserted.
    #[inline]
    pub fn hold_offered_cycle(&mut self, lines: Lines) {
        if self.offers(self.state.id) {
            self.on_hold(lines);
        }
    }
}
