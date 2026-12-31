// SPDX-License-Identifier: MPL-2.0
//! Standalone replicated GBA netplay. Transport owns packet delivery and peer
//! authentication. This driver owns the rollback window and confirmed outputs.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};

use sha2::{Digest, Sha256};
use top_core::gba::{GbaCut, GbaExt, GbaInput, InputError, cart::RtcSeed};
use top_host_api::{CoreSession, FrameRef, PcmBatch, StateContext, StateError};

use crate::IntegrityClaim;

use super::{
    GbaCartInputs, GbaCheckpoint, GbaFieldEvidence, GbaRunError, GbaSession, PCM_RATE, Picture,
};

/// The machine that both peers start, before any input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaColdMachine {
    /// Fingerprint of the effective media, BIOS, resolved wiring and schema.
    pub machine: [u8; 16],
    pub cold: GbaCartInputs,
}

pub type GbaPeerIdentity = crate::execution::PeerEvidence<GbaColdMachine>;

impl GbaSession {
    /// Cold netplay evidence, including the actual opening cut.
    ///
    /// # Errors
    /// Requires a canonical, untouched cold start with a reported schedule.
    pub fn netplay_identity(&mut self) -> Result<GbaPeerIdentity, GbaNetplayError> {
        if self.gate.is_tainted(self.cut().edge())
            || self.system.gba_last_input_seq().is_some()
            || self.live_cheats()
            || self.debugger.is_some()
            || self.saves_detached
        {
            return Err(GbaNetplayError::Refused);
        }
        Ok(GbaPeerIdentity {
            machine: GbaColdMachine {
                machine: self.system.gba_fingerprint(),
                cold: self.cold.clone(),
            },
            execution: self.execution().ok_or(GbaNetplayError::Refused)?,
            initial_durable: Sha256::digest(self.cold.save.as_deref().unwrap_or_default()).into(),
            initial_state: self.state_hash()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbaNetplayPolicy {
    pub rollback_fields: usize,
    pub allow_resync: bool,
}

impl Default for GbaNetplayPolicy {
    fn default() -> Self {
        Self {
            rollback_fields: 8,
            allow_resync: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaNetplayError {
    Incompatible,
    Refused,
    InvalidFrame,
    WindowFull,
    State(StateError),
    Input(InputError),
    Run(GbaRunError),
}

impl From<StateError> for GbaNetplayError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaNetplayOutcome {
    Matched,
    RolledBack { fields: usize },
    ResyncRequired,
}

/// Output of one contiguous confirmed field, including durable data at that cut.
pub struct GbaConfirmedField {
    pub index: u64,
    pub cut: GbaCut,
    pub evidence: GbaFieldEvidence,
    pub state_hash: top_state::StateHash,
    /// Motor duty of the field on rumble boards. Only confirmed fields reach
    /// the host, so a rolled-back field never drives the motor.
    pub rumble: Option<u16>,
    pub backup: Box<[u8]>,
    pub rtc: Option<RtcSeed>,
    picture: Picture,
    pcm: Vec<[i16; 2]>,
    first_pcm: u64,
}

impl GbaConfirmedField {
    #[must_use]
    pub fn video(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    #[must_use]
    pub fn audio(&self) -> PcmBatch<'_> {
        PcmBatch {
            first: self.first_pcm,
            rate: PCM_RATE,
            frames: &self.pcm,
        }
    }
}

/// A host-authenticated snapshot at a confirmed frontier.
pub struct GbaResync {
    pub identity: GbaPeerIdentity,
    pub next_field: u64,
    pub cut: GbaCut,
    pub state: Vec<u8>,
}

struct Pending {
    start: GbaCheckpoint,
    input: Box<[GbaInput]>,
    actual: bool,
    output: GbaConfirmedField,
    /// Log-port lines, printed only once the field is confirmed.
    log: super::console::Log,
}

/// The defining input of a field is an ordered list sampled at its opening
/// cut. Both peers replicate the same standalone machine and input list.
pub struct GbaNetplay {
    opening: GbaPeerIdentity,
    session: GbaSession,
    policy: GbaNetplayPolicy,
    next: u64,
    confirmed: u64,
    pending: VecDeque<Pending>,
    outputs: VecDeque<GbaConfirmedField>,
    confirmed_state: Vec<u8>,
    confirmed_inputs: VecDeque<(u64, Box<[GbaInput]>)>,
    confirmed_cut: GbaCut,
    resync_needed: bool,
}

impl GbaNetplay {
    /// Compare complete cold evidence before taking ownership of the session.
    /// Open play passes an unclaimed session. A Ranked session enters its
    /// claim before this call. It ends at the
    /// first desync, before any peer state is accepted.
    ///
    /// # Errors
    /// Refuses incompatible identities, sessions that already started and
    /// sessions under a claim other than Ranked.
    pub fn new(
        mut session: GbaSession,
        peer: &GbaPeerIdentity,
        policy: GbaNetplayPolicy,
    ) -> Result<Self, GbaNetplayError> {
        if policy.rollback_fields == 0
            || matches!(
                session.active_integrity_claim(),
                Some(IntegrityClaim::Hardcore | IntegrityClaim::Verify)
            )
        {
            return Err(GbaNetplayError::Refused);
        }
        let opening = session.netplay_identity()?;
        let ranked = session.active_integrity_claim() == Some(IntegrityClaim::Ranked);
        opening
            .check(Some(peer), ranked)
            .map_err(|error| match error {
                StateError::Incompatible => GbaNetplayError::Incompatible,
                StateError::Refused => GbaNetplayError::Refused,
                other => GbaNetplayError::State(other),
            })?;
        session.set_run_ahead(None);
        session.disable_rewind();
        session.saves_detached = true;
        let confirmed_state = session.save_bytes(StateContext::Netplay)?;
        let confirmed_cut = session.cut();
        Ok(Self {
            opening,
            session,
            policy,
            next: 0,
            confirmed: 0,
            pending: VecDeque::new(),
            outputs: VecDeque::new(),
            confirmed_state,
            confirmed_inputs: VecDeque::new(),
            confirmed_cut,
            resync_needed: false,
        })
    }

    #[must_use]
    pub fn peer_identity(&self) -> GbaPeerIdentity {
        self.opening.clone()
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.session.active_integrity_claim()
    }

    #[must_use]
    pub const fn next_field(&self) -> u64 {
        self.next
    }

    #[must_use]
    pub const fn confirmed_frontier(&self) -> u64 {
        self.confirmed
    }

    pub fn take_confirmed(&mut self) -> Option<GbaConfirmedField> {
        self.outputs.pop_front()
    }

    /// Advance one predicted or actual field, retaining its rollback image.
    ///
    /// # Errors
    /// Refuses a full window and invalid input, leaving the cut intact.
    pub fn advance(&mut self, input: &[GbaInput], actual: bool) -> Result<u64, GbaNetplayError> {
        if self.resync_needed {
            return Err(GbaNetplayError::Refused);
        }
        self.publish()?;
        if self.pending.len() >= self.policy.rollback_fields
            || self.outputs.len() >= self.policy.rollback_fields
        {
            return Err(GbaNetplayError::WindowFull);
        }
        let index = self.next;
        let next = index.checked_add(1).ok_or(GbaNetplayError::InvalidFrame)?;
        let pending = self.run(index, input, actual)?;
        self.pending.push_back(pending);
        self.next = next;
        self.publish()?;
        Ok(index)
    }

    /// Reconcile an authoritative field within the rollback window.
    ///
    /// # Errors
    /// Refuses forward jumps and invalid input. A failed replay restores the
    /// original speculative endpoint and keeps the original journals.
    pub fn receive(
        &mut self,
        field: u64,
        input: &[GbaInput],
    ) -> Result<GbaNetplayOutcome, GbaNetplayError> {
        if self.resync_needed {
            return Ok(GbaNetplayOutcome::ResyncRequired);
        }
        if field < self.confirmed {
            if self
                .confirmed_inputs
                .iter()
                .any(|(index, actual)| *index == field && &**actual == input)
            {
                return Ok(GbaNetplayOutcome::Matched);
            }
            self.request_resync();
            return Ok(GbaNetplayOutcome::ResyncRequired);
        }
        if field == self.next {
            self.advance(input, true)?;
            return Ok(GbaNetplayOutcome::Matched);
        }
        let offset = field
            .checked_sub(self.confirmed)
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or(GbaNetplayError::InvalidFrame)?;
        let pending = self
            .pending
            .get_mut(offset)
            .ok_or(GbaNetplayError::InvalidFrame)?;
        if pending.input.as_ref() == input {
            pending.actual = true;
            self.publish()?;
            return Ok(GbaNetplayOutcome::Matched);
        }
        if pending.actual {
            self.request_resync();
            return Ok(GbaNetplayOutcome::ResyncRequired);
        }
        let mut endpoint = self.session.checkpoint()?;
        self.session.restore_private(&mut pending.start)?;
        let mut rebuilt = VecDeque::new();
        let mut replay_input: Box<[GbaInput]> = input.into();
        let mut actual = true;
        for index in field..self.next {
            match self.run(index, &replay_input, actual) {
                Ok(pending) => rebuilt.push_back(pending),
                Err(error) => {
                    self.session.restore_private(&mut endpoint)?;
                    return Err(error);
                }
            }
            if let Some(pending) = self.pending.get(offset + rebuilt.len()) {
                replay_input.clone_from(&pending.input);
                actual = pending.actual;
            }
        }
        let fields = rebuilt.len();
        self.pending.truncate(offset);
        self.pending.append(&mut rebuilt);
        self.publish()?;
        Ok(GbaNetplayOutcome::RolledBack { fields })
    }

    fn run(
        &mut self,
        index: u64,
        input: &[GbaInput],
        actual: bool,
    ) -> Result<Pending, GbaNetplayError> {
        let mut start = self.session.checkpoint()?;
        let cut = self.session.cut();
        let on_before = self.session.system.gba_motor_on_edges().unwrap_or_default();
        let mut log = super::console::Log::default();
        let run = (|| {
            for &input in input {
                self.session
                    .push_input(cut, input)
                    .map_err(GbaNetplayError::Input)?;
            }
            self.session
                .run_unobserved()
                .map_err(GbaNetplayError::Run)?;
            log = core::mem::take(&mut self.session.capture.log);
            let evidence = self
                .session
                .adopt_field()
                .ok_or(GbaNetplayError::InvalidFrame)?;
            Ok((evidence, self.session.state_hash()?))
        })();
        let (evidence, state_hash) = match run {
            Ok(evidence) => evidence,
            Err(error) => {
                self.session.restore_private(&mut start)?;
                return Err(error);
            }
        };
        let rumble = self.session.rumble_strength(cut, on_before);
        let output = GbaConfirmedField {
            index,
            cut: self.session.cut(),
            evidence,
            state_hash,
            rumble,
            backup: self.session.system.gba_backup_bytes().into(),
            rtc: self.session.system.gba_rtc(),
            picture: self.session.picture.clone(),
            pcm: self.session.capture.pcm.clone(),
            first_pcm: self.session.capture.first_pcm,
        };
        Ok(Pending {
            start,
            input: input.into(),
            actual,
            output,
            log,
        })
    }

    fn publish(&mut self) -> Result<(), GbaNetplayError> {
        let count = self
            .pending
            .iter()
            .take_while(|entry| entry.actual)
            .count()
            .min(
                self.policy
                    .rollback_fields
                    .saturating_sub(self.outputs.len()),
            );
        if count == 0 {
            return Ok(());
        }
        let state = if let Some(next) = self.pending.get_mut(count) {
            let mut endpoint = self.session.checkpoint()?;
            self.session.restore_private(&mut next.start)?;
            let state = self.session.save_bytes(StateContext::Netplay);
            self.session.restore_private(&mut endpoint)?;
            state?
        } else {
            self.session.save_bytes(StateContext::Netplay)?
        };
        for mut pending in self.pending.drain(..count) {
            self.session.publish_console(&mut pending.log);
            self.confirmed = pending.output.index + 1;
            self.confirmed_cut = pending.output.cut;
            self.confirmed_inputs
                .push_back((pending.output.index, pending.input));
            if self.confirmed_inputs.len() > self.policy.rollback_fields {
                self.confirmed_inputs.pop_front();
            }
            self.outputs.push_back(pending.output);
        }
        self.confirmed_state = state;
        Ok(())
    }

    #[must_use]
    pub fn resync_snapshot(&self) -> GbaResync {
        GbaResync {
            identity: self.peer_identity(),
            next_field: self.confirmed,
            cut: self.confirmed_cut,
            state: self.confirmed_state.clone(),
        }
    }

    /// Mark a confirmed-state mismatch before accepting a new snapshot. A
    /// desync ends any claim here.
    pub fn request_resync(&mut self) {
        if self.session.active_integrity_claim().is_some() {
            self.session.leave_integrity_claim();
        }
        self.resync_needed = true;
    }

    /// Install a peer snapshot atomically under the ordinary-play policy.
    ///
    /// # Errors
    /// Refuses prohibited resync, a backward frontier and any incompatible image.
    pub fn install_resync(&mut self, snapshot: GbaResync) -> Result<(), GbaNetplayError> {
        if !self.resync_needed || !self.policy.allow_resync || self.session.gate.check().is_err() {
            return Err(GbaNetplayError::Refused);
        }
        if snapshot.identity != self.peer_identity() {
            return Err(GbaNetplayError::Incompatible);
        }
        if snapshot.next_field < self.confirmed || snapshot.cut < self.confirmed_cut {
            return Err(GbaNetplayError::InvalidFrame);
        }
        let mut endpoint = self.session.checkpoint()?;
        self.session
            .install_bytes(StateContext::Netplay, &snapshot.state)?;
        if self.session.cut() != snapshot.cut || self.session.live_cheats() {
            self.session.restore_private(&mut endpoint)?;
            return Err(GbaNetplayError::InvalidFrame);
        }
        self.session.gate.invalidate_cold_boot();
        self.next = snapshot.next_field;
        self.confirmed = snapshot.next_field;
        self.confirmed_cut = snapshot.cut;
        self.confirmed_state = snapshot.state;
        self.pending.clear();
        self.confirmed_inputs.clear();
        self.outputs.clear();
        self.resync_needed = false;
        Ok(())
    }
}
