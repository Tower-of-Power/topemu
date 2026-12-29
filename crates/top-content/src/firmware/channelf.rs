// SPDX-License-Identifier: MPL-2.0
//! Channel F firmware identities (ADR-0049). The digests are the console's
//! own table. The first slot takes either version of the first chip.

pub use top_core::channelf::KnownImage;
use top_core::channelf::{Chip, Firmware, KNOWN, Model};

use super::catalogue::{Role, Set, Target};
use super::{Dump, Folder, Known, Slot};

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

/// System II requires the later chip. For PAL both revisions remain
/// selectable (hardware research Q8).
pub fn accepted(model: Model, of: Slot) -> impl Iterator<Item = &'static KnownImage> {
    images(of).filter(move |image| {
        model != Model::SecondNtsc || of != SLOTS[0] || **image == Firmware::preferred(model)
    })
}

/// Pick the generation's preferred revision first, independent of file order.
#[must_use]
pub fn detected(folder: &Folder, model: Model, of: Slot) -> Option<&Dump> {
    folder
        .candidates(of)
        .filter(|dump| accepted(model, of).any(|image| image.sha1 == dump.sha1))
        .min_by_key(|dump| dump.sha1 != Firmware::preferred(model).sha1)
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

/// Complete pairs in the same preference order as the settings picker.
///
/// # Panics
/// If the built-in identity table omits the common second chip.
#[must_use]
pub fn sets(model: Model) -> Vec<Set> {
    let (board, region) = match model {
        Model::FirstNtsc => ("original", "ntsc"),
        Model::FirstPal => ("original", "pal"),
        Model::SecondNtsc => ("system2", "ntsc"),
        Model::SecondPal => ("system2", "pal"),
    };
    let target = Target {
        machine: "channelf",
        model: board,
        region,
    };
    let [first, second] = SLOTS;
    let mut revisions: Vec<_> = accepted(model, first).collect();
    revisions.sort_by_key(|image| **image != Firmware::preferred(model));
    let common = accepted(model, second).next().expect("the second chip");
    revisions
        .into_iter()
        .map(|image| {
            Set::stock(
                target,
                image.name,
                vec![
                    Role::required(first, image.sha1),
                    Role::required(second, common.sha1),
                ],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_ii_requires_the_later_pair_and_pal_accepts_both_revisions() {
        let names = |slot| {
            accepted(Model::SecondNtsc, slot)
                .map(|image| image.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(SLOTS[0]), ["SL90025"]);
        assert_eq!(names(SLOTS[1]), ["SL31254"]);
        for model in [Model::FirstNtsc, Model::FirstPal, Model::SecondPal] {
            assert_eq!(accepted(model, SLOTS[0]).count(), 2);
        }
        assert_eq!(Firmware::preferred(Model::FirstPal).name, "SL31253");
        assert_eq!(Firmware::preferred(Model::SecondPal).name, "SL90025");
    }

    #[test]
    fn automatic_selection_prefers_the_board_revision_in_either_file_order() {
        let mut folder = Folder {
            dumps: images(SLOTS[0])
                .map(|image| Dump {
                    path: image.name.into(),
                    size: 1024,
                    sha1: image.sha1.into(),
                    known: identify(1024, image.sha1),
                    pac: None,
                })
                .collect(),
        };
        for _ in 0..2 {
            for model in [
                Model::FirstNtsc,
                Model::SecondNtsc,
                Model::FirstPal,
                Model::SecondPal,
            ] {
                let found = detected(&folder, model, SLOTS[0]).unwrap();
                assert_eq!(found.revision(), Some(Firmware::preferred(model).name));
            }
            folder.dumps.reverse();
        }
        folder.dumps.truncate(1);
        assert!(detected(&folder, Model::SecondNtsc, SLOTS[0]).is_none());
        assert_eq!(
            detected(&folder, Model::SecondPal, SLOTS[0])
                .unwrap()
                .revision(),
            Some("SL31253")
        );
    }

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
