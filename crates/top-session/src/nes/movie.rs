// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::cmp::Ordering;
use top_core::nes::NesHostEvent;
use top_core::nes::prelude::*;
use top_host_api::{EventError, StateContext, StateError, Time};

use super::{NesPeerIdentity, NesSession};

/// Exclusive start-of-VBlank field convention in ADR-0029.
pub const NES_FRAME_CONVENTION: u8 = 1;

/// One admitted input. Its index in `NesMovie::entries` is the acceptance ordinal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    pub event: NesHostEvent,
}

/// Portable initial state and host inputs in acceptance order.
#[derive(Clone, Debug)]
pub struct NesMovie {
    checkpoint: Vec<u8>,
    pub identity: NesPeerIdentity,
    pub seed: u64,
    pub entries: Vec<NesMovieEntry>,
}

impl NesMovie {
    pub(super) fn from_parts(
        checkpoint: Vec<u8>,
        identity: NesPeerIdentity,
        seed: u64,
        entries: Vec<NesMovieEntry>,
    ) -> Self {
        Self {
            checkpoint,
            identity,
            seed,
            entries,
        }
    }

    /// Load the initial machine state, including inputs already pending then.
    ///
    /// # Errors
    /// Refuses incompatible identity, malformed state, and integrity claims.
    pub fn restore_start(&self, session: &mut NesSession) -> Result<(), StateError> {
        if self.identity != session.peer_identity() || self.seed != session.system.nes_seed() {
            return Err(StateError::Incompatible);
        }
        session.load_bytes(StateContext::File, &self.checkpoint)
    }

    /// Admit inputs due at the current cut in their original acceptance order.
    ///
    /// # Errors
    /// Refuses missed admission cuts, incompatible identity and invalid input.
    pub fn replay_due(
        &self,
        session: &mut NesSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if session.movie.is_some()
            || self.identity != session.peer_identity()
            || self.seed != session.system.nes_seed()
        {
            return Err(EventError::Refused);
        }
        session.gate.check()?;
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            if entry.accepted_at.domain != cut.domain {
                return Err(EventError::Unsupported);
            }
            match entry.accepted_at.edge.cmp(&cut.edge) {
                Ordering::Less => return Err(EventError::Past),
                Ordering::Greater => break,
                Ordering::Equal => {
                    session.push_port_event(Some(entry.at), entry.event)?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }
}

impl NesSession {
    /// Begin recording input admissions from the current exclusive cut.
    ///
    /// # Errors
    /// Refuses duplicate recording, invalid state, and integrity claims.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        if self.movie.is_some() {
            return Err(StateError::Invalid);
        }
        if self.debugger.is_some() {
            return Err(StateError::Refused);
        }
        let checkpoint = self.save_bytes(StateContext::File)?;
        self.movie = Some(NesMovie {
            checkpoint,
            identity: self.peer_identity(),
            seed: self.system.nes_seed(),
            entries: Vec::new(),
        });
        Ok(())
    }

    /// Finish recording and return its independent checkpoint and event log.
    pub fn finish_movie(&mut self) -> Option<NesMovie> {
        self.movie.take()
    }
}
