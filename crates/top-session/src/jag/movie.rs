// SPDX-License-Identifier: MPL-2.0
//! Private playback of applied Jaguar input at the original exclusive cuts.

use alloc::{sync::Arc, vec::Vec};
use top_host_api::{CoreSession, StateContext, StateError, Time};

use super::{
    Input, JagReplayIdentity, JagSession,
    state::{decode_events, encode_events},
};
use crate::state::Buffer;

const MAGIC: &[u8; 8] = b"TOPJAGM\x01";
type MovieHeader = (Time, Time, usize);

fn read_header(bytes: &[u8]) -> Result<(MovieHeader, &[u8]), StateError> {
    let (start, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let (end, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let (len, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let start = Time::jag(u64::from_le_bytes(*start));
    let end = Time::jag(u64::from_le_bytes(*end));
    let len = usize::try_from(u32::from_le_bytes(*len)).map_err(|_| StateError::Invalid)?;
    if end.edge == u64::MAX || start.edge > end.edge {
        return Err(StateError::Invalid);
    }
    Ok(((start, end, len), bytes))
}

fn put_identity(identity: JagReplayIdentity, bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(&identity.machine);
    bytes.extend_from_slice(&identity.behaviour_epoch.to_le_bytes());
    bytes.extend_from_slice(&identity.schema.to_le_bytes());
    for save in identity.initial_saves {
        bytes.extend_from_slice(&save);
    }
}

/// A Jaguar input recording and its portable starting checkpoint.
#[derive(Clone, Debug)]
pub struct JagMovie {
    identity: JagReplayIdentity,
    checkpoint: Vec<u8>,
    start: Time,
    end: Time,
    pub(super) events: Vec<(Time, Input)>,
}

impl JagMovie {
    #[must_use]
    pub const fn identity(&self) -> JagReplayIdentity {
        self.identity
    }

    #[must_use]
    pub const fn start(&self) -> Time {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> Time {
        self.end
    }
    /// Encode the initial File checkpoint and timestamped inputs, including console lines.
    ///
    /// # Errors
    /// The checkpoint length exceeds the wire format.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let len = u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        put_identity(self.identity, &mut bytes);
        bytes.extend_from_slice(&self.start.edge.to_le_bytes());
        bytes.extend_from_slice(&self.end.edge.to_le_bytes());
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        encode_events(&self.events, &mut bytes);
        bytes.extend_from_slice(&top_state::xxh64(0, &bytes).to_le_bytes());
        Ok(bytes)
    }
}

#[derive(Clone)]
pub(super) struct Playback {
    pub movie: Arc<JagMovie>,
    pub cursor: usize,
}

impl Playback {
    pub fn next(&self) -> Option<(Time, Input)> {
        self.movie.events.get(self.cursor).cloned()
    }
}

impl JagSession {
    /// Record from the current field cut, before submitting the next input.
    ///
    /// # Errors
    /// The session must be live, idle between fields and have no queued input.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.local_play_only()
            || self.private
            || self.field.is_some()
            || self.recording.is_some()
            || self.playback.is_some()
            || !self.events.is_empty()
        {
            return Err(StateError::Refused);
        }
        self.recording = Some(self.movie_checkpoint()?);
        Ok(())
    }

    pub(super) fn movie_checkpoint(&self) -> Result<JagMovie, StateError> {
        let mut checkpoint = Buffer(Vec::new());
        self.save_bytes(StateContext::File, &mut checkpoint)?;
        Ok(JagMovie {
            identity: self.replay_identity(),
            checkpoint: checkpoint.0,
            start: self.cut(),
            end: self.cut(),
            events: Vec::new(),
        })
    }

    /// Finish recording at a field cut.
    pub fn finish_movie(&mut self) -> Option<JagMovie> {
        if self.field.is_some() {
            return None;
        }
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// Decode a portable recording against this session's fitted backing.
    ///
    /// # Errors
    /// The recording is incompatible or malformed. Playback also validates
    /// the embedded File checkpoint before changing the running machine.
    pub fn decode_movie(&self, bytes: &[u8]) -> Result<JagMovie, StateError> {
        let (body, checksum) = bytes.split_last_chunk().ok_or(StateError::Invalid)?;
        if top_state::xxh64(0, body) != u64::from_le_bytes(*checksum) {
            return Err(StateError::Invalid);
        }
        let bytes = body.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        let identity = self.replay_identity();
        let mut expected = Vec::new();
        put_identity(identity, &mut expected);
        let bytes = bytes
            .strip_prefix(expected.as_slice())
            .ok_or(StateError::Incompatible)?;
        let ((start, end, len), bytes) = read_header(bytes)?;
        let (checkpoint, events) = bytes.split_at_checked(len).ok_or(StateError::Invalid)?;
        let events = decode_events(
            events,
            self.system.jag_cd_tray().is_some(),
            self.disc_count,
            self.system.jag_skunkboard_input_space().is_some(),
        )?;
        if events.front().is_some_and(|(at, _)| at.edge < start.edge)
            || events.back().is_some_and(|(at, _)| at.edge >= end.edge)
        {
            return Err(StateError::Invalid);
        }
        Ok(JagMovie {
            identity,
            start,
            end,
            checkpoint: checkpoint.to_vec(),
            events: events.into(),
        })
    }

    /// Restore the starting checkpoint and consume the recording privately.
    ///
    /// # Errors
    /// Refuses mismatched settings or other identity data, a bad checkpoint
    /// or a conflicting recording or playback.
    pub fn play_movie(&mut self, movie: Arc<JagMovie>) -> Result<(), StateError> {
        if self.local_play_only()
            || self.field.is_some()
            || self.recording.is_some()
            || self.playback.is_some()
        {
            return Err(StateError::Refused);
        }
        self.check_replay_identity(movie.identity)?;
        self.load_image(
            StateContext::File,
            &movie.checkpoint,
            true,
            Some(movie.start),
        )?;
        self.forget_rewind();
        self.playback = Some(Playback { movie, cursor: 0 });
        Ok(())
    }

    /// Whether playback reached its exclusive final cut and consumed every event.
    #[must_use]
    pub fn movie_finished(&self) -> bool {
        self.playback
            .as_ref()
            .is_some_and(|playback| self.cut() == playback.movie.end && playback.next().is_none())
    }

    /// Leave replay at the current cut and allow new input on the private branch.
    pub fn stop_movie(&mut self) {
        if self.playback.take().is_some()
            && let Some(field) = &mut self.field
        {
            // The movie end may have clipped the original field deadline.
            field.cap = field
                .start
                .edge
                .saturating_add(2 * self.system.jag_nominal_field_ticks())
                .min(u64::MAX - 1);
        }
    }
}
