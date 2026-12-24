// SPDX-License-Identifier: MPL-2.0
//! Intellivision cartridge files and firmware images (ADR-0050 §6).
//!
//! A `.rom` container describes itself. A plain image does not: it is looked
//! up by hash, takes the map of a `.cfg` description if there is one, or gets
//! the default map and is reported as [`MapSource::Default`]. A description
//! that asks for the JLP board is refused.

use std::fmt;

use sha1::{Digest, Sha1};
pub use top_cart::intv::{Features, MapError, Use, cfg::CfgError, rom::RomError};
use top_cart::intv::{cfg, image_words, maps, rom::Intellicart};
use top_core::intv::FirmwareImage;
pub use top_core::intv::{
    BoardProfile, Cartridge, Firmware, FirmwareIdentity, FirmwareRole, LaunchError, Model,
};

/// Where the address map of a cartridge comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapSource {
    /// The `.rom` container.
    Container,
    /// The `.cfg` description that came with the image.
    Description,
    /// The table of known images.
    Known,
    /// The default map, because the image is unknown. It may be wrong.
    Default,
}

/// A cartridge file, ready to plug in.
pub struct Content {
    pub cartridge: Cartridge,
    pub map: MapSource,
    /// Units the cartridge is known to use.
    pub features: Features,
}

/// Why a cartridge file is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentError {
    /// Empty, too long or not a whole number of words.
    Length(usize),
    /// A damaged `.rom` container.
    Container(RomError),
    /// A `.cfg` description that cannot be used.
    Description(CfgError),
    /// The map does not fit the image or the console.
    Map(MapError),
    /// The cartridge needs the JLP board, which is not emulated.
    JlpBoard,
}

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(bytes) => {
                write!(
                    f,
                    "{bytes} bytes is not the size of an Intellivision cartridge"
                )
            }
            Self::Container(error) => write!(f, "the cartridge container is damaged: {error:?}"),
            Self::Description(error) => write!(f, "the .cfg file cannot be used: {error:?}"),
            Self::Map(error) => write!(f, "the memory map does not fit the image: {error:?}"),
            Self::JlpBoard => {
                f.write_str("the cartridge needs the JLP board, which is not emulated")
            }
        }
    }
}

impl std::error::Error for ContentError {}

/// Reads a cartridge file, with its `.cfg` description if there is one. A
/// container ignores the description, because it carries its own map.
///
/// # Errors
/// Returns the reason the file or its description cannot be used.
pub fn cartridge(bytes: &[u8], description: Option<&[u8]>) -> Result<Content, ContentError> {
    match Intellicart::parse(bytes) {
        Ok(memory) => {
            return Ok(Content {
                cartridge: Cartridge::from_intellicart(memory),
                map: MapSource::Container,
                features: Features::default(),
            });
        }
        Err(RomError::NotThisFormat) => {}
        Err(error) => return Err(ContentError::Container(error)),
    }
    let words = image_words(bytes)
        .filter(|words| !words.is_empty())
        .ok_or(ContentError::Length(bytes.len()))?;
    let (map, source) = if let Some(text) = description {
        let read = cfg::parse(text).map_err(ContentError::Description)?;
        let jlp = |(name, value): &(String, String)| {
            name.eq_ignore_ascii_case("jlp") && value.trim() != "0"
        };
        if read.vars.iter().any(jlp) {
            return Err(ContentError::JlpBoard);
        }
        (read.map, MapSource::Description)
    } else if let Some(map) = maps::lookup(bytes) {
        (map, MapSource::Known)
    } else {
        (maps::describe(bytes), MapSource::Default)
    };
    let features = map.features;
    Ok(Content {
        cartridge: Cartridge::new(map, words).map_err(ContentError::Map)?,
        map: source,
        features,
    })
}

/// Picks the firmware of a model out of the user's files, by hash.
///
/// # Errors
/// Returns [`LaunchError::MissingFirmware`] with the role no file fills.
/// [`missing_firmware`] turns it into a message.
pub fn firmware(profile: BoardProfile, files: &[&[u8]]) -> Result<Firmware, LaunchError> {
    let hashes: Vec<String> = files
        .iter()
        .map(|bytes| format!("{:x}", Sha1::digest(bytes)))
        .collect();
    let images: Vec<FirmwareImage<'_>> = files
        .iter()
        .zip(&hashes)
        .map(|(bytes, sha1)| FirmwareImage { sha1, bytes })
        .collect();
    Firmware::from_images(profile, &images)
}

/// What to tell a user whose firmware file for `role` is missing.
#[must_use]
pub const fn missing_firmware(role: FirmwareRole) -> &'static str {
    match role {
        FirmwareRole::Executive => "the Executive ROM of this Intellivision model is missing",
        FirmwareRole::Grom => "the Intellivision graphics ROM (GROM) is missing",
        FirmwareRole::ExecutiveExtension => {
            "the Executive extension ROM of the Intellivision II is missing"
        }
        FirmwareRole::EcsRom => "the ROM of the Entertainment Computer System is missing",
        FirmwareRole::SpeechRom => "the speech ROM of the Intellivoice is missing",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_image_takes_the_default_map_and_says_so() {
        let bytes = [0x01, 0x23, 0x00, 0x45].repeat(0x800);
        let content = cartridge(&bytes, None).unwrap();
        assert_eq!(content.map, MapSource::Default);
        assert_eq!(content.cartridge.read(0x5000), Some(0x0123));
        assert_eq!(content.cartridge.read(0x5fff), Some(0x0045));
        assert_eq!(content.cartridge.read(0x6000), None);
    }

    #[test]
    fn a_description_places_the_image() {
        let bytes = [0x01, 0x23].repeat(0x1000);
        let text = b"[mapping]\n$0000 - $0FFF = $D000\n";
        let content = cartridge(&bytes, Some(text)).unwrap();
        assert_eq!(content.map, MapSource::Description);
        assert_eq!(content.cartridge.read(0xd000), Some(0x0123));
        assert_eq!(content.cartridge.read(0x5000), None);
        let text = b"[mapping]\n$0000 - $0FFF = $5000\n[vars]\njlp = 1\n";
        assert_eq!(
            cartridge(&bytes, Some(text)).err(),
            Some(ContentError::JlpBoard)
        );
        // More words than the image has.
        let text = b"[mapping]\n$0000 - $1FFF = $D000\n";
        assert!(matches!(
            cartridge(&bytes, Some(text)).err(),
            Some(ContentError::Map(_))
        ));
        assert!(matches!(
            cartridge(&bytes, Some(b"[mapping]\nnothing\n")).err(),
            Some(ContentError::Description(_))
        ));
    }

    #[test]
    fn files_of_an_impossible_size_or_a_cut_container_are_refused() {
        for length in [0, 3, (16 << 17) + 2] {
            assert_eq!(
                cartridge(&vec![0; length], None).err(),
                Some(ContentError::Length(length))
            );
        }
        // The start of a container with one segment.
        assert_eq!(
            cartridge(&[0xa8, 0x01, 0xfe, 0x50], None).err(),
            Some(ContentError::Container(RomError::Truncated))
        );
    }

    #[test]
    fn missing_firmware_is_named_by_role() {
        let unknown = vec![0; 0x2000];
        let error = firmware(BoardProfile::default(), &[&unknown]).unwrap_err();
        assert_eq!(error, LaunchError::MissingFirmware(FirmwareRole::Executive));
        assert!(missing_firmware(FirmwareRole::Executive).contains("Executive"));
        assert!(missing_firmware(FirmwareRole::Grom).contains("graphics ROM"));
    }
}
