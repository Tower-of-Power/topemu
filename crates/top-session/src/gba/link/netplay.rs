// SPDX-License-Identifier: MPL-2.0
//! Transport-neutral rollback of the complete GBA link composition (ADR-0034).
//!
//! Like the Game Gear pair, recovery transports one Positional image of the
//! entire cable and every seat. The transport authenticates the peer,
//! assigns seats and combines their inputs into one ordered list per slice.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};

use top_core::gba::{GbaCut, GbaInput, GbaLinkExt, InputError, SeatId, cart::RtcSeed};
use top_host_api::{StateContext, StateError};
use top_state::StateHash;

use super::{
    super::{GbaCartInputs, GbaNetplayOutcome, GbaNetplayPolicy, GbaRunError, saves::GbaSaveKey},
    GbaLinkCheckpoint, GbaLinkSession, GbaLinkSliceOutput, GbaLinkTopology,
};

pub const GBA_LINK_NETPLAY_VERSION: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaLinkNetplayMode {
    Replicated,
    DistributedSio,
}

/// What every seat and the cable started from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaLinkColdStart {
    pub topology: GbaLinkTopology,
    /// Fingerprint of ordered seat firmware, content, wiring and cable schema.
    pub machine: [u8; 16],
    pub seats: Vec<GbaCartInputs>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaLinkPeerIdentity {
    /// The link assembly runs the reference model on every seat.
    pub execution: top_host_api::ExecutionIdentity,
    pub version: u8,
    pub mode: GbaLinkNetplayMode,
    pub cold: GbaLinkColdStart,
    pub opening_hash: StateHash,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbaLinkNetplayInput {
    /// Reference edges from the opening cut of the named slice. Replaying a
    /// shifted slice applies its inputs with the same offsets. Zero is valid,
    /// and the offset must be less than the slice duration.
    pub offset: u64,
    pub seat: SeatId,
    pub input: GbaInput,
}

/// The first unconfirmed slice and the canonical state at its opening cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbaLinkFrontier {
    pub next_slice: u64,
    pub cut: GbaCut,
    pub hash: StateHash,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaLinkNetplayError {
    DistributedSio,
    Incompatible,
    Refused,
    InvalidSlice,
    WindowFull,
    State(StateError),
    Input(InputError),
    Run(GbaRunError),
}

impl From<StateError> for GbaLinkNetplayError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

pub struct GbaLinkNetplaySave {
    pub key: GbaSaveKey,
    pub bytes: Box<[u8]>,
    pub rtc: Option<RtcSeed>,
}

/// The unbroken authoritative output prefix, delivered one slice at a time.
pub struct GbaLinkConfirmedSlice {
    pub index: u64,
    pub state_hash: StateHash,
    pub output: GbaLinkSliceOutput,
    /// Position matches the ordered seat array. Each entry belongs to the
    /// slice end, even if the simulator has already predicted a later cut.
    pub saves: Vec<Option<GbaLinkNetplaySave>>,
}

/// A snapshot from the transport's authenticated resync authority.
pub struct GbaLinkResync {
    pub identity: GbaLinkPeerIdentity,
    pub frontier: GbaLinkFrontier,
    pub state: Vec<u8>,
}

type Inputs = Box<[GbaLinkNetplayInput]>;
type Error = GbaLinkNetplayError;

struct Pending {
    start: GbaLinkCheckpoint,
    inputs: Inputs,
    actual: bool,
    completed: GbaLinkConfirmedSlice,
}

/// Owns the entire cable session. The transport supplies complete input lists
/// in (offset, seat) order and preserves list order within each tie. All
/// seats, including the local seats, use the same path.
pub struct GbaLinkNetplay {
    session: GbaLinkSession,
    identity: GbaLinkPeerIdentity,
    policy: GbaNetplayPolicy,
    next: u64,
    frontier: GbaLinkFrontier,
    confirmed_state: Vec<u8>,
    confirmed_inputs: VecDeque<(u64, Inputs)>,
    pending: VecDeque<Pending>,
    outputs: VecDeque<GbaLinkConfirmedSlice>,
    resync_needed: bool,
}

impl GbaLinkSession {
    /// Obtain the cold handshake for all ordered seats before admitting input.
    ///
    /// # Errors
    /// Refuses a started session and noncanonical state.
    pub fn netplay_identity(&mut self) -> Result<GbaLinkPeerIdentity, Error> {
        let admitted = (0u8..)
            .zip(&self.seats)
            .any(|(seat, _)| self.system.gba_link_last_input_seq(SeatId(seat)).is_some());
        if self.cut().edge() != 0 || self.saves_detached || admitted {
            return Err(Error::Refused);
        }
        Ok(GbaLinkPeerIdentity {
            execution: top_host_api::ExecutionIdentity::Exact,
            version: GBA_LINK_NETPLAY_VERSION,
            mode: GbaLinkNetplayMode::Replicated,
            cold: GbaLinkColdStart {
                topology: self.topology,
                machine: self.system.gba_link_fingerprint(),
                seats: self.seats.iter().map(|seat| seat.cold.clone()).collect(),
            },
            opening_hash: self.state_hash()?,
        })
    }
}

impl GbaLinkNetplay {
    /// Verify the peer's complete cold evidence before admitting any input.
    ///
    /// # Errors
    /// Refuses different identities, distributed serial, an empty rollback
    /// window and sessions that have already started.
    pub fn new(
        mut session: GbaLinkSession,
        peer: &GbaLinkPeerIdentity,
        policy: GbaNetplayPolicy,
    ) -> Result<Self, Error> {
        if peer.mode == GbaLinkNetplayMode::DistributedSio {
            return Err(Error::DistributedSio);
        }
        let identity = session.netplay_identity()?;
        if &identity != peer {
            return Err(Error::Incompatible);
        }
        if policy.rollback_fields == 0 {
            return Err(Error::Refused);
        }
        session.disable_rewind();
        session.saves_detached = true;
        let confirmed_state = session.save_bytes(StateContext::Netplay)?;
        let frontier = GbaLinkFrontier {
            next_slice: 0,
            cut: session.cut(),
            hash: identity.opening_hash,
        };
        Ok(Self {
            session,
            identity,
            policy,
            next: 0,
            frontier,
            confirmed_state,
            confirmed_inputs: VecDeque::new(),
            pending: VecDeque::new(),
            outputs: VecDeque::new(),
            resync_needed: false,
        })
    }

    #[must_use]
    pub const fn peer_identity(&self) -> &GbaLinkPeerIdentity {
        &self.identity
    }

    #[must_use]
    pub const fn next_slice(&self) -> u64 {
        self.next
    }

    #[must_use]
    pub const fn simulated_cut(&self) -> GbaCut {
        self.session.cut()
    }

    #[must_use]
    pub const fn confirmed_frontier(&self) -> GbaLinkFrontier {
        self.frontier
    }

    pub fn take_confirmed(&mut self) -> Option<GbaLinkConfirmedSlice> {
        self.outputs.pop_front()
    }

    /// Run a predicted or complete authoritative slice. The configured
    /// window bounds the combined prediction and confirmed output queues.
    ///
    /// # Errors
    /// Refuses a full window, inputs outside the slice, and a pending resync.
    pub fn advance(&mut self, inputs: &[GbaLinkNetplayInput], actual: bool) -> Result<u64, Error> {
        if self.resync_needed {
            return Err(Error::Refused);
        }
        if self.pending.len() + self.outputs.len() >= self.policy.rollback_fields {
            return Err(Error::WindowFull);
        }
        let index = self.next;
        let next = index.checked_add(1).ok_or(Error::InvalidSlice)?;
        let mut pending = run(&mut self.session, index, inputs, actual)?;
        let state = if actual && self.pending.is_empty() {
            match self.session.save_bytes(StateContext::Netplay) {
                Ok(state) => Some(state),
                Err(error) => {
                    self.session.restore_private(&mut pending.start)?;
                    return Err(error.into());
                }
            }
        } else {
            None
        };
        self.pending.push_back(pending);
        self.next = next;
        self.publish(state);
        Ok(index)
    }

    /// Admit a complete authoritative slice, possibly out of delivery order.
    /// A failed replay restores the original speculative cut and video prefix.
    ///
    /// # Errors
    /// Refuses skipped slices, invalid input and a full window.
    pub fn receive(
        &mut self,
        slice: u64,
        inputs: &[GbaLinkNetplayInput],
    ) -> Result<GbaNetplayOutcome, Error> {
        if self.resync_needed {
            return Ok(GbaNetplayOutcome::ResyncRequired);
        }
        validate_inputs(inputs, self.session.seats.len())?;
        if slice < self.frontier.next_slice {
            if self
                .confirmed_inputs
                .iter()
                .any(|(index, actual)| *index == slice && &**actual == inputs)
            {
                return Ok(GbaNetplayOutcome::Matched);
            }
            return Ok(self.require_resync());
        }
        if slice == self.next {
            self.advance(inputs, true)?;
            return Ok(GbaNetplayOutcome::Matched);
        }
        let offset =
            usize::try_from(slice - self.frontier.next_slice).map_err(|_| Error::InvalidSlice)?;
        let pending = self.pending.get(offset).ok_or(Error::InvalidSlice)?;
        if pending.inputs.as_ref() == inputs {
            self.confirm_matching(offset)?;
            return Ok(GbaNetplayOutcome::Matched);
        }
        if pending.actual {
            return Ok(self.require_resync());
        }
        self.replay(slice, offset, inputs)
    }

    fn confirm_matching(&mut self, offset: usize) -> Result<(), Error> {
        let state = if offset == 0 {
            Some(confirmed_state(
                &mut self.session,
                self.pending.iter_mut().skip(1),
            )?)
        } else {
            None
        };
        self.pending[offset].actual = true;
        self.publish(state);
        Ok(())
    }

    fn replay(
        &mut self,
        slice: u64,
        offset: usize,
        inputs: &[GbaLinkNetplayInput],
    ) -> Result<GbaNetplayOutcome, Error> {
        let mut endpoint = self.session.checkpoint()?;
        self.session
            .restore_private(&mut self.pending[offset].start)?;
        let replay = (|| {
            let mut rebuilt = VecDeque::new();
            rebuilt.push_back(run(&mut self.session, slice, inputs, true)?);
            for old in self.pending.iter().skip(offset + 1) {
                rebuilt.push_back(run(
                    &mut self.session,
                    old.completed.index,
                    &old.inputs,
                    old.actual,
                )?);
            }
            let state = if offset == 0 {
                Some(confirmed_state(
                    &mut self.session,
                    rebuilt.iter_mut().skip(1),
                )?)
            } else {
                None
            };
            Ok((rebuilt, state))
        })();
        let (mut rebuilt, state) = match replay {
            Ok(result) => result,
            Err(error) => {
                self.session.restore_private(&mut endpoint)?;
                return Err(error);
            }
        };
        let fields = rebuilt.len();
        self.pending.truncate(offset);
        self.pending.append(&mut rebuilt);
        self.publish(state);
        Ok(GbaNetplayOutcome::RolledBack { fields })
    }

    fn publish(&mut self, state: Option<Vec<u8>>) {
        let Some(state) = state else { return };
        while self.pending.front().is_some_and(|entry| entry.actual) {
            let Some(entry) = self.pending.pop_front() else {
                break;
            };
            self.frontier = GbaLinkFrontier {
                next_slice: entry.completed.index + 1,
                cut: entry.completed.output.end,
                hash: entry.completed.state_hash,
            };
            self.confirmed_inputs
                .push_back((entry.completed.index, entry.inputs));
            if self.confirmed_inputs.len() > self.policy.rollback_fields {
                self.confirmed_inputs.pop_front();
            }
            self.outputs.push_back(entry.completed);
        }
        self.confirmed_state = state;
    }

    #[must_use]
    pub fn resync_snapshot(&self) -> GbaLinkResync {
        GbaLinkResync {
            identity: self.identity.clone(),
            frontier: self.frontier,
            state: self.confirmed_state.clone(),
        }
    }

    /// Freeze prediction after a transport-detected confirmed hash mismatch.
    pub fn request_resync(&mut self) {
        self.resync_needed = true;
    }

    fn require_resync(&mut self) -> GbaNetplayOutcome {
        self.request_resync();
        GbaNetplayOutcome::ResyncRequired
    }

    /// Install a complete peer image and its matching confirmed frontier.
    /// The first picture from each seat may have an incomplete prefix.
    ///
    /// # Errors
    /// Refuses unauthorized resync, backward or incompatible snapshots, and
    /// images whose cut or canonical hash differs from the advertised value.
    pub fn install_resync(&mut self, snapshot: GbaLinkResync) -> Result<(), Error> {
        if !self.resync_needed || !self.policy.allow_resync {
            return Err(Error::Refused);
        }
        if snapshot.identity.mode == GbaLinkNetplayMode::DistributedSio {
            return Err(Error::DistributedSio);
        }
        if snapshot.identity != self.identity {
            return Err(Error::Incompatible);
        }
        let frontier = snapshot.frontier;
        if frontier.next_slice < self.frontier.next_slice
            || frontier.cut < self.frontier.cut
            || (frontier.next_slice > self.frontier.next_slice && frontier.cut == self.frontier.cut)
            || frontier.cut.edge() == u64::MAX
            || frontier.next_slice == u64::MAX
        {
            return Err(Error::InvalidSlice);
        }
        let mut endpoint = self.session.checkpoint()?;
        self.session
            .install_bytes(StateContext::Netplay, &snapshot.state)?;
        let check = self.session.state_hash();
        if self.session.cut() != frontier.cut || check != Ok(frontier.hash) {
            self.session.restore_private(&mut endpoint)?;
            check?;
            return Err(Error::InvalidSlice);
        }
        self.next = frontier.next_slice;
        self.frontier = frontier;
        self.confirmed_state = snapshot.state;
        self.pending.clear();
        self.confirmed_inputs.clear();
        self.outputs.clear();
        self.resync_needed = false;
        Ok(())
    }
}

/// Save the endpoint of the contiguous authoritative prefix. The caller has
/// already established that its first entry is authoritative. When a later
/// slice is still speculative, its opening Slot is the confirmed endpoint.
fn confirmed_state<'a>(
    session: &mut GbaLinkSession,
    mut later: impl Iterator<Item = &'a mut Pending>,
) -> Result<Vec<u8>, Error> {
    let Some(next) = later.find(|entry| !entry.actual) else {
        return Ok(session.save_bytes(StateContext::Netplay)?);
    };
    let mut endpoint = session.checkpoint()?;
    session.restore_private(&mut next.start)?;
    let state = session.save_bytes(StateContext::Netplay);
    session.restore_private(&mut endpoint)?;
    Ok(state?)
}

fn validate_inputs(inputs: &[GbaLinkNetplayInput], count: usize) -> Result<(), Error> {
    if inputs
        .iter()
        .any(|entry| matches!(entry.input, GbaInput::ExternalSio(_)))
    {
        return Err(Error::DistributedSio);
    }
    if inputs
        .iter()
        .any(|entry| usize::from(entry.seat.0) >= count)
    {
        return Err(Error::Input(InputError::WrongSeat));
    }
    if inputs
        .windows(2)
        .any(|pair| (pair[0].offset, pair[0].seat) > (pair[1].offset, pair[1].seat))
    {
        return Err(Error::Input(InputError::OutOfOrder));
    }
    Ok(())
}

fn run(
    session: &mut GbaLinkSession,
    index: u64,
    inputs: &[GbaLinkNetplayInput],
    actual: bool,
) -> Result<Pending, Error> {
    validate_inputs(inputs, session.seats.len())?;
    let mut start = session.checkpoint()?;
    let result = run_slice(session, index, inputs);
    let completed = match result {
        Ok(completed) => completed,
        Err(error) => {
            session.restore_private(&mut start)?;
            return Err(error);
        }
    };
    Ok(Pending {
        start,
        inputs: inputs.into(),
        actual,
        completed,
    })
}

fn run_slice(
    session: &mut GbaLinkSession,
    index: u64,
    inputs: &[GbaLinkNetplayInput],
) -> Result<GbaLinkConfirmedSlice, Error> {
    let start = session.cut();
    for input in inputs {
        let at = start
            .edge()
            .checked_add(input.offset)
            .ok_or(Error::InvalidSlice)?;
        session
            .push_input(input.seat, GbaCut::new(at), input.input)
            .map_err(Error::Input)?;
    }
    let cut = session
        .system
        .run_gba_link_slice(&mut session.capture)
        .map_err(Error::Run)?;
    if inputs
        .last()
        .is_some_and(|last| last.offset >= cut.edge() - start.edge())
    {
        return Err(Error::InvalidSlice);
    }
    let output = session.finish_slice(start).ok_or(Error::InvalidSlice)?;
    let state_hash = session.state_hash()?;
    let saves = (0u8..)
        .zip(&session.seats)
        .map(|(seat, _)| {
            session
                .save_at_cut(SeatId(seat))
                .map(|save| GbaLinkNetplaySave {
                    key: save.key,
                    bytes: save.bytes.into(),
                    rtc: save.rtc,
                })
        })
        .collect();
    Ok(GbaLinkConfirmedSlice {
        index,
        state_hash,
        output,
        saves,
    })
}

#[cfg(test)]
mod tests;
