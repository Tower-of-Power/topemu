// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD adapter for #662. Butch is a ROM1 peripheral without a main
//! bus master. Publish FIFO/DSA and wire edges in `Device::sample`, then
//! route EINT0 to Jerry source 0. Keep generation fencing in phase 1.

use super::{bus::Beat, device::Device, firmware::Image};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBUT", [7, 0, 0, 0]);
pub(super) const DRIVE_CHUNK: ([u8; 4], [u8; 4]) = (*b"JDRV", [7, 1, 0, 0]);
pub(super) const NVM_CHUNK: ([u8; 4], [u8; 4]) = (*b"JNVM", [7, 2, 0, 0]);

pub(super) struct CdUnit {
    pub rom: Image,
}

impl Device for CdUnit {}

impl CdUnit {
    pub fn read_rom(&self, beat: Beat, base: u32) -> u64 {
        super::board::read_image(Some(&self.rom), beat, base)
    }
}
