// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx stock boot ROM identities (ADR-0027 §9.1).
//!
//! Both dumps require an exact length and SHA-1 match. The inventory stores
//! hashes only and identifies dumps independently of their filenames.

use super::{Known, Slot};

pub use top_cart::lynx::{BOOT_ROM_LEN, BOOT_ROM_SHA1};

const CATALOG: [Known; 2] = [
    Known {
        slot: Slot::LynxBoot,
        sha1: BOOT_ROM_SHA1[0],
        revision: "Stock",
        cd: None,
    },
    Known {
        slot: Slot::LynxBoot,
        sha1: BOOT_ROM_SHA1[1],
        revision: "Stock (alternate dump)",
        cd: None,
    },
];

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    if size != BOOT_ROM_LEN {
        return None;
    }
    CATALOG.into_iter().find(|entry| entry.sha1 == sha1)
}

/// Resolve and load stock Lynx firmware through the inventory's Lynx slot.
///
/// # Errors
/// Reports missing, unreadable, wrong-sized, or unknown firmware.
pub fn boot_rom(
    folder: &super::Folder,
    override_path: Option<&std::path::Path>,
) -> std::io::Result<top_core::lynx::LynxBoot> {
    let path = folder
        .resolve(Slot::LynxBoot, override_path, None)
        .ok_or_else(|| std::io::Error::other(top_core::lynx::LynxError::MissingBoot))?;
    let bytes = Slot::LynxBoot.read(&path)?;
    top_core::lynx::LynxBoot::from_slot(Some(&bytes)).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn lynx_firmware_slot_sha1_and_missing_refusal() {
        assert_eq!(Slot::LynxBoot.key(), "lynx-boot");
        assert_eq!(Slot::LynxBoot.size(), 512);
        for sha1 in BOOT_ROM_SHA1 {
            let verified = identify(512, sha1).unwrap();
            assert_eq!(verified.slot, Slot::LynxBoot);
            assert!(identify(511, sha1).is_none());
            assert!(identify(513, sha1).is_none());
        }
        let folder = Folder::default();
        assert!(folder.resolve(Slot::LynxBoot, None, None).is_none());
        let unknown = Dump::identify("lynxboot.img".into(), &[0; 512], &[]);
        assert!(unknown.validate_slot(Slot::LynxBoot).is_err());
        let folder = Folder {
            dumps: vec![unknown],
        };
        assert!(folder.detected(Slot::LynxBoot).is_none());
        assert_eq!(folder.candidates(Slot::LynxBoot).count(), 0);
    }
}
