// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the SNES.

use crate::{DebugError, GuestFaultsView, Probe};

/// Debugger methods of the SNES.
pub trait SnesProbeExt: Probe {
    /// Whether the guest-fault detectors run. They are off until asked for.
    fn snes_faults_tracking(&self) -> bool;

    /// Start or stop the detectors. Stopping drops the findings.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    fn set_snes_faults(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The findings so far.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn snes_faults_view(&self) -> Result<GuestFaultsView, DebugError>;

    /// Drop the findings and let every rule report again.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn clear_snes_faults(&mut self) -> Result<(), DebugError>;
}

/// Debugger commands of the SNES.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesCommand {
    /// Start or stop the guest-fault detectors.
    Faults(bool),
    ClearFaults,
}

impl SnesCommand {
    /// Whether the command is admitted only at a stable pause. Neither
    /// command needs one.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::Faults(_) | Self::ClearFaults => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn SnesProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Faults(enabled) => probe.set_snes_faults(enabled),
            Self::ClearFaults => probe.clear_snes_faults(),
        }
    }
}
