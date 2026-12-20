// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::{cartridge::identify::Family, lynx::LynxInput};
use top_host_api::{EventError, StateContext, StateError, Time};
use top_state::{Put, Xxh64};

use super::LynxSession;

/// ADR-0027 §5 exclusive predicted vertical cut.
pub const LYNX_FRAME_CUT: u8 = 1;

const MAGIC: &[u8; 8] = b"TOPLYNXM";
const VERSION: u8 = 1;
const ENTRY_LEN: usize = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    /// Physical contacts, after session rotation and before Suzy LEFTHAND.
    pub buttons: u8,
    pub pause: bool,
}

/// A portable record of admitted pad edges, starting from an identity-bound
/// File checkpoint. The on-disk family tag is the Lynx-specific movie magic.
pub struct LynxMovie {
    pub frame_cut: u8,
    fingerprint: [u8; 16],
    checkpoint: Vec<u8>,
    entries: Vec<LynxMovieEntry>,
    sealed: bool,
}

pub(super) struct Verification {
    entries: Vec<LynxMovieEntry>,
    cursor: usize,
}

impl LynxMovie {
    #[must_use]
    pub const fn family(&self) -> Family {
        Family::Lynx
    }

    #[must_use]
    pub fn entries(&self) -> &[LynxMovieEntry] {
        &self.entries
    }

    pub(super) fn record_pad(&mut self, entry: LynxMovieEntry) {
        self.entries.push(entry);
    }

    /// # Errors
    /// Refuses a different machine identity, frame cut, invalid File or claim.
    pub fn restore_start(&self, session: &mut LynxSession) -> Result<(), StateError> {
        if !self.matches(session) || !session.patches.is_empty() || session.movie.is_some() {
            return Err(StateError::Incompatible);
        }
        if session.active_integrity_claim() == Some(crate::IntegrityClaim::Verify) {
            if !self.sealed
                || session.cut().edge != 0
                || session.verification.is_some()
                || session.save_bytes(StateContext::File)? != self.checkpoint
            {
                return Err(StateError::Refused);
            }
            // The archive must describe this exact existing cold boot.
            // Verify never imports a checkpoint supplied by the recording.
            session.verification = Some(Verification {
                entries: self.entries.clone(),
                cursor: 0,
            });
            Ok(())
        } else {
            session.load_bytes(StateContext::File, &self.checkpoint)
        }
    }

    /// Feed the entries admitted at the current cut in their original order.
    ///
    /// # Errors
    /// Refuses an identity mismatch, a missed cut or an input queue refusal.
    pub fn replay_due(
        &self,
        session: &mut LynxSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if !self.matches(session)
            || session.movie.is_some()
            || !session.patches.is_empty()
            || session.active_integrity_claim().is_some()
        {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            match entry.accepted_at.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    session.submit(
                        entry.at,
                        LynxInput::Pad {
                            buttons: entry.buttons,
                            pause: entry.pause,
                        },
                    )?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }

    fn matches(&self, session: &LynxSession) -> bool {
        self.frame_cut == LYNX_FRAME_CUT
            && self.fingerprint == session.system.lynx_replay_fingerprint()
    }

    /// Serialize in the production portable Lynx movie format.
    ///
    /// # Errors
    /// Refuses invalid entries or an unrepresentably large checkpoint.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        if self.frame_cut != LYNX_FRAME_CUT || !valid_entries(&self.entries) {
            return Err(StateError::Invalid);
        }
        let checkpoint_len =
            u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&[VERSION, self.frame_cut]);
        bytes.extend_from_slice(&self.fingerprint);
        bytes.extend_from_slice(&checkpoint_len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.accepted_at.edge.to_le_bytes());
            bytes.extend_from_slice(&entry.at.edge.to_le_bytes());
            bytes.extend_from_slice(&[entry.buttons, u8::from(entry.pause)]);
        }
        bytes.extend_from_slice(&checksum(&bytes).to_le_bytes());
        Ok(bytes)
    }

    /// Decode without touching a session.
    ///
    /// # Errors
    /// Refuses incompatible conventions and corrupt or malformed movies.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let header = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        let header = header
            .strip_prefix(&[VERSION, LYNX_FRAME_CUT])
            .ok_or(StateError::Incompatible)?;
        let (body, stored_checksum) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        if checksum(body) != u64::from_le_bytes(*stored_checksum) {
            return Err(StateError::Invalid);
        }
        let (fingerprint, rest) = header
            .split_first_chunk::<16>()
            .ok_or(StateError::Invalid)?;
        let (len, rest) = rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
        let rest = rest
            .get(..rest.len().checked_sub(8).ok_or(StateError::Invalid)?)
            .ok_or(StateError::Invalid)?;
        let (checkpoint, entries) = rest
            .split_at_checked(u32::from_le_bytes(*len) as usize)
            .ok_or(StateError::Invalid)?;
        let entries = entries.as_chunks::<ENTRY_LEN>();
        if !entries.1.is_empty() {
            return Err(StateError::Invalid);
        }
        let entries = entries
            .0
            .iter()
            .map(|bytes| {
                let at = |offset| {
                    Time::lynx(u64::from_le_bytes(
                        bytes[offset..offset + 8].try_into().unwrap(),
                    ))
                };
                if bytes[17] > 1 {
                    return Err(StateError::Invalid);
                }
                Ok(LynxMovieEntry {
                    accepted_at: at(0),
                    at: at(8),
                    buttons: bytes[16],
                    pause: bytes[17] != 0,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !valid_entries(&entries) {
            return Err(StateError::Invalid);
        }
        Ok(Self {
            frame_cut: LYNX_FRAME_CUT,
            fingerprint: *fingerprint,
            checkpoint: checkpoint.to_vec(),
            entries,
            sealed: true,
        })
    }
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}

fn valid_entries(entries: &[LynxMovieEntry]) -> bool {
    entries
        .windows(2)
        .all(|pair| pair[0].accepted_at.edge <= pair[1].accepted_at.edge)
        && entries.iter().all(|entry| {
            entry.accepted_at.domain == Time::lynx(0).domain
                && entry.at.domain == entry.accepted_at.domain
                && entry.accepted_at.edge <= entry.at.edge
                && entry.at.edge != u64::MAX
        })
}

impl LynxSession {
    /// # Errors
    /// Refuses active cheats, debugger, a partial cut or a claimed session.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        self.allow_mutation().map_err(|_| StateError::Refused)?;
        if self.capture.is_some()
            || self.incomplete
            || self.speculative
            || !self.patches.is_empty()
            || self.debugger.is_some()
            || self.movie.is_some()
        {
            return Err(StateError::Refused);
        }
        self.movie = Some(LynxMovie {
            frame_cut: LYNX_FRAME_CUT,
            fingerprint: self.system.lynx_replay_fingerprint(),
            checkpoint: self.save_bytes(StateContext::File)?,
            entries: Vec::new(),
            sealed: false,
        });
        Ok(())
    }

    pub(super) fn feed_verification(&mut self) -> Result<(), EventError> {
        let cut = self.cut();
        let mut verification = self.verification.take().ok_or(EventError::Refused)?;
        let result = (|| {
            while let Some(entry) = verification.entries.get(verification.cursor) {
                if entry.accepted_at.edge > cut.edge {
                    break;
                }
                if entry.accepted_at != cut {
                    return Err(EventError::Past);
                }
                self.submit(
                    entry.at,
                    LynxInput::Pad {
                        buttons: entry.buttons,
                        pause: entry.pause,
                    },
                )?;
                verification.cursor += 1;
            }
            Ok(())
        })();
        self.verification = Some(verification);
        result
    }

    pub fn finish_movie(&mut self) -> Option<LynxMovie> {
        self.movie.take()
    }
}
