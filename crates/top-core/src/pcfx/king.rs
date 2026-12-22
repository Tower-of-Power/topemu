// SPDX-License-Identifier: MPL-2.0
//! `HuC6272` KING slot at ports 600–6FF and AC/BC data apertures.
//! IRQ source 2. #687 mounts registers and KRAM here, then #703 and #712
//! attach the SCSI target and its transfer stages. See [board](super::board).
//!
//! CORE1 has no attached chip in this slot.

use super::devices::Device;

pub(super) struct King;

impl Device for King {}

#[allow(
    clippy::unused_self,
    reason = "CORE1 mounts this device slot without chip state"
)]
impl King {
    /// Evaluate the raster comparator at the board's raster step.
    pub fn raster(&mut self, _raster: u16, _at: u64) {}

    /// Evaluate the line microprogram on clock 0.
    pub fn latch_line(&mut self, _raster: u16, _at: u64) {}

    /// Transport due bytes after the drive has supplied its current bus inputs.
    pub fn service_transport(&mut self, _drive: &mut super::cd::Drive, at: u64) {
        self.service(at);
    }
}
