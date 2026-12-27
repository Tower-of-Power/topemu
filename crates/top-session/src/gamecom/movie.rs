// SPDX-License-Identifier: MPL-2.0
//! Recorded input: a state file and every change of keys and stylus at its
//! cut. The stylus is kept in picture pixels, so playback does not depend
//! on the size of the host's window. Changes made after the last frame
//! belong to the ending cut, even if the recording spans no frames.

use alloc::{sync::Arc, vec::Vec};

use top_core::gamecom::{GamecomExt, Pointer};
use top_host_api::{StateContext, StateError, Time};

use super::{GamecomSession, Input};

const MAGIC: &[u8; 8] = b"TOPGCMM\x01";
const EVENT_LEN: usize = 15;

/// Input recorded from one cut to another.
#[derive(Clone, Debug)]
pub struct GamecomMovie {
    fingerprint: [u8; 16],
    checkpoint: Vec<u8>,
    start: Time,
    end: Time,
    pub(super) events: Vec<(Time, Input)>,
}

pub(super) struct Playback {
    pub(super) movie: Arc<GamecomMovie>,
    cursor: usize,
}

fn split<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], StateError> {
    let (head, tail) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    *bytes = tail;
    Ok(*head)
}

impl GamecomMovie {
    #[must_use]
    pub const fn start(&self) -> Time {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> Time {
        self.end
    }

    /// The portable form.
    ///
    /// # Errors
    /// The state file is too long for the format.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let len = u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&self.fingerprint);
        bytes.extend_from_slice(&self.start.edge.to_le_bytes());
        bytes.extend_from_slice(&self.end.edge.to_le_bytes());
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for (at, input) in &self.events {
            bytes.extend_from_slice(&at.edge.to_le_bytes());
            let (kind, [a, b]) = match *input {
                Input::Keys(keys) => (0, [keys, 0]),
                Input::Pointer(pointer) => (1, [pointer.x, pointer.y]),
                Input::Reset => (2, [0; 2]),
            };
            let (offscreen, buttons) = match *input {
                Input::Pointer(pointer) => (pointer.offscreen, pointer.buttons),
                _ => (false, 0),
            };
            bytes.push(kind);
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&[u8::from(offscreen), buttons]);
        }
        bytes.extend_from_slice(&top_state::xxh64(0, &bytes).to_le_bytes());
        Ok(bytes)
    }

    /// Reads the portable form.
    ///
    /// # Errors
    /// Refuses another format and damaged bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, sum) = bytes.split_last_chunk().ok_or(StateError::Invalid)?;
        let mut rest = body.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if top_state::xxh64(0, body) != u64::from_le_bytes(*sum) {
            return Err(StateError::Invalid);
        }
        let fingerprint = split(&mut rest)?;
        let start = u64::from_le_bytes(split(&mut rest)?);
        let end = u64::from_le_bytes(split(&mut rest)?);
        let len = u32::from_le_bytes(split(&mut rest)?) as usize;
        let (checkpoint, mut rest) = rest.split_at_checked(len).ok_or(StateError::Invalid)?;
        let mut events = Vec::with_capacity(rest.len() / EVENT_LEN);
        let mut last = start;
        while !rest.is_empty() {
            let at = u64::from_le_bytes(split(&mut rest)?);
            let [kind] = split(&mut rest)?;
            let a = u16::from_le_bytes(split(&mut rest)?);
            let b = u16::from_le_bytes(split(&mut rest)?);
            let [offscreen, buttons] = split(&mut rest)?;
            if at < last || at > end || offscreen > 1 {
                return Err(StateError::Invalid);
            }
            last = at;
            let input = match kind {
                0 => Input::Keys(a),
                1 => Input::Pointer(Pointer {
                    x: a,
                    y: b,
                    offscreen: offscreen != 0,
                    buttons,
                }),
                2 => Input::Reset,
                _ => return Err(StateError::Invalid),
            };
            events.push((Time::gamecom(at), input));
        }
        if start > end {
            return Err(StateError::Invalid);
        }
        Ok(Self {
            fingerprint,
            checkpoint: checkpoint.to_vec(),
            start: Time::gamecom(start),
            end: Time::gamecom(end),
            events,
        })
    }
}

impl GamecomSession {
    /// Records from the current cut on.
    ///
    /// # Errors
    /// Refuses while another movie records or plays.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        self.recording = Some(GamecomMovie {
            fingerprint: self.system.gamecom_fingerprint(),
            checkpoint: self.save_bytes(StateContext::File)?,
            start: self.cut(),
            end: self.cut(),
            events: Vec::new(),
        });
        Ok(())
    }

    /// Ends the recording at the current cut.
    pub fn finish_movie(&mut self) -> Option<GamecomMovie> {
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// Goes to the start of a movie and plays it. The host's own input is
    /// refused until [`GamecomSession::stop_movie`].
    ///
    /// # Errors
    /// Refuses a movie of another launch and changes nothing.
    pub fn play_movie(&mut self, movie: Arc<GamecomMovie>) -> Result<(), StateError> {
        if self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        if movie.fingerprint != self.system.gamecom_fingerprint() {
            return Err(StateError::Incompatible);
        }
        self.restore(StateContext::File, &movie.checkpoint)?;
        self.forget_rewind();
        self.playback = Some(Playback { movie, cursor: 0 });
        self.replay_end()
    }

    /// Apply changes in recording order. Advance the cursor only once the
    /// machine has accepted each change.
    pub(super) fn replay_inputs(&mut self) -> Result<(), StateError> {
        let cut = self.cut();
        while let Some(playback) = &self.playback {
            let Some(&(at, input)) = playback.movie.events.get(playback.cursor) else {
                break;
            };
            if at.edge > cut.edge {
                break;
            }
            self.apply(input).map_err(|_| StateError::Refused)?;
            if let Some(playback) = &mut self.playback {
                playback.cursor += 1;
            }
        }
        Ok(())
    }

    /// No next frame will start at this cut to consume a final release.
    pub(super) fn replay_end(&mut self) -> Result<(), StateError> {
        let cut = self.cut();
        if self.playback.as_ref().is_some_and(|p| p.movie.end == cut) {
            self.replay_inputs()?;
        }
        Ok(())
    }

    /// Whether the movie that plays is at its end, with all its input given.
    #[must_use]
    pub fn movie_finished(&self) -> bool {
        self.playback.as_ref().is_some_and(|playback| {
            self.cut() == playback.movie.end && playback.cursor == playback.movie.events.len()
        })
    }

    /// Gives the input back to the host, at the current cut.
    pub fn stop_movie(&mut self) {
        self.playback = None;
    }
}
