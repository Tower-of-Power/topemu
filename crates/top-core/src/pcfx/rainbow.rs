// SPDX-License-Identifier: MPL-2.0
//! `HuC6271` Rainbow slot at write-only ports 200–2FF, with no board IRQ.
//! #696 mounts the decoder here. The board supplies KRAM words at the
//! raster/block stage. See [board](super::board).
//!
//! CORE1 has no attached chip in this slot.

use super::devices::Device;

pub(super) struct Rainbow;

impl Device for Rainbow {}

#[allow(
    clippy::unused_self,
    reason = "CORE1 mounts this device slot without chip state"
)]
impl Rainbow {
    /// Advance the decoder's raster steps with access to the board-owned KING slot.
    pub fn latch_line(&mut self, _king: &super::king::King, _raster: u16, _at: u64) {}
}
