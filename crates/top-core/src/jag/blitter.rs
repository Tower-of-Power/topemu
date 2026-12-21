// SPDX-License-Identifier: MPL-2.0
//! Blitter adapter for #619. Post resumable BLITTER requests, with live
//! BUSHI at arbitration. Finish due local slots in `Device::effects` before
//! the external MMIO effect. Completion feeds GPU IRQ4.
use super::{bus::Beat, device::Device, machine::BLITTER};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBLT", [3, 3, 0, 0]);

#[derive(Default)]
pub(super) struct Blitter;

impl Device for Blitter {
    fn mmio(&mut self, beat: Beat, write: bool, _: u64) -> Option<u64> {
        (!write && beat.addr & !1 == 0xf0_223a).then(|| beat.select_word(1))
    }
}

impl Blitter {
    pub const MASTER: u8 = BLITTER;
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn bushi(&self) -> bool {
        false
    }
}
