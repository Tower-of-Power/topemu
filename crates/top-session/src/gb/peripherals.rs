// SPDX-License-Identifier: MPL-2.0
//! Deterministic session API for Game Boy peripherals (Barcode Boy 13-digit
//! swipes and Pocket Sonar water-column profiles).
//!
//! Both inputs are host events, so a movie holds them. The driver of a movie
//! must send the events itself: the `submit_*` methods are for a caller that
//! owns the session.
//!
//! Attaching or detaching the Barcode Boy is not an event. The manifest of a
//! movie names a reader that is attached when the movie starts. No command of
//! the runtime reaches these two methods, and the state hash tells an attached
//! reader from none, so a change during a movie cannot replay as equal.

use top_core::{
    SubmitError,
    gb::{BARCODE_DIGITS, GbExt, SONAR_MAX_PROFILE_BYTES},
};
use top_host_api::{
    CoreSession, EventError, HostEvent, HostEventKind, Time,
    gb::{BarcodeDigits, SonarSamples},
};

use super::GbSession;

const _: () =
    assert!(BarcodeDigits::LEN == BARCODE_DIGITS && SonarSamples::MAX == SONAR_MAX_PROFILE_BYTES);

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

    /// Send [`HostEventKind::GbBarcodeSwipe`], at the current cut without `at`.
    /// Returns the time of the event.
    ///
    /// # Errors
    /// Refuses locked integrity sessions, wrong domain/seat/topology, past
    /// timestamps, anything but 13 ASCII digits, and full queues.
    pub fn submit_barcode_swipe(
        &mut self,
        at: Option<Time>,
        seat: u8,
        digits: &[u8],
    ) -> Result<Time, EventError> {
        let digits = BarcodeDigits::new(digits).ok_or(EventError::Unsupported)?;
        self.submit(at, HostEventKind::GbBarcodeSwipe { seat, digits })
    }

    /// Send [`HostEventKind::GbSonarProfile`], at the current cut without `at`.
    /// Returns the time of the event.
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
        let samples = SonarSamples::new(samples).ok_or(EventError::Unsupported)?;
        self.submit(at, HostEventKind::GbSonarProfile { seat, samples })
    }

    fn submit(&mut self, at: Option<Time>, kind: HostEventKind) -> Result<Time, EventError> {
        let at = at.unwrap_or_else(|| self.cut());
        self.push_event(HostEvent { at: Some(at), kind })?;
        Ok(at)
    }
}

const fn submit_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}
