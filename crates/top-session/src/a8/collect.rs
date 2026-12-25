// SPDX-License-Identifier: MPL-2.0
//! Opt-in SALLY trace and physical code/data coverage for the XEGS.

use alloc::string::String;

use top_core::a8::debug::CARTRIDGE;
use top_host_api::{CdlConfig, DebugError, Probe, TraceConfig, TraceCpuMask};
use top_probe::a5200::export::{Dialect, export_a8_source};

use super::{A8Session, memory};
use crate::debug::{a2600_cdl::Cdl, a2600_collect::Collected};

pub(super) const SALLY_MASK: TraceCpuMask = TraceCpuMask::from_bits(0x10);

impl A8Session {
    pub(super) fn configure_trace(
        &mut self,
        config: Option<TraceConfig>,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if config.is_some_and(|config| !config.is_valid_for(SALLY_MASK)) {
            return Err(DebugError::InvalidTarget);
        }
        if config.is_some() {
            self.debugger();
        }
        let staging = &mut *self.staging;
        if let Some(inspect) = &mut staging.inspect {
            staging
                .collected
                .set_trace(&mut inspect.obs.collector, config, SALLY_MASK)?;
        }
        self.detach_idle_observer();
        Ok(())
    }

    pub(super) fn coverage(&self) -> Option<&Cdl> {
        Collected::cdl(self.staging.inspect.as_ref()?.obs.collector.as_deref())
    }

    pub(super) fn configure_coverage(
        &mut self,
        config: Option<CdlConfig>,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if config.is_some_and(|config| config.cpus != SALLY_MASK) {
            return Err(DebugError::InvalidTarget);
        }
        if config.is_some() {
            self.debugger();
        }
        let staging = &mut *self.staging;
        if let Some(inspect) = &mut staging.inspect {
            let machine = self.system.machine();
            staging.collected.configure_cdl(
                &mut inspect.obs.collector,
                config,
                SALLY_MASK,
                |config, epoch| Cdl::with_backings(config, memory::coverage_spaces(machine), epoch),
            )?;
        }
        self.detach_idle_observer();
        Ok(())
    }

    pub(super) fn clear_coverage(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let staging = &mut *self.staging;
        let inspect = staging.inspect.as_mut().ok_or(DebugError::Unavailable)?;
        staging.collected.clear_cdl(&mut inspect.obs.collector)
    }

    pub(super) fn export_cart_source(&self, dialect: Dialect) -> Result<String, DebugError> {
        self.admit_debug()?;
        let cart = self
            .staging
            .identity
            .cartridge
            .ok_or(DebugError::RefusedBecause(
                "Cartridge source export requires a mounted XEGS cartridge.",
            ))?;
        let image = self
            .system
            .machine()
            .rom(CARTRIDGE)
            .ok_or(DebugError::Unavailable)?;
        let flags = self.cdl_read(memory::CART_ROM, 0, image.len())?;
        export_a8_source(cart.scheme, image, &flags, dialect).map_err(|_| DebugError::InvalidTarget)
    }
}
