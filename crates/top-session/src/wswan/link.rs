// SPDX-License-Identifier: MPL-2.0
//! Connector of a cabled session (ADR-0040 §2.7). The caller advances only
//! to the next arrival, admits it at that cut, then continues. Like a
//! speculative frame, a partial run never publishes persistent media.

use alloc::vec::Vec;

use top_core::wswan::WswanExt;
use top_host_api::{AudioSink, StateError, Time};

use super::{WswanSession, present};
use crate::state::positional_error;

impl WswanSession {
    /// Media digests and machine fingerprint for the bench identity.
    #[must_use]
    pub fn link_identity(&self) -> ([[u8; 32]; 2], [u8; 16]) {
        let machine = self.system.machine();
        (machine.media_digests(), machine.identity().fingerprint)
    }

    /// Admit a cable frame at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional machine or an invalid frame.
    pub fn receive_link(&mut self, value: u64) -> Result<(), StateError> {
        self.system.wswan_receive(value).map_err(positional_error)
    }

    /// Run until the exclusive bound or a picture. Returns whether the machine
    /// delivered a new picture. Use this for all runs of a connected seat.
    ///
    /// # Errors
    /// Refuses invalid targets and invalid machine state.
    pub fn advance_link(
        &mut self,
        target: Time,
        audio: &mut dyn AudioSink,
        drives: &mut Vec<(Time, u64)>,
    ) -> Result<bool, StateError> {
        let start = self.cut();
        let before = self.system.machine().field_start();
        let mut output = present::Output {
            video: &mut self.video,
            audio: Some(audio),
        };
        match self
            .system
            .run_wswan_link(target, &mut self.recovery, &mut output, drives)
        {
            top_core::RunOutcome::Reached(cut)
                if cut.edge > start.edge && cut.edge <= target.edge =>
            {
                Ok(self.system.machine().field_start() != before)
            }
            top_core::RunOutcome::StateError(error) => Err(positional_error(error)),
            _ => Err(StateError::Invalid),
        }
    }
}
