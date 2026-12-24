// SPDX-License-Identifier: MPL-2.0
//! Waiting of a processor access for the `E` clock (header, quirk 8).
//!
//! Times are periods of the master crystal, four to a 7 MHz clock and forty
//! to an `E` clock. Phase 0 is the edge at which the timers count.
//!
//! ```text
//! phase  0         16                      40 = 0          24
//!        |  wait   |  selected             | register      | released
//!        +---------+-----------------------+---------------+
//! ```
//!
//! An access that arrives by phase 16 is served at the next phase 0; a
//! later one waits a full `E` clock more. (`WinUAE` \[2], the model it uses
//! for the CD32: `U-4964`.)

/// Crystal periods in one `E` clock.
pub const E_PERIOD: u8 = 40;
/// Last phase at which an access still gets the coming register slot.
pub const SELECT_PHASE: u8 = 16;
/// Crystal periods from the register access to the end of the bus cycle.
pub const RELEASE_DELAY: u8 = 24;

/// When an access takes effect and when the processor goes on, in crystal
/// periods after its arrival.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    /// The register is read or written.
    pub register: u8,
    /// The bus cycle ends.
    pub release: u8,
}

/// The times of an access that arrives `phase` crystal periods after the
/// last timer count. Only the phase within the `E` clock matters.
#[must_use]
pub const fn access(phase: u8) -> Access {
    let phase = phase % E_PERIOD;
    let register = if phase <= SELECT_PHASE {
        E_PERIOD - phase
    } else {
        2 * E_PERIOD - phase
    };
    Access {
        register,
        release: register + RELEASE_DELAY,
    }
}
