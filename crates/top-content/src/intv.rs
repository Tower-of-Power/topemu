// SPDX-License-Identifier: MPL-2.0
//! Intellivision cartridge files and firmware images (ADR-0050 §6).
//!
//! A `.rom` container describes itself. A plain image does not: it is looked
//! up by hash, takes the map of a `.cfg` description if there is one, or gets
//! the default map and is reported as [`MapSource::Default`]. JLP board
//! settings (`jlp`, `jlp_accel`, `jlp_flash`) in `[vars]` enable JLP RAM,
//! accelerators and flash storage.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
pub use top_cart::intv::{
    Features, JLP_FLASH_SECTOR_BYTES, JlpConfig, JlpMode, MapError, Use, cfg::CfgError,
    rom::RomError,
};
use top_cart::intv::{cfg, image_words, maps, rom::Intellicart};
use top_core::intv::FirmwareImage;

use crate::{DeclaredSystem, Family, Source};
pub use top_core::intv::{
    BoardProfile, Cartridge, Firmware, FirmwareIdentity, FirmwareRole, LaunchError, Model,
    open_firmware,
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
        }
    }
}

impl std::error::Error for ContentError {}

/// Where the `.cfg` description of a cartridge file would be. A file inside an
/// archive has none.
#[must_use]
pub fn description_path(source: &Source) -> Option<PathBuf> {
    if source.member.is_some() {
        return None;
    }
    let described = source.path.extension().is_none_or(|extension| {
        ["bin", "rom", "int", "itv"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    described.then(|| source.path.with_extension("cfg"))
}

/// Whether this text places the words of an image of `len` bytes. Other
/// programs keep settings in `.cfg` files, so one without a map says nothing.
#[must_use]
pub fn describes(text: &[u8], len: u64) -> bool {
    let words = u32::try_from(len / 2)
        .ok()
        .filter(|_| len.is_multiple_of(2));
    words.is_some_and(|words| {
        cfg::parse(text)
            .is_ok_and(|read| !read.map.rom.is_empty() && read.map.validate(words).is_ok())
    })
}

/// What the description beside a cartridge file declares (ADR-0066 §3.2). A
/// plain image says nothing about itself, and its extension belongs to many
/// systems.
#[must_use]
pub fn declared(source: &Source, len: u64) -> Option<DeclaredSystem> {
    let path = description_path(source)?;
    let text = read_description(&path)?;
    describes(&text, len).then_some(DeclaredSystem::Supported(Family::Intellivision))
}

/// A longer file is not a description.
fn read_description(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > cfg::MAX_BYTES as u64 {
        return None;
    }
    std::fs::read(path).ok()
}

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
    let mut described = None;
    if let Some(text) = description {
        let read = cfg::parse(text).map_err(ContentError::Description)?;
        described = Some(read.map);
    }
    let (map, source) = match described {
        Some(map) if !map.rom.is_empty() => (map, MapSource::Description),
        // A text that places nothing leaves the image to the table. The RAM
        // and JLP settings it declares still count.
        rest => {
            let (mut map, source) = maps::lookup(bytes).map_or_else(
                || (maps::describe(bytes), MapSource::Default),
                |map| (map, MapSource::Known),
            );
            if let Some(rest) = rest {
                if !rest.ram.is_empty() {
                    map.ram = rest.ram;
                }
                if rest.features.jlp.enabled() {
                    map.features.jlp = rest.features.jlp;
                }
            }
            (map, source)
        }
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
    fn a_description_without_a_map_leaves_the_image_where_it_was() {
        let bytes = [0x01, 0x23].repeat(0x1000);
        for text in ["", "[video]\nscale = 2\n", "[vars]\nname = \"x\"\n"] {
            let content = cartridge(&bytes, Some(text.as_bytes())).unwrap();
            assert_eq!(content.map, MapSource::Default, "{text}");
            assert_eq!(content.cartridge.read(0x5000), Some(0x0123));
        }
    }

    #[test]
    fn a_description_adds_its_ram_with_and_without_a_map() {
        let bytes = [0x01, 0x23].repeat(0x1000);
        let ram = "[memattr]\n$D000 - $D3FF = RAM 8\n";
        let map = "[mapping]\n$0000 - $0FFF = $5000\n";
        for (text, source) in [
            (ram.to_owned(), MapSource::Default),
            (format!("{map}{ram}"), MapSource::Description),
        ] {
            let mut content = cartridge(&bytes, Some(text.as_bytes())).unwrap();
            assert_eq!(content.map, source);
            assert_eq!(content.cartridge.read(0x5000), Some(0x0123));
            assert_eq!(content.cartridge.read(0xd400), None);
            content.cartridge.write(0xd3ff, 0x5a);
            assert_eq!(content.cartridge.read(0xd3ff), Some(0x5a));
        }
    }

    #[test]
    fn only_a_map_that_fits_describes_an_image() {
        let map = b"[mapping]\n$0000 - $0FFF = $5000\n";
        assert!(describes(map, 0x2000));
        assert!(!describes(map, 0x1ffe), "the map is longer");
        assert!(!describes(map, 0x2001), "half a word");
        assert!(!describes(b"", 0x2000));
        assert!(!describes(&[0xff; 64], 0x2000));
        assert!(!describes(b"[video]\nscale = 2\n", 0x2000));
        assert!(!describes(b"volume = 5\n", 0x2000));
        assert!(!describes(b"[mapping]\nfoo\n", 0x2000));
        assert!(!describes(b"\x00\xff\x00", 0x2000));
    }

    #[test]
    fn a_description_lies_beside_a_loose_file_only() {
        let beside = |name: &str| description_path(&Source::file(name));
        for name in ["d/game.bin", "d/game.ROM", "d/game.int", "d/game"] {
            assert_eq!(beside(name), Some(PathBuf::from("d/game.cfg")));
        }
        assert_eq!(beside("d/game.md"), None);
        assert_eq!(beside("d/game.cfg"), None);
        let member = Source::archive_member("d/set.zip".into(), 0, "game.bin".into());
        assert_eq!(description_path(&member), None);
    }

    #[test]
    fn a_description_places_the_image() {
        let bytes = [0x01, 0x23].repeat(0x1000);
        let text = b"[mapping]\n$0000 - $0FFF = $D000\n";
        let content = cartridge(&bytes, Some(text)).unwrap();
        assert_eq!(content.map, MapSource::Description);
        assert_eq!(content.cartridge.read(0xd000), Some(0x0123));
        assert_eq!(content.cartridge.read(0x5000), None);
        let text = b"[mapping]\n$0000 - $0FFF = $5000\n[vars]\njlp = 1\njlp_flash = 2\n";
        let mut content = cartridge(&bytes, Some(text)).unwrap();
        assert_eq!(content.map, MapSource::Description);
        assert_eq!(
            content.features.jlp,
            JlpConfig {
                mode: JlpMode::Enabled,
                flash_sectors: 2,
            }
        );
        assert!(content.cartridge.has_jlp());
        assert_eq!(content.cartridge.flash_bytes(), 2 * JLP_FLASH_SECTOR_BYTES);
        content.cartridge.write(0x8040, 0x1234);
        assert_eq!(content.cartridge.read(0x8040), Some(0x1234));
        // JLP vars without a `[mapping]` still apply to the default map.
        let jlp_only = b"[vars]\njlp_flash = 1\n";
        let content = cartridge(&bytes, Some(jlp_only)).unwrap();
        assert_eq!(content.map, MapSource::Default);
        assert_eq!(content.features.jlp.mode, JlpMode::SwitchableOn);
        assert_eq!(content.cartridge.flash_bytes(), JLP_FLASH_SECTOR_BYTES);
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
