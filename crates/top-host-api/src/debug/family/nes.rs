// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the NES and Famicom.

use crate::{DebugError, GuestFaultsView, Probe};

/// Debugger methods of the NES and Famicom.
pub trait NesProbeExt: Probe {
    /// Whether the guest-fault detectors run. They are off until asked for.
    fn nes_faults_tracking(&self) -> bool;

    /// Start or stop the detectors. Stopping drops the findings.
    ///
    /// # Errors
    /// Refuses to start the detectors during an active integrity claim.
    fn set_nes_faults(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The findings so far.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn nes_faults_view(&self) -> Result<GuestFaultsView, DebugError>;

    /// Drop the findings and let every rule report again. The record of written
    /// memory stays.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn clear_nes_faults(&mut self) -> Result<(), DebugError>;
}

/// Debugger commands of the NES and Famicom.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NesCommand {
    /// Start or stop the guest-fault detectors.
    Faults(bool),
    ClearFaults,
}

impl NesCommand {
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
    pub fn apply(self, probe: &mut dyn NesProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Faults(enabled) => probe.set_nes_faults(enabled),
            Self::ClearFaults => probe.clear_nes_faults(),
        }
    }
}
