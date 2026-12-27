// SPDX-License-Identifier: MPL-2.0
//! Identity-bound 3DO movies record the applied Control Port and tray stream.

use alloc::{sync::Arc, vec::Vec};
use top_host_api::{CoreSession, StateContext, StateError, Time};
use top_state::Get;

use top_core::tdo::prelude::*;

use super::{
    TdoSession,
    input::{EVENT_LEN, TdoMovieEntry, decode_entry, encode_entry, take},
    state::{append_checksum, checked_body, movie_start_cut},
};

const MAGIC: &[u8; 8] = b"TOPTDOM\x01";

/// A versioned recording with a portable initial state and ordered native input.
#[derive(Clone, Debug)]
pub struct TdoMovie {
    identity: [u8; 16],
    start: Time,
    pub(super) end: Time,
    checkpoint: Vec<u8>,
    pub(super) entries: Vec<TdoMovieEntry>,
}

#[derive(Clone)]
pub(super) struct Playback {
    pub(super) movie: Arc<TdoMovie>,
    pub(super) cursor: usize,
}

impl Playback {
    pub(super) fn next(&self) -> Option<TdoMovieEntry> {
        self.movie.entries.get(self.cursor).copied()
    }
}

impl TdoMovie {
    #[must_use]
    pub const fn start(&self) -> Time {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> Time {
        self.end
    }

    #[must_use]
    pub fn entries(&self) -> &[TdoMovieEntry] {
        &self.entries
    }

    /// Encode a portable recording. The media identity and starting File
    /// checkpoint are embedded, while ROM and disc backing stay external.
    ///
    /// # Errors
    /// Refuses unrepresentable checkpoint lengths.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let checkpoint_len =
            u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&self.identity);
        bytes.extend_from_slice(&self.start.edge.to_be_bytes());
        bytes.extend_from_slice(&self.end.edge.to_be_bytes());
        bytes.extend_from_slice(&checkpoint_len.to_be_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for &entry in &self.entries {
            encode_entry(entry, &mut bytes);
        }
        append_checksum(&mut bytes);
        Ok(bytes)
    }

    /// Decode and validate the movie envelope and input stream.
    ///
    /// # Errors
    /// Refuses incompatible or corrupt bytes and unordered or invalid events.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let mut body = checked_body(bytes, MAGIC)?;
        let identity = Get::get(&mut body).map_err(crate::state::positional_error)?;
        let start = Time::tdo(take(&mut body)?);
        let end = Time::tdo(take(&mut body)?);
        let len = take::<u32>(&mut body)? as usize;
        let (checkpoint, events) = body.split_at_checked(len).ok_or(StateError::Invalid)?;
        if end.edge == u64::MAX || end.edge < start.edge || movie_start_cut(checkpoint)? != start {
            return Err(StateError::Invalid);
        }
        if events.len() % EVENT_LEN != 0 {
            return Err(StateError::Invalid);
        }
        let mut previous = start.edge;
        let mut entries = Vec::with_capacity(events.len() / EVENT_LEN);
        for bytes in events.chunks_exact(EVENT_LEN) {
            let entry = decode_entry(bytes)?;
            if entry.at.edge < previous || entry.at.edge >= end.edge {
                return Err(StateError::Invalid);
            }
            previous = entry.at.edge;
            entries.push(entry);
        }
        Ok(Self {
            identity,
            start,
            end,
            checkpoint: checkpoint.to_vec(),
            entries,
        })
    }
}

impl TdoSession {
    /// Start recording at a full field boundary before queuing the first event.
    ///
    /// # Errors
    /// Refuses private, claimed or busy sessions and a partial cut.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.local_play_only()
            || self.integrity_mode()
            || self.private
            || self.capture_open
            || self.system.tdo_field().start_cut().is_some()
            || self.recording.is_some()
            || self.playback.is_some()
            || !self.pending.is_empty()
        {
            return Err(StateError::Refused);
        }
        self.recording = Some(self.movie_checkpoint()?);
        Ok(())
    }

    pub(super) fn movie_checkpoint(&mut self) -> Result<TdoMovie, StateError> {
        Ok(TdoMovie {
            identity: self.machine_identity().0,
            start: self.cut(),
            end: self.cut(),
            checkpoint: self.save_bytes(StateContext::File)?,
            entries: Vec::new(),
        })
    }

    /// End the recording at a delivery cut. A partially advanced field keeps
    /// recording until the next complete delivery.
    pub fn finish_movie(&mut self) -> Option<TdoMovie> {
        if self.capture_open {
            return None;
        }
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// Start private playback from the movie's File checkpoint.
    ///
    /// # Errors
    /// Refuses foreign identity, corrupt state or a conflicting session mode.
    pub fn play_movie(&mut self, movie: Arc<TdoMovie>) -> Result<(), StateError> {
        if self.local_play_only()
            || self.integrity_mode()
            || self.recording.is_some()
            || self.run_ahead.is_some()
            || self.playback.is_some()
        {
            return Err(StateError::Refused);
        }
        if movie.identity != self.machine_identity().0 {
            return Err(StateError::Incompatible);
        }
        self.load_bytes(StateContext::File, &movie.checkpoint)?;
        self.nvram.detach();
        self.private = true;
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

    /// Leave replay and continue on the movie's detached working copy.
    pub fn stop_movie(&mut self) {
        if self.playback.take().is_some() {
            self.private = false;
        }
    }
}
