// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::gb::GbExt;
use top_host_api::{EventError, HostEventKind, StateContext, StateError, Time};

use super::{GbPeripheralMovieEntry, GbSession};

/// ADR-0025 logical frame convention used by both GB library labels.
pub const GB_FRAME_CONVENTION: u8 = 3;

/// One input, including its admission cut and its guest effect timestamp.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    pub kind: HostEventKind,
}

/// Initial portable state and ordered accepted events. The checkpoint embeds
/// the exact seed, durable data and the already consumed initial RTC inputs.
#[derive(Clone, Debug)]
pub struct GbMovie {
    checkpoint: Vec<u8>,
    pub frame_convention: u8,
    pub seed: u64,
    pub initial_rtc_events: Vec<HostEventKind>,
    pub entries: Vec<GbMovieEntry>,
    pub peripheral_entries: Vec<GbPeripheralMovieEntry>,
    pub(super) next_peripheral_order: u64,
}

impl GbMovie {
    /// Install the movie checkpoint. The RTC events in the initial manifest
    /// describe inputs already applied to that image.
    ///
    /// # Errors
    /// Refuses convention or seed mismatches and invalid or forbidden states.
    pub fn restore_start(&self, session: &mut GbSession) -> Result<(), StateError> {
        if self.frame_convention != GB_FRAME_CONVENTION || self.seed != session.system.gb_seed() {
            return Err(StateError::Incompatible);
        }
        session.load_bytes(StateContext::File, &self.checkpoint)
    }

    /// Replay all inputs admitted at the session's current cut in log order.
    /// Advance the session to event admission cuts when replaying a split run.
    ///
    /// # Errors
    /// Refuses malformed or missed event cuts and invalid guest inputs.
    pub fn replay_due(
        &self,
        session: &mut GbSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if self.frame_convention != GB_FRAME_CONVENTION || session.movie.is_some() {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            if entry.accepted_at.domain != cut.domain {
                return Err(EventError::Unsupported);
            }
            match entry.accepted_at.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    session.dispatch(entry.at, &entry.kind)?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }
}

impl GbSession {
    /// Start recording at a complete-frame opening. The movie's initial
    /// state captures any RTC catch-up that the session applied on reopen.
    ///
    /// # Errors
    /// Refuses active cheats, existing recording, a partial prefix or the
    /// integrity gate, as well as an unencodable initial state.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        if self.movie.is_some()
            || !self.cheats.is_empty()
            || !self.system.gb_video_start().is_complete()
        {
            return Err(StateError::Invalid);
        }
        let checkpoint = self.save_bytes(StateContext::File)?;
        let mut initial_rtc_events = Vec::new();
        if let Some(epoch_seconds) = self.rtc.start {
            initial_rtc_events.push(HostEventKind::GbRtcStart {
                seat: 0,
                epoch_seconds,
            });
        }
        if let Some((elapsed_seconds, anchor_seconds)) = self.rtc.reopen {
            initial_rtc_events.push(HostEventKind::GbRtcAdvance {
                seat: 0,
                elapsed_seconds,
                anchor_seconds,
            });
        }
        self.movie = Some(GbMovie {
            checkpoint,
            frame_convention: GB_FRAME_CONVENTION,
            seed: self.system.gb_seed(),
            initial_rtc_events,
            entries: Vec::new(),
            peripheral_entries: Vec::new(),
            next_peripheral_order: 0,
        });
        Ok(())
    }

    /// Finish recording and return its independent checkpoint and event log.
    pub fn finish_movie(&mut self) -> Option<GbMovie> {
        self.movie.take()
    }
}
