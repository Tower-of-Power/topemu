// SPDX-License-Identifier: MPL-2.0
//! ROM identities of the Odyssey² family (ADR-0048).
//!
//! A base console holds two ROMs: 1,024 bytes inside the processor and 512 bytes
//! of characters inside the video chip. An image is taken by length and SHA-1
//! only, never by its name. The Brazilian Odyssey is assumed to have the
//! processor ROM of the Odyssey² (U-4180).
//!
//! The Voice, a module between the console and the cartridge, holds two more.
//! They are wanted only while the module is plugged in.

use super::{Known, Slot};

use sha1::{Digest, Sha1};
pub use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, FIRMWARE_LEN, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1,
    VOICE_ROM_LEN, VOICE_ROM_SHA1,
};
use top_core::odyssey2::{Model, PlusModel, ef934x};

/// Required ROMs for a Videopac+ launch. The two character generators
/// are common to both boards. The EF digest is provisional (U-4207).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlusRom {
    Firmware(PlusModel),
    VideoCharacters,
    EfCharacters,
}

impl PlusRom {
    /// Identify an image from its length and SHA-1, independent of file name.
    #[must_use]
    pub fn identify(size: usize, sha1: &str) -> Option<Self> {
        match size {
            FIRMWARE_LEN => [PlusModel::VideopacG7400, PlusModel::Jopac]
                .into_iter()
                .find(|model| model.firmware().sha1() == sha1)
                .map(Self::Firmware),
            CHARACTER_ROM_LEN if sha1 == CHARACTER_ROM_SHA1 => Some(Self::VideoCharacters),
            ef934x::CHARACTER_ROM_LEN if sha1 == ef934x::CHARACTER_ROM_SHA1 => {
                Some(Self::EfCharacters)
            }
            _ => None,
        }
    }

    /// Check a supplied image against this board's required identity.
    #[must_use]
    pub fn accepts(self, image: &[u8]) -> bool {
        Self::identify(image.len(), &format!("{:x}", Sha1::digest(image))) == Some(self)
    }
}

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
    fn videopac_plus_requires_the_selected_firmware_and_both_character_roms() {
        for (len, hash, rom) in [
            (
                1024,
                "5130243429b40b01a14e1304d0394b8459a6fbae",
                PlusRom::Firmware(PlusModel::VideopacG7400),
            ),
            (
                1024,
                "54b8d2c1317628de51a85fc1c424423a986775e4",
                PlusRom::Firmware(PlusModel::Jopac),
            ),
            (512, CHARACTER_ROM_SHA1, PlusRom::VideoCharacters),
            (2560, ef934x::CHARACTER_ROM_SHA1, PlusRom::EfCharacters),
        ] {
            assert_eq!(PlusRom::identify(len, hash), Some(rom));
            assert_eq!(PlusRom::identify(len - 1, hash), None);
            assert!(!rom.accepts(&vec![0; len]));
        }
        assert_eq!(
            PlusRom::identify(1024, Model::Odyssey2.firmware().sha1()),
            None
        );
    }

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
