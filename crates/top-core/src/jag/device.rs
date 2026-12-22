// SPDX-License-Identifier: MPL-2.0
//! Hooks shared by the independent peripheral board adapters.

use top_time::Time;

use super::{
    SaveImage, SaveKind,
    bus::{Arbiter, Beat},
};

/// Edges staged before INT1 clear and enable writes are resolved.
#[derive(Default)]
pub(super) struct Signals {
    pub tom: u8,
    pub gpu: u8,
    /// Asserted by the GPU-side bootstrap completion source, once qualified.
    pub gpu_bootstrap_complete: bool,
    pub jerry: u8,
    /// External I²S levels published by the expansion before Jerry samples.
    pub jerry_serial: Option<top_jerry::SerialInput>,
}

/// Adapters consume canonical ASIC offsets at their effect edge. Dormant
/// adapters leave reads undriven unless the reset readback is specified.
pub(super) trait Device {
    /// Clear volatile state at phase 1. Retained media and saves stay fitted.
    fn reset(&mut self) {}
    /// #646 and the CD save device provide private working storage here.
    fn save_image(&self, _kind: SaveKind) -> Option<SaveImage<'_>> {
        None
    }
    fn seed_save(&mut self, _kind: SaveKind, _bytes: &[u8]) -> bool {
        false
    }

    fn host_cut(&mut self, _at: u64) {}

    fn mmio(&mut self, _beat: Beat, _write: bool, _at: u64) -> Option<u64> {
        None
    }
    /// Next exclusive field cut and number completed at the current cut.
    fn field_timing(&self, _cut: Time) -> Option<(Time, u64)> {
        None
    }

    fn deadline(&self) -> Option<u64> {
        None
    }
    fn sample(&mut self, _at: u64, _signals: &mut Signals) {}
    fn effects(&mut self, _at: u64, _signals: &mut Signals) {}
    fn post(&mut self, _at: u64, _bus: &mut Arbiter) {}
}
