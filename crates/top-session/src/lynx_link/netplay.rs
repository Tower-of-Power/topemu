// SPDX-License-Identifier: MPL-2.0
//! Transport-neutral rollback for an ordered `ComLynx` session.

use alloc::{collections::BTreeMap, vec::Vec};

use sha2::{Digest, Sha256};
use top_host_api::{AudioSink, CoreSession, EventError, ExecutionIdentity, StateError};

use super::{LYNX_FRAME_CUT, LynxInput, LynxLinkSession, LynxSeat, SEATS, StateHash, submit_input};

/// Compare the complete identity before exchanging field inputs or checkpoints.
/// The opening Positional digest binds the layout, epoch, ordered durable
/// images and initial state. The machine fingerprint binds the ordered media,
/// firmware, seat configuration and anchor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxPeerIdentity {
    pub execution: ExecutionIdentity,
    pub protocol_version: u8,
    pub frame_cut: u8,
    pub machine_fingerprint: [u8; 16],
    pub opening_sha256: [u8; 32],
}

/// Physical contacts for one seat at the opening edge of a field.
/// Power cycles once, before applying the pad levels at that same edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LynxNetplayInput {
    pub buttons: u8,
    pub pause: bool,
    pub power_on: bool,
}

impl LynxNetplayInput {
    /// Encode a field number and one seat's input. The transport supplies the
    /// sending seat separately from its connection assignment.
    #[must_use]
    pub fn encode(self, field: u64) -> [u8; 10] {
        let mut bytes = [0; 10];
        bytes[..8].copy_from_slice(&field.to_be_bytes());
        bytes[8] = self.buttons;
        bytes[9] = u8::from(self.pause) | (u8::from(self.power_on) << 1);
        bytes
    }

    /// # Errors
    /// Rejects incorrect lengths and reserved flag bits.
    pub fn decode(bytes: &[u8]) -> Result<(u64, Self), LynxNetplayError> {
        let [field @ .., buttons, flags] =
            <[u8; 10]>::try_from(bytes).map_err(|_| LynxNetplayError::InvalidPacket)?;
        if flags & !3 != 0 {
            return Err(LynxNetplayError::InvalidPacket);
        }
        Ok((
            u64::from_be_bytes(field),
            Self {
                buttons,
                pause: flags & 1 != 0,
                power_on: flags & 2 != 0,
            },
        ))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxNetplayError {
    InvalidPacket,
    InvalidSeat,
    InputTooFarAhead,
    ConflictingInput,
    StaleCheckpoint,
    FieldOverflow,
    State(StateError),
    Input(EventError),
}

impl From<StateError> for LynxNetplayError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

impl From<EventError> for LynxNetplayError {
    fn from(error: EventError) -> Self {
        Self::Input(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxNetplayOutcome {
    Accepted,
    /// The packet repeated an admitted input or predates the confirmed cut.
    Duplicate,
    /// The session returned to the old simulation head after replaying from
    /// the named field. Inspect the refreshed picture and digests there.
    RolledBack {
        from_field: u64,
    },
}

type Inputs = [LynxNetplayInput; SEATS];
type Pending = [Option<LynxNetplayInput>; SEATS];

struct Simulated {
    before: Vec<u8>,
    used: Inputs,
    hash: StateHash,
}

#[derive(Default)]
struct Field {
    actual: Pending,
    simulated: Option<Simulated>,
}

/// Driver for input-only lockstep or bounded rollback over 2–8 seats.
///
/// A field number identifies its opening cut. Submit each seat's immutable
/// input through the same admission path, including the host's own seat. The
/// transport owns seat assignment, retransmission and exchange of confirmed
/// hashes. A stalled driver can resume when missing inputs arrive. Checkpoints
/// are needed only to resync peers, such as after a confirmed hash mismatch.
///
/// The driver owns the entire link for its lifetime, with durable writers
/// detached. Live PCM may be speculative. Replaying a field updates canonical
/// pictures and digests without sending its PCM to the audio sink a second time.
pub struct LynxNetplaySession {
    session: LynxLinkSession,
    identity: LynxPeerIdentity,
    max_prediction: u16,
    current: u64,
    confirmed: u64,
    confirmed_hash: StateHash,
    confirmed_pad: Inputs,
    fields: BTreeMap<u64, Field>,
}

impl LynxLinkSession {
    /// Opening evidence over every seat, including ordered durable images.
    ///
    /// # Errors
    /// Refuses a warm, modified or unreportable session.
    pub fn netplay_identity(&mut self) -> Result<LynxPeerIdentity, LynxNetplayError> {
        self.check_edit().map_err(|_| StateError::Refused)?;
        if self.cut().edge != 0
            || self
                .seats
                .iter()
                .any(|seat| seat.informed || !seat.patches.is_empty())
        {
            return Err(StateError::Refused.into());
        }
        let report = self
            .execution()
            .filter(top_host_api::ExecutionReport::valid)
            .ok_or(StateError::Refused)?;
        Ok(LynxPeerIdentity {
            execution: report.identity,
            protocol_version: 2,
            frame_cut: LYNX_FRAME_CUT,
            machine_fingerprint: self.system.lynx_link_fingerprint(),
            opening_sha256: Sha256::digest(self.save_state()?).into(),
        })
    }
}

impl LynxNetplaySession {
    /// Start at the cold cut. Set `max_prediction` to zero for lockstep.
    ///
    /// # Errors
    /// Refuses a nonzero cut, claims, movies, active cheats and informed
    /// overlays, or a failure to serialize the opening state.
    pub fn new(
        mut session: LynxLinkSession,
        peers: &[LynxPeerIdentity],
        max_prediction: u16,
    ) -> Result<Self, LynxNetplayError> {
        let identity = session.netplay_identity()?;
        if peers.is_empty() || peers.iter().any(|peer| *peer != identity) {
            return Err(StateError::Incompatible.into());
        }
        let confirmed_hash = session.state_hash()?;
        session.detached = true;
        Ok(Self {
            session,
            identity,
            max_prediction,
            current: 0,
            confirmed: 0,
            confirmed_hash,
            confirmed_pad: Inputs::default(),
            fields: BTreeMap::new(),
        })
    }

    #[must_use]
    pub const fn peer_identity(&self) -> &LynxPeerIdentity {
        &self.identity
    }

    #[must_use]
    pub const fn session(&self) -> &LynxLinkSession {
        &self.session
    }

    /// Select which seat's PCM to deliver on the live path.
    ///
    /// # Errors
    /// Refuses an absent seat.
    pub fn set_audio_focus(&mut self, seat: LynxSeat) -> Result<(), EventError> {
        self.session.set_audio_focus(seat)
    }

    /// Opening field number of the next simulation step.
    #[must_use]
    pub const fn current_field(&self) -> u64 {
        self.current
    }

    /// The first unconfirmed field and the hash at its opening cut. Compare
    /// peer hashes only when both field numbers match.
    #[must_use]
    pub const fn confirmed_cut(&self) -> (u64, StateHash) {
        (self.confirmed, self.confirmed_hash)
    }

    /// Submit local or remote input for a seat. In-window packets can arrive
    /// in any order. A correction replays with the last simulated pad levels
    /// for missing inputs and only authoritative power events.
    ///
    /// # Errors
    /// Rejects absent seats, packets too far ahead of the simulation head,
    /// conflicting pending inputs and a failed checkpoint restore or replay.
    pub fn receive_input(
        &mut self,
        seat: LynxSeat,
        field: u64,
        input: LynxNetplayInput,
    ) -> Result<LynxNetplayOutcome, LynxNetplayError> {
        let index = seat.index();
        if index >= self.session.seat_count() {
            return Err(LynxNetplayError::InvalidSeat);
        }
        if field < self.confirmed {
            return Ok(LynxNetplayOutcome::Duplicate);
        }
        if field > self.current.saturating_add(u64::from(self.max_prediction)) {
            return Err(LynxNetplayError::InputTooFarAhead);
        }
        let record = self.fields.entry(field).or_default();
        if let Some(previous) = record.actual[index] {
            return if previous == input {
                Ok(LynxNetplayOutcome::Duplicate)
            } else {
                Err(LynxNetplayError::ConflictingInput)
            };
        }
        record.actual[index] = Some(input);
        let mut outcome = LynxNetplayOutcome::Accepted;
        if record
            .simulated
            .as_ref()
            .is_some_and(|run| run.used[index] != input)
        {
            if let Err(error) = self.replay(field) {
                if let Some(record) = self.fields.get_mut(&field) {
                    record.actual[index] = None;
                }
                return Err(error);
            }
            outcome = LynxNetplayOutcome::RolledBack { from_field: field };
        }
        self.confirm_ready();
        Ok(outcome)
    }

    /// Advance one field, returning its number. Returns `None` if missing
    /// inputs have exhausted the prediction budget or lockstep is waiting.
    ///
    /// # Errors
    /// Propagates an invalid field, input admission or state failure.
    pub fn step_field(
        &mut self,
        sink: &mut impl AudioSink,
    ) -> Result<Option<u64>, LynxNetplayError> {
        let field = self.current;
        let next = field
            .checked_add(1)
            .ok_or(LynxNetplayError::FieldOverflow)?;
        let previous = self.pad_before(field);
        let count = self.session.seat_count();
        let record = self.fields.entry(field).or_default();
        let fully_confirmed = field == self.confirmed && complete(&record.actual, count);
        if !fully_confirmed && field - self.confirmed >= u64::from(self.max_prediction) {
            return Ok(None);
        }
        record.simulated = Some(simulate(&mut self.session, previous, record.actual)?);
        self.current = next;
        self.confirm_ready();
        self.session.deliver_pcm(sink);
        Ok(Some(field))
    }

    /// Export the last contiguous confirmed cut as a Netplay Positional image.
    ///
    /// # Errors
    /// Refuses an invalid or provisional checkpoint.
    pub fn export_resync_state(&mut self) -> Result<(u64, Vec<u8>), LynxNetplayError> {
        let bytes = if self.current == self.confirmed {
            self.session.save_state()?
        } else {
            self.checkpoint(self.confirmed)?.to_vec()
        };
        Ok((self.confirmed, bytes))
    }

    /// Apply a checkpoint from the agreed authority after checking the peer
    /// identity. The caller must discard old transport state and resend inputs
    /// from `field` onward. Speculative pad prediction starts from neutral.
    ///
    /// # Errors
    /// Rejects a cut older than the confirmed frontier, or incompatible or
    /// corrupt Positional bytes.
    pub fn apply_resync_state(&mut self, field: u64, bytes: &[u8]) -> Result<(), LynxNetplayError> {
        if field < self.confirmed {
            return Err(LynxNetplayError::StaleCheckpoint);
        }
        self.session.restore(bytes)?;
        self.confirmed_hash = self.session.state_hash()?;
        self.current = field;
        self.confirmed = field;
        self.confirmed_pad = Inputs::default();
        self.fields.clear();
        Ok(())
    }

    fn pad_before(&self, field: u64) -> Inputs {
        field
            .checked_sub(1)
            .and_then(|previous| self.fields.get(&previous))
            .and_then(|record| record.simulated.as_ref())
            .map_or(self.confirmed_pad, |run| run.used)
    }

    fn checkpoint(&self, field: u64) -> Result<&[u8], StateError> {
        self.fields
            .get(&field)
            .and_then(|record| record.simulated.as_ref())
            .map(|run| run.before.as_slice())
            .ok_or(StateError::Invalid)
    }

    fn replay(&mut self, from: u64) -> Result<(), LynxNetplayError> {
        let before = self.checkpoint(from)?.to_vec();
        let head = self.session.save_state()?;
        let mut previous = self.pad_before(from);
        self.session.restore(&before)?;
        let mut corrected = Vec::new();
        for (_, record) in self.fields.range(from..self.current) {
            match simulate(&mut self.session, previous, record.actual) {
                Ok(run) => {
                    previous = run.used;
                    corrected.push(run);
                }
                Err(error) => {
                    self.session.restore(&head)?;
                    return Err(error);
                }
            }
        }
        for ((_, record), run) in self.fields.range_mut(from..self.current).zip(corrected) {
            record.simulated = Some(run);
        }
        Ok(())
    }

    fn confirm_ready(&mut self) {
        let count = self.session.seat_count();
        while let Some(record) = self.fields.get(&self.confirmed) {
            let Some(run) = &record.simulated else { break };
            if !complete(&record.actual, count) {
                break;
            }
            self.confirmed_hash = run.hash;
            self.confirmed_pad = run.used;
            self.fields.remove(&self.confirmed);
            self.confirmed += 1;
        }
    }
}

fn complete(inputs: &Pending, count: usize) -> bool {
    inputs[..count].iter().all(Option::is_some)
}

fn simulate(
    session: &mut LynxLinkSession,
    previous: Inputs,
    actual: Pending,
) -> Result<Simulated, LynxNetplayError> {
    let before = session.save_state()?;
    let used = core::array::from_fn(|i| {
        actual[i].unwrap_or(LynxNetplayInput {
            power_on: false,
            ..previous[i]
        })
    });
    let hash = match run_field(session, &used) {
        Ok(hash) => hash,
        Err(error) => {
            session.restore(&before)?;
            return Err(error);
        }
    };
    Ok(Simulated { before, used, hash })
}

fn run_field(
    session: &mut LynxLinkSession,
    inputs: &Inputs,
) -> Result<StateHash, LynxNetplayError> {
    let at = session.cut();
    let count = session.seat_count();
    for (&seat, input) in LynxSeat::ALL.iter().zip(&inputs[..count]) {
        if input.power_on {
            submit_input(&mut session.system, seat, at, LynxInput::PowerOn)?;
        }
        submit_input(
            &mut session.system,
            seat,
            at,
            LynxInput::Pad {
                buttons: input.buttons,
                pause: input.pause,
            },
        )?;
    }
    session.advance(true)?;
    session.update_digests();
    Ok(session.state_hash()?)
}
