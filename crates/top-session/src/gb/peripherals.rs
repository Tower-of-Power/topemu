// SPDX-License-Identifier: MPL-2.0
//! Deterministic session API for Game Boy peripherals (Barcode Boy 13-digit
//! swipes and Pocket Sonar water-column profiles).
//!
//! Movie recording for these two inputs waits on `HostEventKind` wire tags
//! (reserved tags 47 and 48; follow-up issue #4417).

use top_core::{
    SubmitError,
    gb::{BARCODE_DIGITS, GbExt, SONAR_MAX_PROFILE_BYTES, valid_barcode_digits},
};
use top_host_api::{EventError, Time};

use super::GbSession;

impl GbSession {
    /// Attach and power on the standalone Barcode Boy serial endpoint on seat 0.
    ///
    /// # Errors
    /// Refuses locked integrity sessions or provisional cuts.
    pub fn attach_barcode_boy(&mut self) -> Result<(), EventError> {
        self.gate.check()?;
        self.system.gb_attach_barcode_boy().map_err(submit_error)?;
        self.display.invalidate();
        Ok(())
    }

    /// Detach the standalone Barcode Boy serial endpoint, cancelling any active
    /// send and releasing the serial wire.
    ///
    /// # Errors
    /// Refuses locked integrity sessions or provisional cuts.
    pub fn detach_barcode_boy(&mut self) -> Result<(), EventError> {
        self.gate.check()?;
        self.system.gb_detach_barcode_boy().map_err(submit_error)?;
        self.display.invalidate();
        Ok(())
    }

    /// Whether the standalone Barcode Boy serial endpoint is currently attached.
    #[must_use]
    pub const fn barcode_boy_attached(&self) -> bool {
        self.system.machine().barcode_boy().is_attached()
    }

    /// Submit a Barcode Boy 13-digit ASCII swipe event through the session gate.
    ///
    /// Resolves `at` once at the current cut when omitted and validates and
    /// queues the owned 13-digit payload atomically.
    ///
    /// # Errors
    /// Refuses locked integrity sessions, wrong domain/seat/topology, past
    /// timestamps, non-13-digit or non-ASCII-digit payloads, and full queues.
    pub fn submit_barcode_swipe(
        &mut self,
        at: Option<Time>,
        seat: u8,
        digits: &[u8],
    ) -> Result<Time, EventError> {
        self.gate.check()?;
        let accepted_at = self.cut();
        let resolved = at.unwrap_or(accepted_at);
        let payload: [u8; BARCODE_DIGITS] =
            digits.try_into().map_err(|_| EventError::Unsupported)?;
        if !valid_barcode_digits(&payload) {
            return Err(EventError::Unsupported);
        }
        self.system
            .gb_submit_barcode_swipe(resolved, seat, &payload)
            .map_err(submit_error)?;
        Ok(resolved)
    }

    /// Submit a Pocket Sonar `0..=256`-byte water-column profile through the session gate.
    ///
    /// Resolves `at` once at the current cut when omitted and validates and
    /// queues the owned sample bytes atomically.
    ///
    /// # Errors
    /// Refuses locked integrity sessions, non-sonar cartridges, wrong seat,
    /// foreign/past timestamps, payloads above 256 bytes, and full queues.
    pub fn submit_sonar_profile(
        &mut self,
        at: Option<Time>,
        seat: u8,
        samples: &[u8],
    ) -> Result<Time, EventError> {
        self.gate.check()?;
        let accepted_at = self.cut();
        let resolved = at.unwrap_or(accepted_at);
        if samples.len() > SONAR_MAX_PROFILE_BYTES {
            return Err(EventError::Unsupported);
        }
        self.system
            .gb_submit_sonar_profile(resolved, seat, samples)
            .map_err(submit_error)?;
        Ok(resolved)
    }
}

const fn submit_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}
