// SPDX-License-Identifier: MPL-2.0
//! One shared resource on one clock grid (ADR-0088). The board projects its
//! saved fields into [`Ownership`] and supplies all live contenders together.
//! This helper owns no queue, clock, transaction or device.
//!
//! 1. Settle returns, resets and changes first. Collapse channels belonging
//!    to one master before choosing. A deadline alone confers no priority.
//! 2. Only [`Decision::Granted`] starts a new hold. Deliver the transaction
//!    receipt at that edge. Keep an existing hold until explicit release.
//! 3. For a slot bus, arbitrate each slot. A processor waiting between beats
//!    keeps its open transfer even while another master owns the resource.
//!
//! See `crates/top-bus/src/arbitration.rs:1` for the one-CPU projection and
//! `crates/top-bus/src/record.rs:25` for the separate transaction lifecycle.

use core::num::NonZeroU64;

use crate::{CycleKind, MasterId, SampleAt, Timing};

/// Order within the best priority class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Order {
    Fixed,
    RoundRobin,
}

/// Read-only board policy. Answers must be stable throughout a decision.
pub trait Policy {
    fn order(&self) -> Order;
    /// Stable bus tie rank, lowest first. Master ID breaks equal ranks.
    fn rank(&self, master: MasterId) -> u8;
    /// Minimum bus ticks from release to grant for distinct masters.
    fn handover(&self, from: MasterId, to: MasterId) -> u64;
}

/// A hold lasts until release, which can span several beats or a locked pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hold {
    Transfer,
    Dma,
}

/// One eligible start. Omit a withdrawn request from the next decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub master: MasterId,
    /// Retry token of the acquisition. Never used for ordering. The board
    /// must not reuse this master's token while a release for an earlier
    /// acquisition can still arrive, including after reset or wraparound.
    pub seq: u32,
    /// Lower values take precedence over the tie policy.
    pub priority: u8,
    pub hold: Hold,
}

/// Board-owned projection. A full bus reset restores [`Self::Reset`] after
/// settling outstanding effects. A single processor reset need not free it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Ownership {
    #[default]
    Reset,
    Held {
        owner: Request,
        since: u64,
    },
    Released {
        master: MasterId,
        at: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Idle,
    /// Newly acquired at this edge.
    Granted(Request),
    /// Existing receipt. No new charge, reservation or rotation.
    Held(Request),
    /// Bus ticks left if the same contender still wins. Recheck on changes.
    Handover {
        remaining: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invalid {
    BeforeTransition,
    DuplicateMaster(MasterId),
}

impl Ownership {
    /// Decide at an absolute bus tick. For a multi-resource request, stage
    /// on copies until every required grant can commit together.
    ///
    /// # Errors
    /// Refuses time before the saved transition or duplicate contenders on
    /// a free bus. Leaves ownership unchanged on error.
    pub fn arbitrate(
        &mut self,
        at: u64,
        policy: &impl Policy,
        contenders: &[Request],
    ) -> Result<Decision, Invalid> {
        let previous = match *self {
            Self::Reset => None,
            Self::Held { owner, since } => {
                return if at < since {
                    Err(Invalid::BeforeTransition)
                } else {
                    Ok(Decision::Held(owner))
                };
            }
            Self::Released { master, at: end } => {
                let elapsed = at.checked_sub(end).ok_or(Invalid::BeforeTransition)?;
                Some((master, elapsed))
            }
        };
        let cursor = previous.map(|(master, _)| master);
        let Some(owner) = select(policy, cursor, contenders)? else {
            return Ok(Decision::Idle);
        };
        if let Some((from, elapsed)) = previous.filter(|&(from, _)| from != owner.master) {
            let remaining = policy.handover(from, owner.master).saturating_sub(elapsed);
            if remaining != 0 {
                return Ok(Decision::Handover { remaining });
            }
        }
        *self = Self::Held { owner, since: at };
        Ok(Decision::Granted(owner))
    }

    /// Match the acquisition's master and token even after a priority change.
    /// The board must observe [`Request::seq`]'s lifetime rule. A repeated
    /// release at the tick of reacquisition cannot be distinguished by time.
    #[must_use = "a rejected release leaves ownership unchanged"]
    pub fn release(&mut self, master: MasterId, seq: u32, at: u64) -> bool {
        let Self::Held { owner, since } = *self else {
            return false;
        };
        if owner.master != master || owner.seq != seq || at < since {
            return false;
        }
        *self = Self::Released { master, at };
        true
    }
}

fn select(
    policy: &impl Policy,
    previous: Option<MasterId>,
    contenders: &[Request],
) -> Result<Option<Request>, Invalid> {
    let rank = |id| (policy.rank(id), id);
    let cursor = previous
        .filter(|_| policy.order() == Order::RoundRobin)
        .map(rank);
    let mut best = None;
    // One bit for each possible u8 identity, independent of kernel mask limits.
    let mut seen = [0_u64; 4];
    for &request in contenders {
        let word = &mut seen[usize::from(request.master / 64)];
        let bit = 1_u64 << (request.master % 64);
        if *word & bit != 0 {
            return Err(Invalid::DuplicateMaster(request.master));
        }
        *word |= bit;
        let position = rank(request.master);
        let wrapped = cursor.is_some_and(|last| position <= last);
        let key = (request.priority, wrapped, position);
        if best.is_none_or(|(old, _)| key < old) {
            best = Some((key, request));
        }
    }
    Ok(best.map(|(_, winner)| winner))
}

/// Mutually exclusive attribution of one elapsed interval (ADR-0088 §7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitCause {
    Arbitration,
    DmaHold,
    Handover,
    Fetch,
    External,
}

impl Decision {
    /// Why an eligible request lost this slot. A winner's own READY wait
    /// belongs to the target, separately from arbitration. For a locked pair
    /// use the original acquisition token throughout, even on the write.
    #[must_use]
    pub fn wait_for(self, master: MasterId, seq: u32) -> Option<WaitCause> {
        match self {
            Self::Idle => None,
            Self::Handover { .. } => Some(WaitCause::Handover),
            Self::Granted(owner) | Self::Held(owner) => {
                if (master, seq) == (owner.master, owner.seq) {
                    return None;
                }
                Some(match owner.hold {
                    Hold::Transfer => WaitCause::Arbitration,
                    Hold::Dma => WaitCause::DmaHold,
                })
            }
        }
    }
}

/// A delay in clocks of the waiting master. The board converts slot lengths
/// to this grid and saves any remainder across a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stall {
    pub cause: WaitCause,
    pub clocks: u32,
}

impl Stall {
    /// Consume at most the clocks available before the next change or cut.
    /// Only the returned portion is attributable to this interval.
    #[must_use]
    pub fn take(&mut self, available: u32) -> Self {
        let clocks = self.clocks.min(available);
        self.clocks -= clocks;
        Self {
            cause: self.cause,
            clocks,
        }
    }
}

/// Board waits for a closed cycle with a sample relative to its end
/// (ADR-0045 §4). The board decodes the target for each external hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CycleWaits {
    pub fetch: u32,
    pub external: u32,
}

impl CycleWaits {
    /// Durations by cause in processor clocks. Attribute only the part
    /// actually elapsed, even if the whole cycle was charged at grant.
    #[must_use]
    pub fn stalls(self, kind: CycleKind) -> [Stall; 2] {
        let fetch = if kind == CycleKind::Fetch {
            self.fetch
        } else {
            0
        };
        [
            Stall {
                cause: WaitCause::Fetch,
                clocks: fetch,
            },
            Stall {
                cause: WaitCause::External,
                clocks: self.external,
            },
        ]
    }

    /// Apply once before grant. A fetch wait moves the effect and tail.
    /// An external hold moves only the tail, leaving the effect in place.
    /// Returns timing and charged clocks, or `None` on overflow or invalid
    /// or open input. Do not use for a grant-relative sample.
    #[must_use]
    pub fn apply(
        self,
        kind: CycleKind,
        period: NonZeroU64,
        timing: Timing,
        charged: u32,
    ) -> Option<(Timing, u32)> {
        if !timing.valid_for(timing.grant) || charged == 0 {
            return None;
        }
        let [fetch, external] = self.stalls(kind);
        let total = fetch.clocks.checked_add(external.clocks)?;
        let tail = u64::from(total).checked_mul(period.get())?;
        let delay = u64::from(fetch.clocks).checked_mul(period.get())?;
        let effect = timing.effect?.checked_add(delay)?;
        let end = timing.end?.checked_add(tail)?;
        let sample = match timing.sample {
            SampleAt::None => SampleAt::None,
            SampleAt::At(at) => SampleAt::At(at.checked_add(tail)?),
            SampleAt::Open => return None,
        };
        Some((
            Timing {
                grant: timing.grant,
                sample,
                effect: Some(effect),
                end: Some(end),
            },
            charged.checked_add(total)?,
        ))
    }
}

#[cfg(test)]
mod tests;
