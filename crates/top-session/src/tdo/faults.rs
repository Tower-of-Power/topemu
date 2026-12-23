// SPDX-License-Identifier: MPL-2.0
//! Opt-in guest diagnostics on the retained 3DO timeline.

use alloc::boxed::Box;

use top_core::tdo::TdoFaultProbe;
use top_host_api::{DebugError, GuestFaultsView, TdoProbeExt};

use super::TdoSession;

impl TdoSession {
    /// Whether passive 3DO guest-fault observation is enabled.
    #[must_use]
    pub const fn tdo_faults_enabled(&self) -> bool {
        self.faults.is_some()
    }

    /// Enable or disable passive observation of retained execution.
    ///
    /// # Errors
    /// Refuses to enable observation during an active integrity claim.
    pub fn set_tdo_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.integrity_mode() {
                return Err(DebugError::Refused);
            }
            self.faults.get_or_insert_with(Box::default);
        } else {
            self.faults = None;
        }
        Ok(())
    }

    /// Retained guest findings for hosts using the shared diagnostics view.
    ///
    /// # Errors
    /// Returns `Unavailable` while observation is disabled.
    pub fn tdo_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        let faults = self.faults.as_deref().ok_or(DebugError::Unavailable)?;
        Ok(GuestFaultsView {
            found: faults.found().to_vec(),
            ram_armed: false,
        })
    }

    /// Drop the findings and let every rule report again.
    ///
    /// # Errors
    /// Returns `Unavailable` while observation is disabled.
    pub fn clear_tdo_faults(&mut self) -> Result<(), DebugError> {
        if self.faults.is_none() {
            return Err(DebugError::Unavailable);
        }
        self.reset_faults();
        Ok(())
    }

    pub(super) fn reset_faults(&mut self) {
        if let Some(faults) = &mut self.faults {
            **faults = TdoFaultProbe::default();
        }
    }
}

/// The debugger page starts and stops the detectors through the inherent methods.
impl TdoProbeExt for TdoSession {
    fn tdo_faults_tracking(&self) -> bool {
        self.tdo_faults_enabled()
    }

    fn set_tdo_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        Self::set_tdo_faults(self, enabled)
    }

    fn tdo_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Self::tdo_faults_view(self)
    }

    fn clear_tdo_faults(&mut self) -> Result<(), DebugError> {
        Self::clear_tdo_faults(self)
    }
}
