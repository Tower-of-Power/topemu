// SPDX-License-Identifier: MPL-2.0
//! The stock Sega consoles use two groups of 512 KiB boot ROMs.
//! Use the board's verified list (Saturn plan D11 and D12). The newest
//! verified revision in each group wins when several images are present.
//!
//! # References
//!
//! 1. `docs/research/saturn/README.md:421-434` (R-02, measured lengths
//!    and digests).
//! 2. `crates/top-saturn/src/lib.rs:46-50,71-73` (board rule 7, single
//!    source for the area jumpers of Sega consoles).

use top_core::saturn::{BOOT_ROMS, BootRom, FirmwareGroup};

use super::{Known, Slot};

pub const LEN: u64 = 512 * 1024;

/// Verified alternatives for one slot, preferred revision first.
pub fn images(slot: Slot) -> impl Iterator<Item = BootRom> {
    BOOT_ROMS.into_iter().rev().filter(move |image| {
        matches!(
            (slot, image.group),
            (Slot::SaturnJapan, FirmwareGroup::Japan)
                | (Slot::SaturnOverseas, FirmwareGroup::Overseas)
        )
    })
}

pub(super) fn rank(slot: Slot, sha1: &str) -> Option<u8> {
    let index = images(slot).position(|image| image.sha1 == sha1)?;
    u8::try_from(index).ok()
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    if size != LEN {
        return None;
    }
    [Slot::SaturnJapan, Slot::SaturnOverseas]
        .into_iter()
        .find_map(|slot| {
            let image = images(slot).find(|image| image.sha1 == sha1)?;
            Some(Known {
                slot,
                sha1: image.sha1,
                revision: image.version,
                cd: None,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn only_a_known_image_of_the_chosen_region_works() {
        let mut folder = Folder::default();
        folder
            .dumps
            .push(Dump::identify("unknown".into(), &vec![0; 512 * 1024], &[]));
        for (slot, other, version) in [
            (Slot::SaturnJapan, Slot::SaturnOverseas, "1.01"),
            (Slot::SaturnOverseas, Slot::SaturnJapan, "1.01a"),
        ] {
            assert!(folder.detected(slot).is_none());
            assert!(folder.dumps[0].validate_slot(slot).is_err());
            for image in images(slot).collect::<Vec<_>>().into_iter().rev() {
                assert!(identify(LEN - 1, image.sha1).is_none());
                let dump = Dump {
                    path: image.version.into(),
                    size: LEN,
                    sha1: image.sha1.into(),
                    known: identify(LEN, image.sha1),
                    pac: None,
                };
                dump.validate_slot(slot).unwrap();
                assert!(dump.validate_slot(other).is_err());
                folder.dumps.push(dump);
            }
            assert_eq!(
                folder.detected(slot).unwrap().known.unwrap().revision,
                version
            );
        }
    }
}
