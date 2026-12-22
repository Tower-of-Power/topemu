// SPDX-License-Identifier: MPL-2.0
//! Tier-1 cartridge RAM decodes from S-A78-CART note 3. Physical chip
//! capacity and the number of reachable bytes can differ.

use super::BusMaster;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RamDecode {
    Full,
    HighHalf,
    MirrorA8,
    MirrorA8Low4K,
}

impl RamDecode {
    /// Number of guest-visible storage bytes, excluding mirrors.
    #[must_use]
    pub const fn visible_len(self) -> usize {
        match self {
            Self::Full => 0x4000,
            Self::HighHalf | Self::MirrorA8 => 0x2000,
            Self::MirrorA8Low4K => 0x800,
        }
    }

    /// Translate the cart address to a physical offset.
    #[must_use]
    pub fn offset(self, _master: BusMaster, address: u16) -> Option<usize> {
        if !(0x4000..0x8000).contains(&address) {
            return None;
        }
        let offset = usize::from(address - 0x4000);
        match self {
            Self::Full => Some(offset),
            Self::HighHalf => offset.checked_sub(0x2000),
            Self::MirrorA8Low4K if offset >= 0x1000 => None,
            Self::MirrorA8 | Self::MirrorA8Low4K => {
                Some((offset & 0xff) | ((offset & !0x1ff) >> 1))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BusMaster::Sally, RamDecode};

    #[test]
    fn ram_select_and_a8_mirrors() {
        assert_eq!(RamDecode::Full.offset(Sally, 0x7fff), Some(0x3fff));
        assert_eq!(RamDecode::HighHalf.offset(Sally, 0x5fff), None);
        assert_eq!(RamDecode::HighHalf.offset(Sally, 0x6000), Some(0));
        assert_eq!(RamDecode::MirrorA8.offset(Sally, 0x42ff), Some(0x1ff));
        assert_eq!(RamDecode::MirrorA8.offset(Sally, 0x43ff), Some(0x1ff));
        assert_eq!(RamDecode::MirrorA8.offset(Sally, 0x7fff), Some(0x1fff));
        assert_eq!(RamDecode::MirrorA8Low4K.offset(Sally, 0x4fff), Some(0x7ff));
        assert_eq!(RamDecode::MirrorA8Low4K.offset(Sally, 0x5000), None);
    }
}
