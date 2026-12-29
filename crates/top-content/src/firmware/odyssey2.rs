// SPDX-License-Identifier: MPL-2.0
//! ROM identities of the Odyssey² family (ADR-0048).
//!
//! The board specifies the model's 8048 image and both character generators
//! in `top-odyssey2`'s `profile` module. This catalog binds those identities
//! to persistent host keys. Only length and SHA-1 select a slot.
//!
//! 1. The 8048 image at `$000–$3FF` is model-specific. Brazil provisionally
//!    shares the Odyssey² image (U-4180).
//! 2. All six models use the 8244/8245 table (U-4195). The two Plus boards
//!    also need the EF9341 reconstruction (single-source, MAME, U-4207).
//! 3. The Voice adds both module ROMs only when fitted. Cartridge speech
//!    belongs to the cartridge and never fills a module slot.

use super::catalogue::{Role, Set, Target};
use super::{Known, Slot};

use sha1::{Digest, Sha1};
pub use top_core::odyssey2::ef934x::CHARACTER_ROM_LEN as EF_CHARACTER_ROM_LEN;
pub use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, FIRMWARE_LEN, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1,
    VOICE_ROM_LEN, VOICE_ROM_SHA1,
};
use top_core::odyssey2::{ConsoleModel, FirmwareIdentity, Model, PlusModel, ef934x};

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
        match identify(size as u64, sha1)?.slot {
            Slot::G7400Firmware => Some(Self::Firmware(PlusModel::VideopacG7400)),
            Slot::JopacFirmware => Some(Self::Firmware(PlusModel::Jopac)),
            Slot::Odyssey2Characters => Some(Self::VideoCharacters),
            Slot::Ef9341Characters => Some(Self::EfCharacters),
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

const fn processor(identity: FirmwareIdentity) -> Known {
    let (slot, revision) = match identity {
        FirmwareIdentity::Standard => (Slot::Odyssey2Firmware, "Odyssey² / G7000"),
        FirmwareIdentity::C52 => (Slot::C52Firmware, "C52"),
        FirmwareIdentity::G7400 => (Slot::G7400Firmware, "Videopac+ G7400"),
        FirmwareIdentity::Jopac => (Slot::JopacFirmware, "Jopac JO7400"),
    };
    Known {
        slot,
        sha1: identity.sha1(),
        revision,
        cd: None,
    }
}

const CATALOG: [Known; 8] = [
    processor(FirmwareIdentity::Standard),
    processor(FirmwareIdentity::C52),
    processor(FirmwareIdentity::G7400),
    processor(FirmwareIdentity::Jopac),
    Known {
        slot: Slot::Odyssey2Characters,
        sha1: CHARACTER_ROM_SHA1,
        revision: "8244 / 8245",
        cd: None,
    },
    Known {
        slot: Slot::Ef9341Characters,
        sha1: ef934x::CHARACTER_ROM_SHA1,
        revision: "EF9341 (data-sheet reconstruction)",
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
    processor(model.firmware()).slot
}

/// Required images in power-on order, followed by The Voice when fitted.
pub fn slots(model: ConsoleModel, voice: bool) -> impl Iterator<Item = Slot> {
    let board = [processor(model.firmware()).slot, Slot::Odyssey2Characters];
    let ef = matches!(model, ConsoleModel::Plus(_)).then_some(Slot::Ef9341Characters);
    board
        .into_iter()
        .chain(ef)
        .chain(VOICE_SLOTS.into_iter().filter(move |_| voice))
}

/// The SHA-1 a slot of this family accepts.
#[must_use]
pub fn sha1(slot: Slot) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|entry| entry.slot == slot)
        .map(|entry| entry.sha1)
}

/// The fitted module changes the board and requires both of its ROMs.
///
/// # Panics
/// If the built-in identity table omits a required board ROM.
#[must_use]
pub fn set(model: Model, voice: bool) -> Set {
    let (base, fitted, region) = match model {
        Model::Odyssey2 => ("magnavox", "magnavox-voice", "north-america"),
        Model::VideopacG7000 => ("g7000", "g7000-voice", "europe"),
        Model::PhilipsC52 => ("c52", "c52-voice", "france"),
        Model::OdysseyBrazil => ("brazil", "brazil-voice", "brazil"),
    };
    let target = Target {
        machine: "odyssey2",
        model: if voice { fitted } else { base },
        region,
    };
    let roles = slots(ConsoleModel::Base(model), voice)
        .map(|slot| {
            let mut role = Role::required(slot, sha1(slot).expect("board ROM"));
            if slot == firmware_slot(model) {
                role.processor = Some("8048");
            }
            role
        })
        .collect();
    Set::stock(target, "stock", roles)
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
    fn each_console_requires_its_own_board_roms_before_optional_speech() {
        use ConsoleModel::{Base, Plus};

        for (model, cpu) in [
            (Base(Model::Odyssey2), Slot::Odyssey2Firmware),
            (Base(Model::VideopacG7000), Slot::Odyssey2Firmware),
            (Base(Model::OdysseyBrazil), Slot::Odyssey2Firmware),
            (Base(Model::PhilipsC52), Slot::C52Firmware),
            (Plus(PlusModel::VideopacG7400), Slot::G7400Firmware),
            (Plus(PlusModel::Jopac), Slot::JopacFirmware),
        ] {
            assert_eq!(sha1(cpu), Some(model.firmware().sha1()));
            let mut expected = vec![cpu, Slot::Odyssey2Characters];
            match model {
                Base(base) => assert_eq!(firmware_slot(base), cpu),
                Plus(_) => expected.push(Slot::Ef9341Characters),
            }
            assert_eq!(slots(model, false).collect::<Vec<_>>(), expected);
            expected.extend([Slot::VoiceInternal, Slot::VoiceSpeech]);
            assert_eq!(slots(model, true).collect::<Vec<_>>(), expected);
        }
    }

    // Hashes of the owner's uncompressed images. The EF9341 table is
    // single-source (MAME), still awaiting a silicon comparison (U-4207).
    #[test]
    fn each_image_is_detected_only_in_its_own_slot() {
        let images = [
            (
                Slot::Odyssey2Firmware,
                1024,
                "b2e1955d957a475de2411770452eff4ea19f4cee",
            ),
            (
                Slot::C52Firmware,
                1024,
                "a6120aed50831c9c0d95dbdf707820f601d9452e",
            ),
            (
                Slot::G7400Firmware,
                1024,
                "5130243429b40b01a14e1304d0394b8459a6fbae",
            ),
            (
                Slot::JopacFirmware,
                1024,
                "54b8d2c1317628de51a85fc1c424423a986775e4",
            ),
            (
                Slot::Odyssey2Characters,
                512,
                "415382715455b47b69401b3d60bd8f0036dd7fef",
            ),
            (
                Slot::Ef9341Characters,
                2560,
                "f8e3892234da6626eb4302e171179ada5a51fca8",
            ),
            (
                Slot::VoiceInternal,
                2048,
                "49f5326ad45392dc96c89d1d4e089a20bd21e609",
            ),
            (
                Slot::VoiceSpeech,
                16_384,
                "0f31f46bc02e9272885779a6dd7102c78b18895b",
            ),
        ];
        let mut folder = Folder::default();
        for (slot, size, hash) in images {
            assert!(Slot::ALL.contains(&slot) && slot.is_odyssey2());
            assert_eq!(slot.size(), size);
            assert_eq!(sha1(slot), Some(hash));
            assert!(identify(size - 1, hash).is_none());
            assert!(identify(size + 1, hash).is_none());
            folder.dumps.push(Dump {
                path: slot.key().into(),
                size,
                sha1: hash.into(),
                known: identify(size, hash),
                pac: None,
            });
        }
        for (slot, _, hash) in images {
            assert_eq!(folder.candidates(slot).count(), 1);
            let dump = folder.detected(slot).unwrap();
            assert_eq!(dump.sha1, hash);
            for (other, _, _) in images {
                assert_eq!(dump.validate_slot(other).is_ok(), slot == other);
            }
            if slot.size() == 1024 {
                for other in [Slot::MarsSlave, Slot::ChannelfFirst, Slot::ChannelfSecond] {
                    assert!(dump.validate_slot(other).is_err());
                }
            }
        }
        assert!(folder.detected(Slot::MarsSlave).is_none());
        assert_eq!(sha1(Slot::MarsSlave), None);
        // The alternate O2Hawk table is not the selected image (U-4195).
        assert_eq!(
            identify(512, "16d88d15fda6bbca8fea8f407d0fba234b3bbc1d"),
            None
        );
    }

    #[test]
    fn unverified_files_are_reported_on_selection_and_never_auto_detected() {
        let dir = tempfile::tempdir().unwrap();
        for Known { slot, .. } in CATALOG {
            let path = dir.path().join(slot.key());
            let bytes = vec![0xa5; usize::try_from(slot.size()).unwrap()];
            std::fs::write(&path, &bytes).unwrap();
            let error = slot.inspect(&path).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            let text = error.to_string();
            assert!(text.contains(slot.key()));
            assert!(text.contains(&format!("{:x}", Sha1::digest(&bytes))));
        }
        let folder = Folder::scan(dir.path()).unwrap();
        for Known { slot, .. } in CATALOG {
            assert_eq!(folder.candidates(slot).count(), 0);
            assert!(folder.detected(slot).is_none());
        }
    }

    #[test]
    fn an_unknown_image_is_refused_and_still_offered_to_the_32x() {
        let unknown = Dump::identify("any.bin".into(), &[0; FIRMWARE_LEN], &[]);
        let folder = Folder {
            dumps: vec![unknown],
        };
        let candidate = folder.detected(Slot::MarsSlave).unwrap();
        for slot in [
            Slot::Odyssey2Firmware,
            Slot::C52Firmware,
            Slot::G7400Firmware,
            Slot::JopacFirmware,
            Slot::ChannelfFirst,
            Slot::ChannelfSecond,
        ] {
            assert!(candidate.validate_slot(slot).is_err());
            assert_eq!(folder.candidates(slot).count(), 0);
            assert!(folder.detected(slot).is_none());
        }
    }
}
