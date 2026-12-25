// SPDX-License-Identifier: MPL-2.0
//! Game.com firmware identities (ADR-0052). The lengths and digests are the
//! console's own table; a slot takes only the image it names.

use top_core::gamecom::{FIRMWARE, Firmware};

use super::{Known, Slot};

/// Bytes of the ROM inside the processor.
pub const INTERNAL_LEN: u64 = FIRMWARE[0].len as u64;
/// Bytes of the system ROM.
pub const SYSTEM_LEN: u64 = FIRMWARE[1].len as u64;

/// Both slots with the image each one takes. The console needs the two.
pub const IMAGES: [(Slot, Firmware); 2] = [
    (Slot::GamecomInternal, FIRMWARE[0]),
    (Slot::GamecomSystem, FIRMWARE[1]),
];

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    IMAGES
        .into_iter()
        .find(|(_, image)| image.len as u64 == size && image.sha1 == sha1)
        .map(|(slot, image)| Known {
            slot,
            sha1: image.sha1,
            revision: "Stock",
            cd: None,
        })
}

#[cfg(test)]
mod tests {
    use top_core::gamecom::FirmwareRole;

    use super::*;
    use crate::firmware::Dump;

    #[test]
    fn each_slot_takes_its_own_image_only() {
        assert_eq!(IMAGES[0].1.role, FirmwareRole::Internal);
        assert_eq!(IMAGES[1].1.role, FirmwareRole::External);
        for (slot, image) in IMAGES {
            assert_eq!(slot.size(), image.len as u64);
            assert_eq!(identify(slot.size(), image.sha1).unwrap().slot, slot);
            assert!(identify(slot.size() + 1, image.sha1).is_none());
            let unknown = Dump::identify("rom.bin".into(), &vec![0; image.len], &[]);
            assert!(unknown.validate_slot(slot).is_err());
        }
    }
}
