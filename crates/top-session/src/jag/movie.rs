// SPDX-License-Identifier: MPL-2.0
//! Private playback of applied Jaguar input at the original exclusive cuts.

use alloc::{sync::Arc, vec::Vec};
use top_host_api::{StateContext, StateError, Time};

use super::{Input, JagReplayIdentity, JagSession};
use crate::state::Buffer;

/// A Jaguar input recording and its portable starting checkpoint.
#[derive(Clone, Debug)]
pub struct JagMovie {
    identity: JagReplayIdentity,
    checkpoint: Vec<u8>,
    end: Time,
    pub(super) events: Vec<(Time, Input)>,
}

impl JagMovie {
    #[must_use]
    pub const fn identity(&self) -> JagReplayIdentity {
        self.identity
    }

    #[must_use]
    pub const fn end(&self) -> Time {
        self.end
    }
}

pub(super) struct Playback {
    pub movie: Arc<JagMovie>,
    pub cursor: usize,
}

impl Playback {
    pub fn next(&self) -> Option<(Time, Input)> {
        self.movie.events.get(self.cursor).copied()
    }
}

impl JagSession {
    /// Record from the current field cut, before submitting the next input.
    ///
    /// # Errors
    /// The session must be live, idle between fields and have no queued input.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.private
            || self.field.is_some()
            || self.recording.is_some()
            || self.playback.is_some()
            || !self.events.is_empty()
        {
            return Err(StateError::Refused);
        }
        let mut checkpoint = Buffer(Vec::new());
        self.save_bytes(StateContext::File, &mut checkpoint)?;
        self.recording = Some(JagMovie {
            identity: self.replay_identity(),
            checkpoint: checkpoint.0,
            end: self.cut(),
            events: Vec::new(),
        });
        Ok(())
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

    /// Restore the starting checkpoint and consume the recording privately.
    ///
    /// # Errors
    /// Refuses mismatched settings or other identity data, a bad checkpoint
    /// or a conflicting recording or playback.
    pub fn play_movie(&mut self, movie: Arc<JagMovie>) -> Result<(), StateError> {
        if self.field.is_some() || self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        self.check_peer(movie.identity)?;
        self.load_bytes(StateContext::File, &movie.checkpoint)?;
        self.private = true;
        self.playback = Some(Playback { movie, cursor: 0 });
        Ok(())
    }
}
