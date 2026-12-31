// SPDX-License-Identifier: MPL-2.0
//! Deterministic SNES rollback netplay: peer identity handshake, fixed-tag
//! input encoding (standard 2-pad and Port-2 Super Multitap 5-player),
//! speculative prediction, bounded rollback, and authoritative resync policy
//! (ADR-0028 §8, issue #892).

use alloc::{collections::BTreeMap, vec::Vec};
use top_core::snes::{Board, IplIdentity, RtcBootPolicy, cart::Mapper};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    RunOutcome, StateContext, StateError, StateSource, VideoOut,
};
use top_state::StateHash;

use crate::state::Buffer;

use super::{SnesFirmwareClass, SnesGunInput, SnesMouseInput, SnesPeripheral, SnesSession};

const WIRE_MODE_TWO_PAD: u8 = 0x00;
const WIRE_MODE_MULTITAP: u8 = 0x01;
const WIRE_MODE_MOUSE: u8 = 0x02;
const WIRE_MODE_SCOPE: u8 = 0x03;
const WIRE_MODE_JUSTIFIER: u8 = 0x04;
const WIRE_MODE_DUAL_JUSTIFIER: u8 = 0x05;
const WIRE_PORT1_MOUSE: u8 = 0x80;

/// Peer identity exchanged during the SNES netplay handshake.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent wire compatibility flags.
pub struct SnesPeerIdentity {
    pub machine_fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema_digest: u64,
    pub board: Board,
    pub pal: bool,
    pub warm_apu: bool,
    pub mapper: Mapper,
    pub ipl: IplIdentity,
    pub firmware: SnesFirmwareClass,
    pub normalized_media_sha256: [u8; 32],
    pub initial_sram_sha256: [u8; 32],
    /// How the clock of the cartridge started.
    pub rtc_boot: Option<RtcBootPolicy>,
    pub multitap_port2: bool,
    pub peripherals: [SnesPeripheral; 2],
    pub ranked: bool,
    pub machine_altering_active: bool,
}

/// Typed reason two netplay peers cannot join one session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesNetplayMismatch {
    BehaviourEpoch,
    SchemaDigest,
    Board,
    Clocks,
    Mapper,
    Ipl,
    Media,
    InitialSram,
    /// The cartridge clocks do not start alike.
    Clock,
    Multitap,
    Peripherals,
    MachineFingerprint,
    RankedMode,
    OpenIplRefusedForRanked,
    MachineAlteringRefusedForRanked,
    MachineAlteringMismatch,
}

impl SnesPeerIdentity {
    /// Verify whether `self` and `peer` are compatible for lockstep/rollback
    /// netplay. Ranked netplay explicitly refuses `OpenIpl` and any
    /// machine-altering option (ADR-0005, ADR-0028 §7).
    ///
    /// # Errors
    /// Returns the first differing or disallowed identity dimension.
    pub fn compatible_with(&self, peer: &Self) -> Result<(), SnesNetplayMismatch> {
        if self.ranked != peer.ranked {
            return Err(SnesNetplayMismatch::RankedMode);
        }
        if self.ranked {
            if matches!(self.ipl, IplIdentity::OpenIpl(_))
                || matches!(peer.ipl, IplIdentity::OpenIpl(_))
            {
                return Err(SnesNetplayMismatch::OpenIplRefusedForRanked);
            }
            if self.machine_altering_active || peer.machine_altering_active {
                return Err(SnesNetplayMismatch::MachineAlteringRefusedForRanked);
            }
        }
        if self.machine_altering_active != peer.machine_altering_active {
            return Err(SnesNetplayMismatch::MachineAlteringMismatch);
        }
        if self.behaviour_epoch != peer.behaviour_epoch {
            return Err(SnesNetplayMismatch::BehaviourEpoch);
        }
        if self.schema_digest != peer.schema_digest {
            return Err(SnesNetplayMismatch::SchemaDigest);
        }
        if self.board != peer.board {
            return Err(SnesNetplayMismatch::Board);
        }
        if self.pal != peer.pal || self.warm_apu != peer.warm_apu {
            return Err(SnesNetplayMismatch::Clocks);
        }
        if self.mapper != peer.mapper {
            return Err(SnesNetplayMismatch::Mapper);
        }
        if self.ipl != peer.ipl {
            return Err(SnesNetplayMismatch::Ipl);
        }
        if self.normalized_media_sha256 != peer.normalized_media_sha256 {
            return Err(SnesNetplayMismatch::Media);
        }
        if self.initial_sram_sha256 != peer.initial_sram_sha256 {
            return Err(SnesNetplayMismatch::InitialSram);
        }
        if self.rtc_boot != peer.rtc_boot {
            return Err(SnesNetplayMismatch::Clock);
        }
        if self.multitap_port2 != peer.multitap_port2 {
            return Err(SnesNetplayMismatch::Multitap);
        }
        if self.peripherals != peer.peripherals {
            return Err(SnesNetplayMismatch::Peripherals);
        }
        if self.machine_fingerprint != peer.machine_fingerprint {
            return Err(SnesNetplayMismatch::MachineFingerprint);
        }
        Ok(())
    }
}

/// Port-2 controller payload for one netplay field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesPort2Input {
    /// Single standard pad on Port 2 (`None` = disconnected).
    Standard(Option<u16>),
    /// Super Multitap in Port 2 hosting Players 2–5 (`None` = empty sub-port).
    Multitap([Option<u16>; 4]),
    Mouse(SnesMouseInput),
    SuperScope(SnesGunInput),
    Justifier(SnesGunInput),
    DualJustifier([SnesGunInput; 2]),
}

/// Port-1 controller payload for one netplay field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesPort1Input {
    Standard(Option<u16>),
    Mouse(SnesMouseInput),
}

/// Complete SNES controller and reset state for one netplay field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesNetplayInput {
    pub port1: SnesPort1Input,
    pub port2: SnesPort2Input,
    pub warm_reset: bool,
}

impl Default for SnesNetplayInput {
    fn default() -> Self {
        Self {
            port1: SnesPort1Input::Standard(Some(0)),
            port2: SnesPort2Input::Standard(Some(0)),
            warm_reset: false,
        }
    }
}

/// Wire decode error for [`SnesNetplayInput`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesNetplayError {
    Truncated,
    InvalidMode(u8),
    InvalidFlags(u8),
    InvalidPeripheralData,
    TrailingBytes,
    State(StateError),
    RunStopped,
}

impl From<StateError> for SnesNetplayError {
    fn from(value: StateError) -> Self {
        Self::State(value)
    }
}

impl SnesNetplayInput {
    /// Create a default zeroed input frame matching the current multitap mode.
    #[must_use]
    pub const fn idle(multitap: bool) -> Self {
        Self {
            port1: SnesPort1Input::Standard(Some(0)),
            port2: if multitap {
                SnesPort2Input::Multitap([Some(0); 4])
            } else {
                SnesPort2Input::Standard(Some(0))
            },
            warm_reset: false,
        }
    }

    /// Encode this field's input deterministically with explicit mode tag.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(23);
        let mode = match self.port2 {
            SnesPort2Input::Standard(_) => WIRE_MODE_TWO_PAD,
            SnesPort2Input::Multitap(_) => WIRE_MODE_MULTITAP,
            SnesPort2Input::Mouse(_) => WIRE_MODE_MOUSE,
            SnesPort2Input::SuperScope(_) => WIRE_MODE_SCOPE,
            SnesPort2Input::Justifier(_) => WIRE_MODE_JUSTIFIER,
            SnesPort2Input::DualJustifier(_) => WIRE_MODE_DUAL_JUSTIFIER,
        };
        let port1_mouse = matches!(self.port1, SnesPort1Input::Mouse(_));
        out.extend([
            mode | if port1_mouse { WIRE_PORT1_MOUSE } else { 0 },
            u8::from(self.warm_reset),
        ]);
        match self.port1 {
            SnesPort1Input::Standard(pad) => encode_opt_pad(pad, &mut out),
            SnesPort1Input::Mouse(input) => encode_mouse(input, &mut out),
        }
        match self.port2 {
            SnesPort2Input::Standard(pad) => encode_opt_pad(pad, &mut out),
            SnesPort2Input::Multitap(subports) => {
                for pad in subports {
                    encode_opt_pad(pad, &mut out);
                }
            }
            SnesPort2Input::Mouse(input) => encode_mouse(input, &mut out),
            SnesPort2Input::SuperScope(input) | SnesPort2Input::Justifier(input) => {
                encode_gun(input, &mut out);
            }
            SnesPort2Input::DualJustifier(guns) => {
                for input in guns {
                    encode_gun(input, &mut out);
                }
            }
        }
        out
    }

    /// Decode a wire frame produced by [`Self::encode`].
    ///
    /// # Errors
    /// Rejects truncated buffers, unknown mode tags, invalid flags, or trailing bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, SnesNetplayError> {
        let mut pos = 0usize;
        let mode = take_u8(bytes, &mut pos)?;
        let flags = take_u8(bytes, &mut pos)?;
        if flags > 1 {
            return Err(SnesNetplayError::InvalidFlags(flags));
        }
        let warm_reset = flags == 1;
        let port1 = if mode & WIRE_PORT1_MOUSE == 0 {
            SnesPort1Input::Standard(decode_opt_pad(bytes, &mut pos)?)
        } else {
            SnesPort1Input::Mouse(decode_mouse(bytes, &mut pos)?)
        };
        let port2 = match mode & !WIRE_PORT1_MOUSE {
            WIRE_MODE_TWO_PAD => SnesPort2Input::Standard(decode_opt_pad(bytes, &mut pos)?),
            WIRE_MODE_MULTITAP => {
                let mut subports = [None; 4];
                for slot in &mut subports {
                    *slot = decode_opt_pad(bytes, &mut pos)?;
                }
                SnesPort2Input::Multitap(subports)
            }
            WIRE_MODE_MOUSE => SnesPort2Input::Mouse(decode_mouse(bytes, &mut pos)?),
            WIRE_MODE_SCOPE => SnesPort2Input::SuperScope(decode_gun(bytes, &mut pos)?),
            WIRE_MODE_JUSTIFIER => SnesPort2Input::Justifier(decode_gun(bytes, &mut pos)?),
            WIRE_MODE_DUAL_JUSTIFIER => SnesPort2Input::DualJustifier([
                decode_gun(bytes, &mut pos)?,
                decode_gun(bytes, &mut pos)?,
            ]),
            other => return Err(SnesNetplayError::InvalidMode(other)),
        };
        if pos != bytes.len() {
            return Err(SnesNetplayError::TrailingBytes);
        }
        Ok(Self {
            port1,
            port2,
            warm_reset,
        })
    }
}

fn encode_mouse(input: SnesMouseInput, out: &mut Vec<u8>) {
    out.extend(input.dx.to_be_bytes());
    out.extend(input.dy.to_be_bytes());
    out.push(input.buttons);
}

fn decode_mouse(bytes: &[u8], pos: &mut usize) -> Result<SnesMouseInput, SnesNetplayError> {
    Ok(SnesMouseInput {
        dx: i32::from_be_bytes(take(bytes, pos)?),
        dy: i32::from_be_bytes(take(bytes, pos)?),
        buttons: take_u8(bytes, pos)?,
    })
}

fn encode_gun(input: SnesGunInput, out: &mut Vec<u8>) {
    out.push(input.buttons);
    out.push(u8::from(input.aim.is_some()));
    if let Some([x, y]) = input.aim {
        out.extend(x.to_be_bytes());
        out.extend(y.to_be_bytes());
    }
}

fn decode_gun(bytes: &[u8], pos: &mut usize) -> Result<SnesGunInput, SnesNetplayError> {
    let buttons = take_u8(bytes, pos)?;
    let aim = match take_u8(bytes, pos)? {
        0 => None,
        1 => Some([
            u16::from_be_bytes(take(bytes, pos)?),
            u16::from_be_bytes(take(bytes, pos)?),
        ]),
        _ => return Err(SnesNetplayError::InvalidPeripheralData),
    };
    Ok(SnesGunInput { aim, buttons })
}

fn encode_opt_pad(pad: Option<u16>, out: &mut Vec<u8>) {
    match pad {
        None => out.push(0),
        Some(bits) => {
            out.push(1);
            out.extend_from_slice(&bits.to_be_bytes());
        }
    }
}

fn take<const N: usize>(bytes: &[u8], pos: &mut usize) -> Result<[u8; N], SnesNetplayError> {
    let taken = bytes
        .get(*pos..)
        .and_then(<[u8]>::first_chunk)
        .ok_or(SnesNetplayError::Truncated)?;
    *pos += N;
    Ok(*taken)
}

fn take_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, SnesNetplayError> {
    take(bytes, pos).map(|[byte]| byte)
}

fn decode_opt_pad(bytes: &[u8], pos: &mut usize) -> Result<Option<u16>, SnesNetplayError> {
    match take_u8(bytes, pos)? {
        0 => Ok(None),
        1 => {
            let hi = take_u8(bytes, pos)?;
            let lo = take_u8(bytes, pos)?;
            Ok(Some(u16::from_be_bytes([hi, lo])))
        }
        other => Err(SnesNetplayError::InvalidFlags(other)),
    }
}

/// Rollback and resync policy governing a [`SnesNetplaySession`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesNetplayPolicy {
    /// Maximum number of speculative fields kept in the Positional rollback ring.
    pub max_rollback_fields: usize,
    /// Interval in confirmed fields between periodic state-hash desync checks.
    pub desync_check_interval: u64,
    /// Whether an out-of-window rollback or hash mismatch triggers an
    /// authoritative Positional resync instead of aborting.
    pub resync_on_desync: bool,
}

impl Default for SnesNetplayPolicy {
    fn default() -> Self {
        Self {
            max_rollback_fields: 8,
            desync_check_interval: 30,
            resync_on_desync: true,
        }
    }
}

/// Why a netplay peer requested an authoritative state resync.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesResyncReason {
    OutsideRollbackWindow,
    StateHashDesync,
}

/// Outcome returned by [`SnesNetplaySession::receive_authoritative_input`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesNetplayOutcome {
    /// Authoritative input matched the prediction; no rollback needed.
    Confirmed { field: u64 },
    /// Authoritative input differed from prediction; rolled back and replayed.
    RolledBack {
        from_field: u64,
        to_field: u64,
        replayed_fields: usize,
    },
    /// The field fell outside the rollback window; host must resync from authority.
    ResyncRequired {
        field: u64,
        reason: SnesResyncReason,
    },
}

/// Deterministic rollback & resync driver around a [`SnesSession`].
pub struct SnesNetplaySession {
    session: SnesSession,
    policy: SnesNetplayPolicy,
    current_field: u64,
    confirmed_field: u64,
    checkpoints: BTreeMap<u64, Vec<u8>>,
    inputs: BTreeMap<u64, SnesNetplayInput>,
    rollbacks: u64,
    resyncs: u64,
}

impl SnesSession {
    /// Exchange this evidence before the first input.
    ///
    /// # Errors
    /// Refuses a warm cut, another service's claim or an unhashable machine.
    pub fn netplay_identity(
        &mut self,
    ) -> Result<crate::execution::PeerEvidence<SnesPeerIdentity>, StateError> {
        let ranked = match self.active_integrity_claim() {
            Some(crate::IntegrityClaim::Ranked) => true,
            None => false,
            Some(_) => return Err(StateError::Refused),
        };
        if self.cut().edge != 0 || self.cold_boot_invalidated {
            return Err(StateError::Refused);
        }
        Ok(crate::execution::PeerEvidence {
            machine: self.peer_identity(ranked),
            execution: self.execution().ok_or(StateError::Refused)?,
            initial_durable: self.initial_sram_sha256,
            initial_state: self.state_hash()?,
        })
    }
}

impl SnesNetplaySession {
    /// Admit the peer before creating a rollback window.
    ///
    /// # Errors
    /// Refuses missing or mismatched cold evidence and ineligible ranked peers.
    pub fn new(
        mut session: SnesSession,
        peer: &crate::execution::PeerEvidence<SnesPeerIdentity>,
        policy: SnesNetplayPolicy,
    ) -> Result<Self, SnesNetplayError> {
        let opening = session.netplay_identity()?;
        opening
            .machine
            .compatible_with(&peer.machine)
            .map_err(|_| StateError::Incompatible)?;
        opening.check(Some(peer), opening.machine.ranked)?;
        Ok(Self {
            session,
            policy,
            current_field: 0,
            confirmed_field: 0,
            checkpoints: BTreeMap::new(),
            inputs: BTreeMap::new(),
            rollbacks: 0,
            resyncs: 0,
        })
    }

    #[must_use]
    pub const fn session(&self) -> &SnesSession {
        &self.session
    }

    /// # Errors
    /// Refuses a provisional or uncanonical cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        self.session.state_hash()
    }

    #[must_use]
    pub const fn current_field(&self) -> u64 {
        self.current_field
    }

    #[must_use]
    pub const fn confirmed_field(&self) -> u64 {
        self.confirmed_field
    }

    #[must_use]
    pub const fn rollback_count(&self) -> u64 {
        self.rollbacks
    }

    #[must_use]
    pub const fn resync_count(&self) -> u64 {
        self.resyncs
    }

    #[must_use]
    pub const fn policy(&self) -> SnesNetplayPolicy {
        self.policy
    }

    /// Snapshot the current peer identity for handshake verification.
    #[must_use]
    pub fn peer_identity(&self, ranked: bool) -> SnesPeerIdentity {
        self.session.peer_identity(ranked)
    }

    /// Capture a Positional checkpoint for `current_field` and advance one field
    /// using `input`. Speculative fields never confirm durable SRAM writes.
    ///
    /// # Errors
    /// Propagates state serialization errors or a stopped field run.
    pub fn step_field(
        &mut self,
        input: SnesNetplayInput,
        speculative: bool,
    ) -> Result<u64, SnesNetplayError> {
        let field = self.current_field;
        let cp = self.capture_positional()?;
        self.checkpoints.insert(field, cp);
        self.inputs.insert(field, input);
        self.prune_window();

        let phase = if speculative {
            ExecutionPhase::Speculative
        } else {
            ExecutionPhase::Retained
        };
        apply_and_run_field(&mut self.session, input, phase)?;
        self.current_field = self.current_field.wrapping_add(1);
        if !speculative {
            self.confirmed_field = self.current_field;
        }
        Ok(field)
    }

    /// Deliver the authoritative combined input for `field`.
    ///
    /// If `field` was predicted with a different input and its checkpoint is
    /// still inside `max_rollback_fields`, rolls back via `StateContext::Netplay`
    /// (`Positional`), installs the authoritative input, and replays through
    /// `current_field` deterministically.
    ///
    /// # Errors
    /// Propagates state restore or execution errors.
    pub fn receive_authoritative_input(
        &mut self,
        field: u64,
        authoritative: SnesNetplayInput,
    ) -> Result<SnesNetplayOutcome, SnesNetplayError> {
        if field >= self.current_field {
            let _ = self.step_field(authoritative, false)?;
            return Ok(SnesNetplayOutcome::Confirmed { field });
        }

        if self.inputs.get(&field).copied() == Some(authoritative) {
            if field >= self.confirmed_field {
                self.confirmed_field = field.wrapping_add(1);
            }
            return Ok(SnesNetplayOutcome::Confirmed { field });
        }

        let distance =
            usize::try_from(self.current_field.saturating_sub(field)).unwrap_or(usize::MAX);
        let Some(checkpoint) = self.checkpoints.get(&field).cloned() else {
            return Ok(SnesNetplayOutcome::ResyncRequired {
                field,
                reason: SnesResyncReason::OutsideRollbackWindow,
            });
        };
        if distance > self.policy.max_rollback_fields {
            return Ok(SnesNetplayOutcome::ResyncRequired {
                field,
                reason: SnesResyncReason::OutsideRollbackWindow,
            });
        }

        // Roll back to `field`, replace authoritative input, and replay through `current_field`.
        self.session.restore_rollback(&checkpoint)?;
        self.inputs.insert(field, authoritative);
        self.checkpoints.retain(|&idx, _| idx <= field);

        let target_field = self.current_field;
        let mut replayed = 0usize;
        for replay_idx in field..target_field {
            if replay_idx > field {
                let cp = self.capture_positional()?;
                self.checkpoints.insert(replay_idx, cp);
            }
            let replay_input = self
                .inputs
                .get(&replay_idx)
                .copied()
                .unwrap_or_else(|| self.session.idle_netplay_input());
            let phase = if replay_idx == field {
                ExecutionPhase::Replay
            } else {
                ExecutionPhase::Speculative
            };
            apply_and_run_field(&mut self.session, replay_input, phase)?;
            replayed += 1;
        }
        if field >= self.confirmed_field {
            self.confirmed_field = field.wrapping_add(1);
        }
        self.rollbacks = self.rollbacks.wrapping_add(1);
        Ok(SnesNetplayOutcome::RolledBack {
            from_field: target_field,
            to_field: field,
            replayed_fields: replayed,
        })
    }

    /// Compare local `StateHash` at `current_field` against a peer's digest.
    /// Returns `Ok(None)` when equal, or `Ok(Some(ResyncRequired))` on desync.
    ///
    /// # Errors
    /// Propagates state hashing errors.
    pub fn verify_peer_hash(
        &mut self,
        peer_hash: StateHash,
    ) -> Result<Option<SnesNetplayOutcome>, SnesNetplayError> {
        let local = self.session.state_hash()?;
        if local == peer_hash {
            Ok(None)
        } else {
            Ok(Some(SnesNetplayOutcome::ResyncRequired {
                field: self.current_field,
                reason: SnesResyncReason::StateHashDesync,
            }))
        }
    }

    /// Export an authoritative `Netplay` (`Positional`) snapshot for resyncing
    /// a desynced or lagged peer.
    ///
    /// # Errors
    /// Propagates state encoding errors.
    pub fn export_resync_state(&mut self) -> Result<(u64, Vec<u8>), SnesNetplayError> {
        let bytes = self.capture_positional()?;
        Ok((self.current_field, bytes))
    }

    /// Apply an authoritative `Netplay` (`Positional`) resync snapshot from a
    /// compatible peer, resetting the rollback window cleanly to `field`.
    ///
    /// The handshake was checked at construction. Public resync images
    /// still have no authority under a claim.
    ///
    /// # Errors
    /// Rejects corrupt or structurally invalid state snapshots without
    /// modifying local state.
    pub fn apply_resync_state(
        &mut self,
        field: u64,
        snapshot: &[u8],
    ) -> Result<(), SnesNetplayError> {
        self.session
            .load_state(StateContext::Netplay, StateSource::Bytes(snapshot))?;
        self.checkpoints.clear();
        self.inputs.clear();
        self.current_field = field;
        self.confirmed_field = field;
        self.resyncs = self.resyncs.wrapping_add(1);
        Ok(())
    }

    fn capture_positional(&mut self) -> Result<Vec<u8>, StateError> {
        let mut buf = Buffer(Vec::with_capacity(self.session.positional_len()));
        let _ = self.session.save_state(StateContext::Netplay, &mut buf)?;
        Ok(buf.0)
    }

    fn prune_window(&mut self) {
        let keep = u64::try_from(self.policy.max_rollback_fields).unwrap_or(u64::MAX);
        let floor = self.current_field.saturating_sub(keep);
        self.checkpoints.retain(|&idx, _| idx >= floor);
        self.inputs.retain(|&idx, _| idx >= floor);
    }
}

fn apply_and_run_field(
    session: &mut SnesSession,
    input: SnesNetplayInput,
    phase: ExecutionPhase,
) -> Result<(), SnesNetplayError> {
    session.apply_netplay_input(input);
    let mut audio = NullAudio;
    let mut effects = NullEffects;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: false,
        audio: false,
        audio_never_needed: true,
        phase,
    };
    match session.run_frame(ctl, &mut out) {
        RunOutcome::FrameDone => Ok(()),
        RunOutcome::Stopped(_) => Err(SnesNetplayError::RunStopped),
    }
}

struct NullAudio;
impl AudioSink for NullAudio {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct NullEffects;
impl EffectSink for NullEffects {
    fn stage(&mut self, _: Effect) {}
}
