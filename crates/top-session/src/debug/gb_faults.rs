// SPDX-License-Identifier: MPL-2.0
//! Game Boy guest-fault controls and delivery through the shared host notice.

use alloc::vec::Vec;
use top_core::{System, gb::Gb};
use top_host_api::{DebugError, GbFaultsView, guest::GuestDiagnostic};

use super::gb::GbDebugger;

impl GbDebugger {
    pub(crate) const fn faults_enabled(&self) -> bool {
        self.observer.faults_enabled()
    }

    pub(crate) fn set_faults(&mut self, system: &System<Gb>, enabled: bool) {
        if enabled {
            self.observer.start_faults(system);
        } else {
            self.observer.stop_faults();
        }
    }

    pub(crate) fn faults_view(&self) -> Result<GbFaultsView, DebugError> {
        let (found, ram_armed) = self.observer.faults().ok_or(DebugError::Unavailable)?;
        Ok(GbFaultsView {
            found: found.to_vec(),
            ram_armed,
        })
    }

    pub(crate) fn clear_faults(&mut self) -> Result<(), DebugError> {
        if !self.faults_enabled() {
            return Err(DebugError::Unavailable);
        }
        self.observer.clear_faults();
        Ok(())
    }

    pub(crate) fn take_faults(&mut self) -> Vec<GuestDiagnostic> {
        self.observer.take_faults()
    }
}
