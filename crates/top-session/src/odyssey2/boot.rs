// SPDX-License-Identifier: MPL-2.0
//! What a console needs before it can be switched on.

use alloc::boxed::Box;
use core::fmt::{self, Display, Formatter};

use sha1::{Digest, Sha1};
use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, Cartridge, CharacterRom, FIRMWARE_LEN, Firmware, Model,
    VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1, VOICE_ROM_LEN, VOICE_ROM_SHA1, VoiceModule,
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

/// The ROM contents a console and The Voice are built with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Odyssey2Rom {
    Firmware,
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
        let characters = identified::<CHARACTER_ROM_LEN>(
            Odyssey2Rom::Characters,
            CHARACTER_ROM_SHA1,
            characters,
        )?;
        Ok(Self {
            model,
            firmware: Box::new(firmware),
            characters: CharacterRom(characters),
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
