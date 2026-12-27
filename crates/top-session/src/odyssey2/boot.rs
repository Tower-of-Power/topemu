// SPDX-License-Identifier: MPL-2.0
//! What a console needs before it can be switched on.
//!
//! ## Videopac+ ROM map
//!
//! 1. The 8048 executes its own model's 1,024-byte mask ROM at $000–$3FF.
//!    Both PAL boards also need the 8245's 512-byte character generator and
//!    the EF9341's 2,560-byte generator. Neither font is CPU program data.
//!    A power cycle reuses all three images and the cartridge wiring. \[1–3\]
//! 2. Length and SHA-1 identify each socket. The owner's images match
//!    the reference (see `top-odyssey2`'s profile). The EF image was
//!    reconstructed from a data sheet. Confirmation of the two generators
//!    on silicon remains open in U-4195 and U-4207.
//!
//! ## References
//!
//! MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!
//! 1. `src/mame/philips/odyssey2.cpp:827-881,924-932` (boards, mask ROMs).
//! 2. `src/devices/video/i8244.cpp:105-109` (8244/8245 characters).
//! 3. `src/devices/video/ef9340_1.cpp:47-50` (EF character generator).

use alloc::boxed::Box;
use core::fmt::{self, Display, Formatter};
use core::num::NonZeroU64;

use sha1::{Digest, Sha1};
use top_core::System;
use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, Cartridge, CartridgePort, CharacterRom, FIRMWARE_LEN,
    Firmware, Model, Odyssey2, PlusModel, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1, VOICE_ROM_LEN,
    VOICE_ROM_SHA1, VoiceModule, ef934x,
};

/// Everything a power cycle starts from.
#[derive(Clone)]
pub struct Odyssey2Boot {
    pub model: Model,
    /// Mask ROM of the processor.
    pub firmware: Box<Firmware>,
    /// Character ROM inside the video chip.
    pub characters: CharacterRom,
    /// The Voice, plugged in between the console and the cartridge.
    pub voice: Option<VoiceModule>,
    pub cartridge: Option<Cartridge>,
}

/// A G7400 or Jopac always has both character generators.
#[derive(Clone)]
pub struct VideopacPlusBoot {
    pub model: PlusModel,
    pub firmware: Box<Firmware>,
    pub characters: CharacterRom,
    pub ef_characters: Box<ef934x::CharacterRom>,
    pub port: CartridgePort,
}

/// Keep the launch intact for the power switch, including cartridge pin B.
pub(super) enum Boot {
    Base(Odyssey2Boot),
    Plus(VideopacPlusBoot),
}

impl Boot {
    pub(super) fn power_on(
        &self,
        instance: NonZeroU64,
    ) -> Result<System<Odyssey2>, top_state::StateError> {
        match self {
            Self::Base(boot) => Odyssey2::power_on(
                boot.model,
                boot.firmware.clone(),
                boot.characters,
                CartridgePort {
                    voice: boot.voice.clone(),
                    cartridge: boot.cartridge.clone(),
                },
                instance,
            ),
            Self::Plus(boot) => Odyssey2::power_on_plus(
                boot.model,
                boot.firmware.clone(),
                boot.characters,
                *boot.ef_characters,
                boot.port.clone(),
                instance,
            ),
        }
    }
}

/// The ROM contents a console and The Voice are built with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Odyssey2Rom {
    Firmware,
    /// The 8244/8245 or EF9341 generator, distinguished by length and digest.
    Characters,
    /// Inside the speech processor of The Voice.
    VoiceInternal,
    /// Serial speech ROM of The Voice.
    VoiceSpeech,
}

/// A ROM that is missing or is not the one the model or The Voice needs. It
/// names the ROM by its content, never by a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Odyssey2RomError {
    pub rom: Odyssey2Rom,
    /// SHA-1 of the dump that is needed.
    pub sha1: &'static str,
    /// Its length in bytes.
    pub len: usize,
    /// Length and SHA-1 of what was given instead.
    pub found: Option<(usize, [u8; 20])>,
}

impl Display for Odyssey2RomError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let (part, rom) = match self.rom {
            Odyssey2Rom::Firmware => ("the console", "firmware"),
            Odyssey2Rom::Characters if self.len == ef934x::CHARACTER_ROM_LEN => {
                ("the EF9341", "character ROM")
            }
            Odyssey2Rom::Characters => ("the console", "character ROM"),
            Odyssey2Rom::VoiceInternal => ("The Voice", "speech processor ROM"),
            Odyssey2Rom::VoiceSpeech => ("The Voice", "speech ROM"),
        };
        let Self { sha1, len, .. } = self;
        write!(f, "{part} needs the {rom} of {len} bytes, SHA-1 {sha1}")?;
        if let Some((len, sha1)) = self.found {
            write!(f, "; the file given has {len} bytes, SHA-1 ")?;
            for byte in sha1 {
                write!(f, "{byte:02x}")?;
            }
        }
        Ok(())
    }
}

impl core::error::Error for Odyssey2RomError {}

impl Odyssey2Boot {
    /// A console with its original ROMs.
    ///
    /// # Errors
    /// Refuses a missing dump, and one other than the model needs.
    pub fn original(
        model: Model,
        firmware: Option<&[u8]>,
        characters: Option<&[u8]>,
        cartridge: Option<Cartridge>,
    ) -> Result<Self, Odyssey2RomError> {
        let firmware =
            identified::<FIRMWARE_LEN>(Odyssey2Rom::Firmware, model.firmware().sha1(), firmware)?;
        Ok(Self {
            model,
            firmware: Box::new(firmware),
            characters: video_characters(characters)?,
            voice: None,
            cartridge,
        })
    }

    /// The same console with The Voice in its slot.
    ///
    /// # Errors
    /// Refuses a missing dump, and one other than the module needs.
    pub fn with_voice(
        self,
        internal: Option<&[u8]>,
        speech: Option<&[u8]>,
    ) -> Result<Self, Odyssey2RomError> {
        let internal = identified::<VOICE_INTERNAL_LEN>(
            Odyssey2Rom::VoiceInternal,
            VOICE_INTERNAL_SHA1,
            internal,
        )?;
        let rom = identified::<VOICE_ROM_LEN>(Odyssey2Rom::VoiceSpeech, VOICE_ROM_SHA1, speech)?;
        Ok(Self {
            voice: Some(VoiceModule {
                internal: Box::new(internal),
                rom: Box::new(rom),
            }),
            ..self
        })
    }
}

impl VideopacPlusBoot {
    /// Check the three board ROMs before attaching the supplied cartridge port.
    ///
    /// # Errors
    /// Reports the first missing or foreign image in processor, 8245, EF9341 order.
    pub fn original(
        model: PlusModel,
        firmware: Option<&[u8]>,
        characters: Option<&[u8]>,
        ef_characters: Option<&[u8]>,
        port: impl Into<CartridgePort>,
    ) -> Result<Self, Odyssey2RomError> {
        let firmware =
            identified::<FIRMWARE_LEN>(Odyssey2Rom::Firmware, model.firmware().sha1(), firmware)?;
        Ok(Self {
            model,
            firmware: Box::new(firmware),
            characters: video_characters(characters)?,
            ef_characters: Box::new(ef_generator(ef_characters)?),
            port: port.into(),
        })
    }
}

fn video_characters(dump: Option<&[u8]>) -> Result<CharacterRom, Odyssey2RomError> {
    identified::<CHARACTER_ROM_LEN>(Odyssey2Rom::Characters, CHARACTER_ROM_SHA1, dump)
        .map(CharacterRom)
}

fn ef_generator(dump: Option<&[u8]>) -> Result<ef934x::CharacterRom, Odyssey2RomError> {
    identified::<{ ef934x::CHARACTER_ROM_LEN }>(
        Odyssey2Rom::Characters,
        ef934x::CHARACTER_ROM_SHA1,
        dump,
    )
    .map(ef934x::CharacterRom)
}

/// The contents of `dump` if they are the ones wanted.
pub(super) fn identified<const LEN: usize>(
    rom: Odyssey2Rom,
    sha1: &'static str,
    dump: Option<&[u8]>,
) -> Result<[u8; LEN], Odyssey2RomError> {
    let mut error = Odyssey2RomError {
        rom,
        sha1,
        len: LEN,
        found: None,
    };
    let Some(dump) = dump else {
        return Err(error);
    };
    let digest: [u8; 20] = Sha1::digest(dump).into();
    let same = sha1.len() == 40
        && digest
            .iter()
            .zip(sha1.as_bytes().chunks(2))
            .all(|(&byte, pair)| {
                core::str::from_utf8(pair)
                    .is_ok_and(|pair| u8::from_str_radix(pair, 16) == Ok(byte))
            });
    match <[u8; LEN]>::try_from(dump) {
        Ok(contents) if same => Ok(contents),
        _ => {
            error.found = Some((dump.len(), digest));
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;

    #[test]
    fn videopac_plus_requires_the_selected_processor_rom() {
        for (model, expected) in [
            (
                PlusModel::VideopacG7400,
                "5130243429b40b01a14e1304d0394b8459a6fbae",
            ),
            (PlusModel::Jopac, "54b8d2c1317628de51a85fc1c424423a986775e4"),
        ] {
            for image in [None, Some(&[0; 1024][..]), Some(&[0; 512][..])] {
                let error = VideopacPlusBoot::original(model, image, None, None, None)
                    .err()
                    .unwrap();
                assert_eq!(error.rom, Odyssey2Rom::Firmware);
                assert_eq!((error.len, error.sha1), (1024, expected));
                assert_eq!(error.found.map(|(len, _)| len), image.map(<[u8]>::len));
            }
        }
    }

    #[test]
    fn videopac_plus_names_the_missing_or_foreign_generator() {
        for image in [None, Some(&[0; 512][..]), Some(&[0; 2560][..])] {
            let video = video_characters(image).unwrap_err();
            let ef = ef_generator(image).unwrap_err();
            assert_eq!(video.rom, Odyssey2Rom::Characters);
            assert_eq!((video.len, video.sha1), (512, CHARACTER_ROM_SHA1));
            assert_eq!(ef.rom, Odyssey2Rom::Characters);
            assert_eq!(ef.len, 2560);
            assert_eq!(ef.sha1, "f8e3892234da6626eb4302e171179ada5a51fca8");
            assert!(ef.to_string().contains("EF9341"));
            assert_eq!(video.found, ef.found);
            assert_eq!(ef.found.map(|(len, _)| len), image.map(<[u8]>::len));
        }
    }
}
