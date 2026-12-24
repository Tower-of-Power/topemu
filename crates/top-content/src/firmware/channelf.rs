// SPDX-License-Identifier: MPL-2.0
//! Channel F firmware identities (ADR-0049). The digests are the console's
//! own table. The first slot takes either version of the first chip.

pub use top_core::channelf::KnownImage;
use top_core::channelf::{Chip, KNOWN};

use super::{Known, Slot};

/// The slots in the order of the chips' addresses.
pub const SLOTS: [Slot; 2] = [Slot::ChannelfFirst, Slot::ChannelfSecond];

const fn slot(chip: Chip) -> Slot {
    match chip {
        Chip::First => Slot::ChannelfFirst,
        Chip::Second => Slot::ChannelfSecond,
    }
}

/// The images a slot takes. None for the slot of another system.
pub fn images(of: Slot) -> impl Iterator<Item = &'static KnownImage> {
    KNOWN.iter().filter(move |known| slot(known.chip) == of)
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    let known = KNOWN.iter().find(|known| known.sha1 == sha1)?;
    let slot = slot(known.chip);
    (slot.size() == size).then_some(Known {
        slot,
        sha1: known.sha1,
        revision: known.name,
        cd: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn each_slot_takes_the_known_images_of_its_chip_only() {
        assert_eq!(SLOTS.map(|slot| images(slot).count()), [2, 1]);
        assert_eq!(images(Slot::Tmss).count(), 0);
        for slot in SLOTS {
            for image in images(slot) {
                let known = identify(1024, image.sha1).unwrap();
                assert_eq!((known.slot, known.revision), (slot, image.name));
                assert!(identify(1025, image.sha1).is_none());
            }
            let unknown = Dump::identify("rom.bin".into(), &[0; 1024], &[]);
            assert!(unknown.validate_slot(slot).is_err());
        }
    }

    /// The 32X Slave ROM has the same size. An unverified dump of it is still
    /// found, and never offered to this console.
    #[test]
    fn an_unknown_image_of_this_size_stays_with_the_slot_that_takes_one() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("unknown.bin"), [0; 1024]).unwrap();
        let folder = Folder::scan(dir.path()).unwrap();
        assert!(folder.detected(Slot::MarsSlave).is_some());
        for slot in SLOTS {
            assert!(folder.detected(slot).is_none());
            assert_eq!(folder.candidates(slot).count(), 0);
        }
    }
}
