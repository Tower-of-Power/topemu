// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` firmware identities (ADR-0053). The versions, regions and
//! digests are the console's own table. One slot for each sales region takes
//! every image that was made for it, and no other file.

use std::sync::LazyLock;

use top_core::psx::{
    ConsoleProfile, ConsoleRegion,
    firmware::{FIRMWARE, Firmware},
};

use super::catalogue::{Role, Set, Target};
use super::{Known, Slot};
use crate::neogeo::qualify::hex_lower;

/// Bytes of every image.
pub const LEN: u64 = 0x8_0000;

struct Entry {
    image: &'static Firmware,
    slot: Slot,
    sha1: String,
    revision: String,
}

static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    FIRMWARE
        .iter()
        .map(|image| Entry {
            image,
            slot: slot(image.region),
            sha1: hex_lower(&image.sha1),
            revision: format!("Version {}.{}", image.version.0, image.version.1),
        })
        .collect()
});

/// The slot of a sales region. Consoles sold in Asia carry the North American
/// images.
#[must_use]
pub const fn slot(region: ConsoleRegion) -> Slot {
    match region {
        ConsoleRegion::Japan => Slot::PsxJapan,
        ConsoleRegion::NorthAmerica | ConsoleRegion::Asia => Slot::PsxAmerica,
        ConsoleRegion::Europe => Slot::PsxEurope,
    }
}

/// The digests that a slot takes, the preferred image first. Empty for the slot
/// of another system.
#[must_use]
pub fn digests(slot: Slot) -> Vec<&'static str> {
    ranked(slot)
        .into_iter()
        .map(|entry| entry.sha1.as_str())
        .collect()
}

fn ranked(slot: Slot) -> Vec<&'static Entry> {
    let mut entries: Vec<_> = ENTRIES.iter().filter(|entry| entry.slot == slot).collect();
    entries.sort_by_key(|entry| rank(entry.image));
    entries
}

/// The console that shipped with an image: the first model the table names.
#[must_use]
pub fn profile(sha1: &str) -> Option<ConsoleProfile> {
    let entry = ENTRIES.iter().find(|entry| entry.sha1 == sha1)?;
    ConsoleProfile::for_model(*entry.image.models.first()?)
}

/// Place of an image among those of its region (`choice`): version 3.0, whose
/// consoles have every connector and the later graphics chip, then the newer
/// versions, then the older ones from the newest down.
const fn rank(image: &Firmware) -> u8 {
    let (major, minor) = image.version;
    let version = major * 10 + minor;
    if version >= 30 {
        version - 30
    } else {
        130 - version
    }
}

/// The place of a known image, for [`Folder::detected`](super::Folder::detected).
pub(super) fn known_rank(sha1: &str) -> Option<u8> {
    ENTRIES
        .iter()
        .find(|entry| entry.sha1 == sha1)
        .map(|entry| rank(entry.image))
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    if size != LEN {
        return None;
    }
    ENTRIES
        .iter()
        .find(|entry| entry.sha1 == sha1)
        .map(|entry| Known {
            slot: entry.slot,
            sha1: &entry.sha1,
            revision: &entry.revision,
            cd: None,
        })
}

/// Retail BIOS choices in settings order. Asia shares the American target.
#[must_use]
pub fn sets(region: ConsoleRegion) -> Vec<Set> {
    let slot = slot(region);
    let region = match region {
        ConsoleRegion::Japan => "japan",
        ConsoleRegion::NorthAmerica | ConsoleRegion::Asia => "north-america",
        ConsoleRegion::Europe => "europe",
    };
    let target = Target {
        machine: "psx",
        model: "retail",
        region,
    };
    ranked(slot)
        .into_iter()
        .map(|entry| {
            Set::stock(
                target,
                &entry.revision,
                vec![Role::required(slot, &entry.sha1)],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::firmware::{Dump, Folder};

    const SLOTS: [Slot; 3] = [Slot::PsxJapan, Slot::PsxAmerica, Slot::PsxEurope];

    #[test]
    fn every_image_has_one_slot_and_a_console() {
        let mut all = 0;
        for slot in SLOTS {
            assert_eq!(slot.size(), LEN);
            for sha1 in digests(slot) {
                assert_eq!(identify(LEN, sha1).unwrap().slot, slot);
                assert!(identify(LEN + 1, sha1).is_none());
                assert_eq!(super::slot(profile(sha1).unwrap().region), slot);
                all += 1;
            }
        }
        assert_eq!(all, FIRMWARE.len());
        assert!(digests(Slot::Tmss).is_empty());
        let unknown = Dump::identify("rom.bin".into(), &vec![0; 0x8_0000], &[]);
        for slot in SLOTS {
            assert!(unknown.validate_slot(slot).is_err());
        }
    }

    #[test]
    fn version_three_is_found_before_the_newer_and_the_older_ones() {
        let dump = |sha1: &str| Dump {
            path: PathBuf::from(sha1),
            size: LEN,
            sha1: sha1.into(),
            known: identify(LEN, sha1),
            pac: None,
        };
        for slot in SLOTS {
            let order = digests(slot);
            let first = identify(LEN, order[0]).unwrap();
            assert_eq!(first.revision, "Version 3.0");
            // Whatever is left in the folder, the next one in the order wins.
            for start in 0..order.len() {
                let mut dumps: Vec<_> = order[start..].iter().map(|sha1| dump(sha1)).collect();
                dumps.reverse();
                let folder = Folder { dumps };
                assert_eq!(folder.detected(slot).unwrap().sha1, order[start]);
            }
        }
    }
}
