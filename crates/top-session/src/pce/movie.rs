// SPDX-License-Identifier: MPL-2.0
//! `HuCard` movies preserve host admission cuts, effect timestamps and tie order.

use alloc::vec::Vec;
use top_core::pce::{PceError, PceHostInput};
use top_host_api::{EventError, StateContext, StateError, Time};

use top_state::{Put, Xxh64};

use super::{Grid, PceButtons, PceSession};

const MAGIC: &[u8] = b"TOPPCEMV\x01";
const ENTRY_LEN: usize = 26;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    pub ordinal: u64,
    pub input: PceHostInput,
}

#[derive(Clone, Debug)]
pub struct PceMovie {
    fingerprint: [u8; 16],
    checkpoint: Vec<u8>,
    entries: Vec<PceMovieEntry>,
}

impl PceMovie {
    #[must_use]
    pub fn entries(&self) -> &[PceMovieEntry] {
        &self.entries
    }

    /// Restore the portable start, including inputs already queued there.
    ///
    /// # Errors
    /// Refuses incompatible content or an invalid checkpoint.
    pub fn restore_start(&self, session: &mut PceSession) -> Result<(), StateError> {
        if self.fingerprint != session.system.pce_fingerprint() {
            return Err(StateError::Incompatible);
        }
        if session.movie.is_some() {
            return Err(StateError::Refused);
        }
        session.load_bytes(StateContext::File, &self.checkpoint)
    }

    /// Replay entries accepted at the current cut, in their original order.
    /// Call at field boundaries and use [`PceSession::advance_to`] for admissions
    /// within a field. Advance `cursor` only after a successful admission.
    ///
    /// # Errors
    /// Refuses skipped admissions, a full queue or simultaneous recording.
    pub fn replay_due(
        &self,
        session: &mut PceSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if self.fingerprint != session.system.pce_fingerprint() || session.movie.is_some() {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            match entry.accepted_at.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    session.submit(entry.at, entry.input)?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }

    /// # Errors
    /// Refuses a checkpoint too large for the portable movie format.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let len = u32::try_from(self.checkpoint.len()).map_err(|_| StateError::BufferTooSmall)?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&self.fingerprint);
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.accepted_at.edge.to_le_bytes());
            bytes.extend_from_slice(&entry.at.edge.to_le_bytes());
            bytes.extend_from_slice(&entry.ordinal.to_le_bytes());
            bytes.extend_from_slice(&match entry.input {
                PceHostInput::Pad(buttons) => [0, buttons.0],
                PceHostInput::Reset => [1, 0],
            });
        }
        bytes.extend_from_slice(&checksum(&bytes).to_le_bytes());
        Ok(bytes)
    }

    /// # Errors
    /// Refuses a foreign convention or a corrupt or malformed movie.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, stored) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        let header = body.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if checksum(body) != u64::from_le_bytes(*stored) {
            return Err(StateError::Invalid);
        }
        let (fingerprint, rest) = header
            .split_first_chunk::<16>()
            .ok_or(StateError::Invalid)?;
        let (len, rest) = rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
        let (checkpoint, events) = rest
            .split_at_checked(u32::from_le_bytes(*len) as usize)
            .ok_or(StateError::Invalid)?;
        let chunks = events.chunks_exact(ENTRY_LEN);
        if !chunks.remainder().is_empty() {
            return Err(StateError::Invalid);
        }
        let entries = chunks.map(decode_entry).collect::<Result<Vec<_>, _>>()?;
        if !entries.windows(2).all(|pair| {
            pair[0].accepted_at.edge <= pair[1].accepted_at.edge
                && pair[0].ordinal.checked_add(1) == Some(pair[1].ordinal)
        }) {
            return Err(StateError::Invalid);
        }
        Ok(Self {
            fingerprint: *fingerprint,
            checkpoint: checkpoint.to_vec(),
            entries,
        })
    }
}

fn decode_entry(bytes: &[u8]) -> Result<PceMovieEntry, StateError> {
    let (accepted, rest) = bytes.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
    let (at, rest) = rest.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
    let (ordinal, tag) = rest.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
    let accepted_at = Time::pce(u64::from_le_bytes(*accepted));
    let at = Time::pce(u64::from_le_bytes(*at));
    Grid.reference_bounds(accepted_at, at)
        .ok_or(StateError::Invalid)?;
    let input = match tag {
        [0, buttons] => PceHostInput::Pad(PceButtons(*buttons)),
        [1, 0] => PceHostInput::Reset,
        _ => return Err(StateError::Invalid),
    };
    Ok(PceMovieEntry {
        accepted_at,
        at,
        ordinal: u64::from_le_bytes(*ordinal),
        input,
    })
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}

impl PceSession {
    /// # Errors
    /// Refuses an existing recording, a partial field or an unencodable state.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.movie.is_some() || !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        self.movie = Some(PceMovie {
            fingerprint: self.system.pce_fingerprint(),
            checkpoint: self.save_bytes(StateContext::File)?.to_vec(),
            entries: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<PceMovie> {
        self.movie.take()
    }

    pub(super) fn submit(&mut self, at: Time, input: PceHostInput) -> Result<(), EventError> {
        let accepted_at = self.cut();
        let ordinal = self
            .system
            .pce_input(Some(at), input)
            .map_err(|error| match error {
                PceError::Past => EventError::Past,
                PceError::QueueFull => EventError::Full,
                _ => EventError::Unsupported,
            })?;
        if matches!(input, PceHostInput::Reset) {
            self.debugger.timeline_changed(accepted_at);
        }
        if let Some(movie) = &mut self.movie {
            movie.entries.push(PceMovieEntry {
                accepted_at,
                at,
                ordinal,
                input,
            });
        }
        Ok(())
    }
}
