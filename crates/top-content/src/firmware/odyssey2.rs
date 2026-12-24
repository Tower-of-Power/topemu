// SPDX-License-Identifier: MPL-2.0
//! ROM identities of the Odyssey² family (ADR-0048).
//!
//! A console holds two ROMs: 1,024 bytes inside the processor and 512 bytes
//! of characters inside the video chip. An image is taken by length and SHA-1
//! only, never by its name. The Brazilian Odyssey is assumed to have the
//! processor ROM of the Odyssey² (U-4180).
//!
//! The Voice, a module between the console and the cartridge, holds two more.
//! They are wanted only while the module is plugged in.

use super::{Known, Slot};

use top_core::odyssey2::Model;
pub use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, FIRMWARE_LEN, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1,
    VOICE_ROM_LEN, VOICE_ROM_SHA1,
};

/// The ROMs of The Voice.
pub const VOICE_SLOTS: [Slot; 2] = [Slot::VoiceInternal, Slot::VoiceSpeech];

const CATALOG: [Known; 5] = [
    Known {
        slot: Slot::Odyssey2Firmware,
        sha1: Model::Odyssey2.firmware().sha1(),
        revision: "Odyssey² / G7000",
        cd: None,
    },
    Known {
        slot: Slot::C52Firmware,
        sha1: Model::PhilipsC52.firmware().sha1(),
        revision: "C52",
        cd: None,
    },
    Known {
        slot: Slot::Odyssey2Characters,
        sha1: CHARACTER_ROM_SHA1,
        revision: "8244 / 8245",
        cd: None,
    },
    Known {
        slot: Slot::VoiceInternal,
        sha1: VOICE_INTERNAL_SHA1,
        revision: "The Voice",
        cd: None,
    },
    Known {
        slot: Slot::VoiceSpeech,
        sha1: VOICE_ROM_SHA1,
        revision: "The Voice",
        cd: None,
    },
];

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    CATALOG
        .into_iter()
        .find(|entry| entry.slot.size() == size && entry.sha1 == sha1)
}

/// The slot of the processor ROM that `model` needs.
#[must_use]
pub const fn firmware_slot(model: Model) -> Slot {
    match model {
        Model::PhilipsC52 => Slot::C52Firmware,
        Model::Odyssey2 | Model::VideopacG7000 | Model::OdysseyBrazil => Slot::Odyssey2Firmware,
    }
}

/// The SHA-1 a slot of this family accepts.
#[must_use]
pub fn sha1(slot: Slot) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|entry| entry.slot == slot)
        .map(|entry| entry.sha1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn a_rom_is_known_by_length_and_content() {
        for slot in [
            Slot::Odyssey2Firmware,
            Slot::C52Firmware,
            Slot::Odyssey2Characters,
            Slot::VoiceInternal,
            Slot::VoiceSpeech,
        ] {
            let sha1 = sha1(slot).unwrap();
            assert_eq!(identify(slot.size(), sha1).unwrap().slot, slot);
            assert!(identify(slot.size() + 1, sha1).is_none());
        }
        assert_eq!(firmware_slot(Model::PhilipsC52), Slot::C52Firmware);
        assert_eq!(firmware_slot(Model::OdysseyBrazil), Slot::Odyssey2Firmware);
    }

    #[test]
    fn an_unknown_image_is_refused_and_still_offered_to_the_32x() {
        let unknown = Dump::identify("any.bin".into(), &[0; FIRMWARE_LEN], &[]);
        assert!(unknown.validate_slot(Slot::Odyssey2Firmware).is_err());
        let folder = Folder {
            dumps: vec![unknown],
        };
        assert_eq!(folder.candidates(Slot::Odyssey2Firmware).count(), 0);
        assert!(folder.detected(Slot::C52Firmware).is_none());
        assert!(folder.detected(Slot::MarsSlave).is_some());
    }
}
