// SPDX-License-Identifier: MPL-2.0
//! What a console needs before it can be switched on.

use alloc::boxed::Box;
use core::fmt::{self, Display, Formatter};

use sha1::{Digest, Sha1};
use top_core::odyssey2::{
    CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, Cartridge, CharacterRom, FIRMWARE_LEN, Firmware, Model,
};

/// Everything a power cycle starts from.
#[derive(Clone)]
pub struct Odyssey2Boot {
    pub model: Model,
    /// Mask ROM of the processor.
    pub firmware: Box<Firmware>,
    /// Character ROM inside the video chip.
    pub characters: CharacterRom,
    pub cartridge: Option<Cartridge>,
}

/// The ROM contents a console is built with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Odyssey2Rom {
    Firmware,
    Characters,
}

/// A console ROM that is missing or is not the one the model needs. It
/// names the ROM by its content, never by a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Odyssey2RomError {
    pub rom: Odyssey2Rom,
    /// SHA-1 of the dump the model needs.
    pub sha1: &'static str,
    /// Its length in bytes.
    pub len: usize,
    /// Length and SHA-1 of what was given instead.
    pub found: Option<(usize, [u8; 20])>,
}

impl Display for Odyssey2RomError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let rom = match self.rom {
            Odyssey2Rom::Firmware => "firmware",
            Odyssey2Rom::Characters => "character ROM",
        };
        let Self { sha1, len, .. } = self;
        write!(
            f,
            "the console needs the {rom} of {len} bytes, SHA-1 {sha1}"
        )?;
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
            cartridge,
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
