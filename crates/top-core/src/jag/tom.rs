// SPDX-License-Identifier: MPL-2.0
//! Tom board adapter for #600. Sample raster/PIT in `Device::sample`. Route
//! video and timer IRQs through `Signals::tom`, bits 0 and 3. Raster consumes
//! the local video port and has no separate main-bus master.
use top_state::Pod;

use super::{bus::Beat, device::Device};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JTOM", [3, 0, 0, 0]);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Tom {
    #[id(1)]
    pending: u8,
    #[id(2)]
    enabled: u8,
    #[id(3)]
    pub video_setup_seen: bool,
}

impl Device for Tom {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn mmio(&mut self, beat: Beat, write: bool, _: u64) -> Option<u64> {
        if write && beat.addr & !1 == 0xf0_0028 {
            self.video_setup_seen = true;
        }
        None
    }
}

impl Tom {
    pub fn status(self) -> u16 {
        u16::from(self.pending)
    }

    pub fn settle(&mut self, raised: u8, write: Option<(u16, u16)>) -> bool {
        let old_enabled = self.enabled;
        self.pending |= raised;
        if let Some((data, mask)) = write {
            if mask & 0x00ff != 0 {
                self.enabled = data.to_le_bytes()[0] & 31;
            }
            self.pending &= !(data.to_be_bytes()[0] & 31);
        }
        (raised & old_enabled | !old_enabled & self.enabled) & self.pending & self.enabled != 0
    }

    pub fn valid(self) -> bool {
        self.pending & !31 == 0 && self.enabled & !31 == 0
    }
}
