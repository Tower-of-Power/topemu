// SPDX-License-Identifier: MPL-2.0
//! Cartridge/select adapter for #646. ROM1 uses a profile-relative offset.
//! GPIO0/1 route the Microwire pins here. There is no separate IRQ or
//! master. Install the EEPROM busy deadline on the shared device hook.

use super::{bus::Beat, device::Device, firmware::Image};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JCRT", [6, 0, 0, 0]);

pub(super) struct Cart {
    pub image: Option<Image>,
}

impl Device for Cart {}

impl Cart {
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn data_out(&self) -> bool {
        true
    }

    pub fn read(&self, beat: Beat, base: u32) -> u64 {
        super::board::read_image(self.image.as_ref(), beat, base)
    }
}
