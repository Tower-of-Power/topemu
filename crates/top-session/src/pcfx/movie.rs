// SPDX-License-Identifier: MPL-2.0
//! Identity-bound input movies: a File checkpoint, then every admitted input
//! with the cut that accepted it and its timestamp, in acceptance order.

use alloc::vec::Vec;
use top_core::pcfx::{PcfxHostEvent, PcfxPortDevice};
use top_host_api::{StateContext, StateError, Time};
use top_state::{Put, Xxh64};

use super::{
    PcfxSession,
    input::{PORTS, device_from_id, device_id},
};

const MAGIC: &[u8; 8] = b"TOPPCFXM";
const VERSION: u8 = 1;
const ENTRY_LEN: usize = 28;
/// Entry value of an eject.
const NO_DISC: u16 = 256;

/// One admitted input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxMovieEntry {
    /// Cut at which the session accepted the input.
    pub accepted_at: Time,
    /// Requested timestamp.
    pub at: Time,
    pub event: PcfxHostEvent,
}

#[derive(Clone)]
pub struct PcfxMovie {
    pub(super) fingerprint: [u8; 16],
    pub(super) checkpoint: Vec<u8>,
    pub(super) entries: Vec<PcfxMovieEntry>,
    pub(super) end: Time,
}

#[derive(Clone)]
pub(super) struct Playback {
    pub(super) movie: PcfxMovie,
    pub(super) cursor: usize,
}

impl Playback {
    pub(super) fn next(&self) -> Option<PcfxMovieEntry> {
        self.movie.entries.get(self.cursor).copied()
    }
}

impl PcfxMovie {
    #[must_use]
    pub fn entries(&self) -> &[PcfxMovieEntry] {
        &self.entries
    }

    /// The cut at which recording stopped.
    #[must_use]
    pub const fn end(&self) -> Time {
        self.end
    }

    /// Serialize the movie.
    ///
    /// # Errors
    /// Refuses an unrepresentably large checkpoint or a debug write.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let len = u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        bytes.push(VERSION);
        bytes.extend_from_slice(&self.fingerprint);
        bytes.extend_from_slice(&self.end.edge.to_le_bytes());
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for entry in &self.entries {
            let (kind, port, value, motion) = match entry.event {
                PcfxHostEvent::Reset => (0, 0, 0, [0; 2]),
                PcfxHostEvent::Device { port, device } => {
                    let value =
                        u16::try_from(device_id(device)).map_err(|_| StateError::Invalid)?;
                    (1, port, value, [0; 2])
                }
                PcfxHostEvent::Pad { port, buttons } => (2, port, buttons, [0; 2]),
                PcfxHostEvent::Mouse {
                    port,
                    buttons,
                    dx,
                    dy,
                } => (3, port, u16::from(buttons), [dx, dy]),
                PcfxHostEvent::Disc(disc) => (4, 0, disc.map_or(NO_DISC, u16::from), [0; 2]),
                PcfxHostEvent::Write { .. } => return Err(StateError::Invalid),
            };
            bytes.extend_from_slice(&entry.accepted_at.edge.to_le_bytes());
            bytes.extend_from_slice(&entry.at.edge.to_le_bytes());
            bytes.extend_from_slice(&[kind, port]);
            bytes.extend_from_slice(&value.to_le_bytes());
            for axis in motion {
                bytes.extend_from_slice(&axis.to_le_bytes());
            }
        }
        let sum = checksum(&bytes);
        bytes.extend_from_slice(&sum.to_le_bytes());
        Ok(bytes)
    }

    /// Decode without touching a session.
    ///
    /// # Errors
    /// Refuses another format or version and corrupt or malformed movies.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, sum) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        let body = body.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        let body = body
            .strip_prefix(&[VERSION])
            .ok_or(StateError::Incompatible)?;
        if checksum(&bytes[..bytes.len() - sum.len()]) != u64::from_le_bytes(*sum) {
            return Err(StateError::Invalid);
        }
        let (fingerprint, body) = body.split_first_chunk::<16>().ok_or(StateError::Invalid)?;
        let (end, body) = body.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
        let (len, body) = body.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
        let len = usize::try_from(u32::from_le_bytes(*len)).map_err(|_| StateError::Invalid)?;
        let (checkpoint, entries) = body.split_at_checked(len).ok_or(StateError::Invalid)?;
        let chunks = entries.chunks_exact(ENTRY_LEN);
        if !chunks.remainder().is_empty() {
            return Err(StateError::Invalid);
        }
        let end = Time::pcfx(u64::from_le_bytes(*end));
        let entries = chunks.map(decode_entry).collect::<Result<Vec<_>, _>>()?;
        if !entries
            .windows(2)
            .all(|pair| pair[0].accepted_at.edge <= pair[1].accepted_at.edge)
            || entries
                .last()
                .is_some_and(|last| last.accepted_at.edge > end.edge)
        {
            return Err(StateError::Invalid);
        }
        Ok(Self {
            fingerprint: *fingerprint,
            checkpoint: checkpoint.to_vec(),
            entries,
            end,
        })
    }
}

fn decode_entry(bytes: &[u8]) -> Result<PcfxMovieEntry, StateError> {
    let (accepted, rest) = bytes.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
    let (at, rest) = rest.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
    let (&[kind, port, low, high], rest) =
        rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
    let (dx, rest) = rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
    let (dy, _) = rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
    let value = u16::from_le_bytes([low, high]);
    let (dx, dy) = (i32::from_le_bytes(*dx), i32::from_le_bytes(*dy));
    let accepted_at = Time::pcfx(u64::from_le_bytes(*accepted));
    let at = Time::pcfx(u64::from_le_bytes(*at));
    if port >= PORTS || at.edge < accepted_at.edge || (kind != 3 && (dx, dy) != (0, 0)) {
        return Err(StateError::Invalid);
    }
    let event = match kind {
        0 if port == 0 && value == 0 => PcfxHostEvent::Reset,
        1 => PcfxHostEvent::Device {
            port,
            device: device_from_id(u32::from(value)).ok_or(StateError::Invalid)?,
        },
        2 => PcfxHostEvent::Pad {
            port,
            buttons: value,
        },
        3 => PcfxHostEvent::Mouse {
            port,
            buttons: u8::try_from(value).map_err(|_| StateError::Invalid)?,
            dx,
            dy,
        },
        4 if port == 0 && value <= NO_DISC => PcfxHostEvent::Disc(u8::try_from(value).ok()),
        _ => return Err(StateError::Invalid),
    };
    Ok(PcfxMovieEntry {
        accepted_at,
        at,
        event,
    })
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}

impl PcfxSession {
    /// Start recording from the current field boundary.
    ///
    /// # Errors
    /// Refuses claims, a private timeline, a partial field or an active movie.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.integrity_mode()
            || self.private
            || self.debugger_has_freezes()
            || !self.slot_ready()
            || self.recording.is_some()
            || self.playback.is_some()
        {
            return Err(StateError::Refused);
        }
        let checkpoint = self.save_bytes(StateContext::File)?;
        self.recording = Some(PcfxMovie {
            fingerprint: self.system.pcfx_replay_fingerprint(),
            checkpoint,
            entries: Vec::new(),
            end: self.cut(),
        });
        Ok(())
    }

    /// Stop recording. `None` without an active recording.
    pub fn finish_movie(&mut self) -> Option<PcfxMovie> {
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// Restore the movie's checkpoint and replay its inputs on the following
    /// fields. Live input is refused until playback passes the movie's end.
    ///
    /// # Errors
    /// Refuses claims, an active recording or unfinished replay, another machine
    /// identity and an invalid checkpoint.
    pub fn play_movie(&mut self, movie: &PcfxMovie) -> Result<(), StateError> {
        if self.integrity_mode() || self.recording.is_some() || self.replaying() {
            return Err(StateError::Refused);
        }
        if movie.fingerprint != self.system.pcfx_replay_fingerprint() {
            return Err(StateError::Incompatible);
        }
        self.load_bytes(StateContext::File, &movie.checkpoint)?;
        self.run_ahead = None;
        self.predictor = None;
        self.playback = Some(Playback {
            movie: movie.clone(),
            cursor: 0,
        });
        Ok(())
    }

    #[must_use]
    pub const fn playing_movie(&self) -> bool {
        self.playback.is_some()
    }

    /// Whether a movie still has something to replay.
    pub(super) fn replaying(&self) -> bool {
        self.playback.is_some() && !self.playback_finished()
    }

    /// Whether a movie has replayed all its inputs up to its end cut.
    pub(super) fn playback_finished(&self) -> bool {
        self.playback.as_ref().is_some_and(|playback| {
            playback.next().is_none() && self.cut().edge >= playback.movie.end.edge
        })
    }
}

// Entries carry a port device, so keep the codec total over the enum.
const _: () = assert!(device_id(PcfxPortDevice::Mouse) == 2);
