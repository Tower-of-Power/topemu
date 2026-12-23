// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo Pocket and Pocket Color.

use crate::{DebugError, GuestFaultsView, NgpBiosLogView, NgpHardwareView, NgpProfilerView, Probe};

/// Debugger methods of the Neo Geo Pocket and Pocket Color.
///
/// The `Option` answers are `None` only on a captured view that does not carry the
/// capability. A session always answers `Some`.
pub trait NgpProbeExt: Probe {
    /// Whether each element of a TLCS-900/H block repeat is its own instruction event.
    ///
    /// The switch is off in a new session: a block repeat is one instruction, one trace
    /// entry and one step. Turning it on reports each element that continues, and discards
    /// the retained stop history because the same run would stop at different places.
    fn ngp_iterations(&self) -> Option<bool>;

    /// Turn the block-repeat switch on or off.
    ///
    /// # Errors
    /// Returns `Unsupported` on a captured view.
    fn set_ngp_iterations(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// Whether the TLCS-900/H and Z80 profiler is enabled.
    fn ngp_profiler_enabled(&self) -> Option<bool>;

    /// Enable or disable the profiler. Disabling releases the capture.
    ///
    /// # Errors
    /// Returns `Unsupported` on a captured view.
    fn set_ngp_profiler(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// Read the retained profiling totals and bounded tables.
    ///
    /// # Errors
    /// Returns `Unavailable` when profiling is disabled.
    fn ngp_profiler_view(&self) -> Result<NgpProfilerView, DebugError>;

    /// Clear totals and start a new capture epoch.
    ///
    /// # Errors
    /// Returns `Unavailable` when profiling is disabled.
    fn clear_ngp_profiler(&mut self) -> Result<(), DebugError>;

    /// Whether the hardware viewers are available.
    ///
    /// This is the cheap check the panel list uses. [`Self::ngp_view`] copies the chips.
    fn ngp_hardware(&self) -> bool;

    /// The hardware viewers at the current cut: the graphics chip, the TMP95C061
    /// peripherals, the sound chip and the cartridge flash. A view reads nothing through a
    /// bus, so taking one never changes the machine.
    ///
    /// # Errors
    /// Returns `Unavailable` when the chips cannot be captured.
    fn ngp_view(&self) -> Result<NgpHardwareView, DebugError>;

    /// Whether the BIOS-call log is on.
    fn ngp_bios_log_tracking(&self) -> Option<bool>;

    /// Start or stop logging BIOS system calls. Stopping releases the log. While it is on
    /// every run takes the observed path.
    ///
    /// # Errors
    /// Returns `Unsupported` on a captured view.
    fn set_ngp_bios_log(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The retained BIOS system calls with their arguments and, once they return, results.
    ///
    /// # Errors
    /// Returns `Unavailable` when the log is off.
    fn ngp_bios_log_view(&self) -> Result<NgpBiosLogView, DebugError>;

    /// Drop the logged calls and start a new epoch.
    ///
    /// # Errors
    /// Returns `Unavailable` when the log is off.
    fn clear_ngp_bios_log(&mut self) -> Result<(), DebugError>;

    /// Whether the guest-fault detectors run. They are off until asked for.
    fn ngp_faults_tracking(&self) -> Option<bool>;

    /// Start or stop the detectors. Stopping drops the findings. While they are on every
    /// run takes the observed path.
    ///
    /// # Errors
    /// Returns `Unsupported` on a captured view.
    fn set_ngp_faults(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The findings so far.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn ngp_faults_view(&self) -> Result<GuestFaultsView, DebugError>;

    /// Drop the findings and let every rule report again.
    ///
    /// # Errors
    /// Returns `Unavailable` when the detectors are off.
    fn clear_ngp_faults(&mut self) -> Result<(), DebugError>;
}

/// Debugger commands of the Neo Geo Pocket and Pocket Color.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgpCommand {
    /// Report each element of a block repeat. See [`NgpProbeExt::set_ngp_iterations`].
    Iterations(bool),
    /// Start or stop the BIOS system-call log.
    BiosLog(bool),
    ClearBiosLog,
    /// Start or stop the guest-fault detectors.
    Faults(bool),
    ClearFaults,
}

impl NgpCommand {
    /// Whether the command is admitted only at a stable pause. None is.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        false
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn NgpProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Iterations(on) => probe.set_ngp_iterations(on),
            Self::BiosLog(on) => probe.set_ngp_bios_log(on),
            Self::ClearBiosLog => probe.clear_ngp_bios_log(),
            Self::Faults(on) => probe.set_ngp_faults(on),
            Self::ClearFaults => probe.clear_ngp_faults(),
        }
    }
}
