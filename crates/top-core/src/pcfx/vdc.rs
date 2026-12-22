// SPDX-License-Identifier: MPL-2.0
//! `HuC6270` slots at ports 400–5FF and the A4/A8/B4/B8 apertures.
//! Instances A and B have IRQ sources 3 and 1 and independent dot deadlines.
//! #682 mounts the shared VDCs and feeds their lines into the video encoder.
//!
//! CORE1 has no attached chip in this slot.

use super::devices::Device;

pub(super) struct Vdc;

impl Device for Vdc {}

#[allow(
    clippy::unused_self,
    reason = "CORE1 mounts this device slot without chip state"
)]
impl Vdc {
    /// Update the line inputs after the encoder's stage, following this tick's dot.
    pub fn sync(&mut self, _horizontal: bool, _vertical: bool, _at: u64) {}
}
