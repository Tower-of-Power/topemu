// SPDX-License-Identifier: MPL-2.0
//! NES guest-fault controls and delivery through the shared host notice.

use alloc::{boxed::Box, vec::Vec};
use top_core::nes::NesFaultProbe;
use top_host_api::{DebugError, GuestFaultsView, NesProbeExt, guest::GuestDiagnostic};

use crate::NesSession;

impl NesSession {
    /// Whether passive guest-fault observation is enabled.
    #[must_use]
    pub const fn nes_faults_enabled(&self) -> bool {
        self.faults.is_some()
    }

    /// Start or stop passive guest-fault observation.
    ///
    /// # Errors
    /// Refuses to start the detectors during an active integrity claim.
    pub fn set_nes_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.active_integrity_claim().is_some() {
                return Err(DebugError::Refused);
            }
            if self.faults.is_none() {
                self.faults = Some(Box::new(NesFaultProbe::new(self.system())));
            }
        } else {
            self.faults = None;
        }
        Ok(())
    }

    /// Retained guest findings for the shared notice and Copy prompt panel.
    ///
    /// # Errors
    /// Returns `Unavailable` while the detectors are stopped.
    pub fn nes_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        let probe = self.faults.as_deref().ok_or(DebugError::Unavailable)?;
        Ok(GuestFaultsView {
            found: probe.found().to_vec(),
            ram_armed: probe.ram_armed(),
        })
    }

    /// Let rules report again without losing WRAM initialisation history.
    ///
    /// # Errors
    /// Returns `Unavailable` while the detectors are stopped.
    pub fn clear_nes_faults(&mut self) -> Result<(), DebugError> {
        let probe = self.faults.as_deref_mut().ok_or(DebugError::Unavailable)?;
        probe.clear();
        Ok(())
    }

    /// Deliver new findings to a host without clearing the debugger view.
    pub fn take_guest_diagnostics(&mut self) -> Vec<GuestDiagnostic> {
        self.faults
            .as_deref_mut()
            .map_or_else(Vec::new, NesFaultProbe::take)
    }

    pub(crate) fn invalidate_nes_faults(&mut self, restored: bool) {
        if let Some(probe) = self.faults.as_deref_mut() {
            probe.invalidate();
            if restored {
                probe.clear();
            }
        }
    }
}

/// The debugger page starts and stops the detectors through the inherent methods.
impl NesProbeExt for NesSession {
    fn nes_faults_tracking(&self) -> bool {
        self.nes_faults_enabled()
    }

    fn set_nes_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        Self::set_nes_faults(self, enabled)
    }

    fn nes_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Self::nes_faults_view(self)
    }

    fn clear_nes_faults(&mut self) -> Result<(), DebugError> {
        Self::clear_nes_faults(self)
    }
}
