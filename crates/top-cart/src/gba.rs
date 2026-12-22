// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance Game Pak resolver: header, save hardware and board wiring.
//!
//! Hardware behaviour lives in the `top_core::gba::cart` headers. This module
//! owns the typed decision that precedes construction (ADR-0034, D6).
//!
//! # Save hardware precedence
//!
//! ```text
//! 1. explicit choice (including "no save")
//! 2. catalog record matched on the effective payload hash
//! 3. SDK library marker in the image (declared heuristic)
//! 4. no save
//! ```
//!
//! Markers are searched on four-byte boundaries from offset zero and match by
//! prefix. The first one decides. Markers that disagree with the chosen chip
//! family are reported, never applied.
//!
//! | Prefix | Result |
//! |---|---|
//! | `SRAM_V`, `SRAM_F_V` | 32 KiB SRAM |
//! | `FLASH_V`, `FLASH512_V` | 64 KiB Flash, SST ID |
//! | `FLASH1M_V` | 128 KiB Flash, Macronix ID |
//! | `EEPROM_V` | EEPROM of unresolved size, not writable |
//!
//! Only an explicit choice or a catalog record sets an EEPROM size. The RTC
//! and ROM mirroring also come from those two sources alone. The Video Pak
//! mapper comes from the catalog alone: [`catalog_record`] lists the images
//! that need it, so a header byte or a file size never selects it.

use alloc::vec::Vec;

/// Manufacturer and device bytes in the order the bus reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashId {
    pub manufacturer: u8,
    pub device: u8,
}

impl FlashId {
    pub const SST_512K: Self = Self::new(0xbf, 0xd4);
    pub const MACRONIX_512K: Self = Self::new(0xc2, 0x1c);
    pub const PANASONIC_512K: Self = Self::new(0x32, 0x1b);
    /// Uses a 128-byte page protocol that the default model does not provide.
    pub const ATMEL_512K: Self = Self::new(0x1f, 0x3d);
    pub const SANYO_1M: Self = Self::new(0x62, 0x13);
    pub const MACRONIX_1M: Self = Self::new(0xc2, 0x09);

    #[must_use]
    pub const fn new(manufacturer: u8, device: u8) -> Self {
        Self {
            manufacturer,
            device,
        }
    }
}

/// Resolved backup chip and geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveHardware {
    None,
    Sram32K,
    Flash64K(FlashId),
    Flash128K(FlashId),
    Eeprom512B,
    Eeprom8K,
    EepromUnresolved,
}

/// What a user can be told about a resolved chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    /// The board has no backup chip.
    NoSave,
    /// The board has an EEPROM of unknown size. Nothing is written or persisted.
    Unresolved,
    Writable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    None,
    Sram,
    Flash64,
    Flash128,
    Eeprom,
}

impl SaveHardware {
    /// Bytes of the canonical payload, or `None` without writable backing.
    #[must_use]
    pub const fn payload_len(self) -> Option<usize> {
        match self {
            Self::None | Self::EepromUnresolved => None,
            Self::Sram32K => Some(0x8000),
            Self::Flash64K(_) => Some(0x1_0000),
            Self::Flash128K(_) => Some(0x2_0000),
            Self::Eeprom512B => Some(0x200),
            Self::Eeprom8K => Some(0x2000),
        }
    }

    #[must_use]
    pub const fn status(self) -> SaveStatus {
        match self {
            Self::None => SaveStatus::NoSave,
            Self::EepromUnresolved => SaveStatus::Unresolved,
            _ => SaveStatus::Writable,
        }
    }

    const fn family(self) -> Family {
        match self {
            Self::None => Family::None,
            Self::Sram32K => Family::Sram,
            Self::Flash64K(_) => Family::Flash64,
            Self::Flash128K(_) => Family::Flash128,
            Self::Eeprom512B | Self::Eeprom8K | Self::EepromUnresolved => Family::Eeprom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveSource {
    Explicit,
    Catalog,
    SdkMarker,
    /// Nothing identified the board, so it has no save.
    Unidentified,
}

/// First occurrence of one SDK library marker kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveMarker {
    pub offset: usize,
    pub hardware: SaveHardware,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveResolution {
    pub hardware: SaveHardware,
    pub source: SaveSource,
    /// Every distinct marker kind found, in offset order.
    pub markers: Vec<SaveMarker>,
}

impl SaveResolution {
    /// Markers whose chip family contradicts the chosen one.
    pub fn conflicts(&self) -> impl Iterator<Item = &SaveMarker> {
        self.markers
            .iter()
            .filter(|marker| marker.hardware.family() != self.hardware.family())
    }
}

/// A record the caller matched on the effective payload hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CatalogRecord {
    /// `None` leaves the save type to the marker scan.
    pub save: Option<SaveHardware>,
    pub mirroring: bool,
    pub rtc: bool,
    /// The 64 MiB Video Pak mapper.
    pub video_pak: bool,
}

/// Explicit per-game choices. `None` leaves a property to the next source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub save: Option<SaveHardware>,
    pub mirroring: Option<bool>,
    pub rtc: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardProfile {
    pub save: SaveResolution,
    pub mirroring: bool,
    pub rtc: bool,
    pub video_pak: bool,
}

/// SHA-256 of the 64 MiB GBA Video images (No-Intro, "Game Boy Advance
/// (Video)"), all of which sit behind the Matrix mapper.
const VIDEO_PAK_IMAGES: [[u8; 32]; 7] = [
    // Game Boy Advance Video - Shark Tale (USA) (Rev 5)
    [
        0xc4, 0x16, 0x71, 0x41, 0xc0, 0xbf, 0x0f, 0xf5, 0x41, 0x90, 0xeb, 0x27, 0x3f, 0x6b, 0x43,
        0x17, 0xd0, 0xa7, 0x68, 0xa1, 0xa8, 0xae, 0x1a, 0xc5, 0xf6, 0x78, 0xdc, 0xfb, 0xc6, 0x9e,
        0xdf, 0x55,
    ],
    // Game Boy Advance Video - Shark Tale (USA) (Rev 6)
    [
        0x38, 0x7c, 0xd8, 0x39, 0x14, 0xdb, 0x87, 0x17, 0x5b, 0x58, 0x90, 0x1d, 0xea, 0x11, 0x0c,
        0x1c, 0xec, 0xbe, 0x59, 0x49, 0xca, 0x26, 0x80, 0x08, 0x00, 0xa3, 0xdc, 0x15, 0x98, 0x8d,
        0x6f, 0x5d,
    ],
    // Game Boy Advance Video - Shrek 2 (USA) (Rev 5)
    [
        0x3d, 0xc9, 0xaf, 0x3d, 0x87, 0xd0, 0x89, 0x08, 0xba, 0x91, 0xe5, 0xbc, 0xcb, 0x3d, 0x7c,
        0xb1, 0x41, 0x9b, 0x0f, 0xa0, 0xd8, 0x24, 0xde, 0x59, 0xdd, 0x12, 0x27, 0x66, 0x8a, 0xd3,
        0x93, 0x84,
    ],
    // Game Boy Advance Video - Shrek 2 (USA) (Rev 6)
    [
        0x18, 0xcd, 0x76, 0x86, 0x70, 0x36, 0x45, 0x3a, 0x52, 0x90, 0xaf, 0x3d, 0x6c, 0x08, 0xfd,
        0x08, 0x60, 0x43, 0x92, 0x5a, 0x54, 0xfa, 0x0c, 0x22, 0x40, 0x9c, 0x18, 0xda, 0x1f, 0x10,
        0x47, 0x05,
    ],
    // Game Boy Advance Video - Shrek + Shark Tale (USA) (Rev 5)
    [
        0x20, 0xa1, 0x1a, 0x41, 0x86, 0x29, 0xc2, 0x2c, 0xec, 0x3e, 0xdd, 0x53, 0x84, 0xd9, 0xa3,
        0xb7, 0xb5, 0x1c, 0x79, 0xcb, 0xa7, 0x97, 0x77, 0x3f, 0xeb, 0xf1, 0x6c, 0xec, 0x5a, 0x8b,
        0xcd, 0x69,
    ],
    // Game Boy Advance Video - Shrek (USA) (Rev 5)
    [
        0xf6, 0xd4, 0x20, 0x7b, 0xe3, 0xcc, 0x87, 0xa8, 0xd0, 0xaa, 0x83, 0x3f, 0xd2, 0x6a, 0x25,
        0x1d, 0x78, 0xa8, 0xf6, 0x59, 0x45, 0x13, 0x61, 0x02, 0x1c, 0x5b, 0x70, 0x52, 0x10, 0xc1,
        0x8e, 0x5a,
    ],
    // Game Boy Advance Video - Shrek (USA) (Rev 6)
    [
        0x96, 0x81, 0xe2, 0x31, 0xf1, 0x0f, 0xe0, 0x77, 0xe6, 0x30, 0xb2, 0x3e, 0x9f, 0x0b, 0x9d,
        0x49, 0x6b, 0x36, 0x25, 0x0f, 0xc5, 0x1a, 0x8d, 0x9b, 0xc7, 0xcb, 0xb7, 0x34, 0x69, 0x5e,
        0xe3, 0x0f,
    ],
];

/// The catalog row of an image, matched on its effective payload hash. The
/// library reads [`CatalogRecord::video_pak`] from the same row.
#[must_use]
pub fn catalog_record(sha256: &[u8; 32]) -> Option<CatalogRecord> {
    VIDEO_PAK_IMAGES.contains(sha256).then_some(CatalogRecord {
        save: Some(SaveHardware::None),
        mirroring: false,
        rtc: false,
        video_pak: true,
    })
}

const MARKERS: [(&[u8], SaveHardware); 6] = [
    (b"SRAM_V", SaveHardware::Sram32K),
    (b"SRAM_F_V", SaveHardware::Sram32K),
    (b"FLASH_V", SaveHardware::Flash64K(FlashId::SST_512K)),
    (b"FLASH512_V", SaveHardware::Flash64K(FlashId::SST_512K)),
    (b"FLASH1M_V", SaveHardware::Flash128K(FlashId::MACRONIX_1M)),
    (b"EEPROM_V", SaveHardware::EepromUnresolved),
];

/// Find the first marker of each kind on four-byte boundaries.
#[must_use]
pub fn scan_markers(rom: &[u8]) -> Vec<SaveMarker> {
    let mut found: Vec<SaveMarker> = Vec::new();
    for offset in (0..rom.len()).step_by(4) {
        let rest = &rom[offset..];
        if !matches!(rest.first(), Some(b'S' | b'F' | b'E')) {
            continue;
        }
        if let Some(&(_, hardware)) = MARKERS.iter().find(|(text, _)| rest.starts_with(text))
            && found.iter().all(|marker| marker.hardware != hardware)
        {
            found.push(SaveMarker { offset, hardware });
        }
    }
    found
}

/// Resolve the board once, before construction.
#[must_use]
pub fn resolve(rom: &[u8], explicit: Overrides, catalog: Option<CatalogRecord>) -> BoardProfile {
    let markers = scan_markers(rom);
    let (hardware, source) = if let Some(hardware) = explicit.save {
        (hardware, SaveSource::Explicit)
    } else if let Some(hardware) = catalog.and_then(|record| record.save) {
        (hardware, SaveSource::Catalog)
    } else if let Some(marker) = markers.first() {
        (marker.hardware, SaveSource::SdkMarker)
    } else {
        (SaveHardware::None, SaveSource::Unidentified)
    };
    let catalog = catalog.unwrap_or_default();
    BoardProfile {
        save: SaveResolution {
            hardware,
            source,
            markers,
        },
        mirroring: explicit.mirroring.unwrap_or(catalog.mirroring),
        rtc: explicit.rtc.unwrap_or(catalog.rtc),
        video_pak: catalog.video_pak,
    }
}

/// Fields of the `000h–0BFh` cartridge header used for identification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub title: [u8; 12],
    pub game_code: [u8; 4],
    pub maker_code: [u8; 2],
    pub version: u8,
    pub complement_ok: bool,
}

/// Read the header. Returns `None` for an image shorter than C0h bytes.
#[must_use]
pub fn header(rom: &[u8]) -> Option<Header> {
    let bytes = rom.first_chunk::<0xc0>()?;
    let sum = bytes[0xa0..=0xbd]
        .iter()
        .fold(0x19_u8, |sum, &byte| sum.wrapping_add(byte));
    let mut title = [0; 12];
    title.copy_from_slice(&bytes[0xa0..0xac]);
    Some(Header {
        title,
        game_code: [bytes[0xac], bytes[0xad], bytes[0xae], bytes[0xaf]],
        maker_code: [bytes[0xb0], bytes[0xb1]],
        version: bytes[0xbc],
        complement_ok: sum == 0,
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    const FLASH64: SaveHardware = SaveHardware::Flash64K(FlashId::SST_512K);

    fn marked(entries: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        for &(offset, text) in entries {
            rom[offset..offset + text.len()].copy_from_slice(text);
        }
        rom
    }

    #[test]
    fn header_complement_vector() {
        let mut rom = vec![0; 0xc0];
        rom[0xa0] = b'A';
        rom[0xb2] = 0x96;
        rom[0xbc] = 0x01;
        rom[0xbd] = 0x0f;
        assert!(header(&rom).unwrap().complement_ok);
        rom[0xbc] = 0x02;
        assert!(!header(&rom).unwrap().complement_ok);
        assert_eq!(header(&rom[..0xbf]), None);
    }

    #[test]
    fn marker_precedence_and_conflicts() {
        let rom = marked(&[
            (0x0f1, b"SRAM_V"),
            (0x100, b"FLASH_V123"),
            (0x200, b"EEPROM_V456"),
        ]);
        let found = resolve(&rom, Overrides::default(), None).save;
        assert_eq!(found.hardware, FLASH64);
        assert_eq!(found.source, SaveSource::SdkMarker);
        assert_eq!(
            found.conflicts().collect::<Vec<_>>(),
            [&SaveMarker {
                offset: 0x200,
                hardware: SaveHardware::EepromUnresolved,
            }]
        );

        let catalog = CatalogRecord {
            save: Some(SaveHardware::Eeprom512B),
            ..CatalogRecord::default()
        };
        let found = resolve(&rom, Overrides::default(), Some(catalog)).save;
        assert_eq!(found.hardware, SaveHardware::Eeprom512B);
        assert_eq!(found.source, SaveSource::Catalog);
        // The EEPROM marker corroborates the catalog. The Flash marker does not.
        assert_eq!(found.conflicts().count(), 1);

        let explicit = Overrides {
            save: Some(SaveHardware::None),
            ..Overrides::default()
        };
        let found = resolve(&rom, explicit, Some(catalog)).save;
        assert_eq!(found.hardware, SaveHardware::None);
        assert_eq!(found.source, SaveSource::Explicit);
    }

    #[test]
    fn every_marker_prefix() {
        let cases: [(&[u8], SaveHardware); 6] = [
            (b"SRAM_V113", SaveHardware::Sram32K),
            (b"SRAM_F_V103", SaveHardware::Sram32K),
            (b"FLASH_V126", FLASH64),
            (b"FLASH512_V131", FLASH64),
            (
                b"FLASH1M_V103",
                SaveHardware::Flash128K(FlashId::MACRONIX_1M),
            ),
            (b"EEPROM_V124", SaveHardware::EepromUnresolved),
        ];
        for (text, expected) in cases {
            let rom = marked(&[(0x40, text)]);
            let found = resolve(&rom, Overrides::default(), None).save;
            assert_eq!(found.hardware, expected);
        }
    }

    #[test]
    fn only_listed_hashes_select_the_video_pak() {
        // SHA-256 of Shrek (USA) (Rev 6) begins 9681e231 and ends 5ee30f.
        let listed = VIDEO_PAK_IMAGES[6];
        assert_eq!(
            (&listed[..4], &listed[29..]),
            (&[0x96, 0x81, 0xe2, 0x31][..], &[0x5e, 0xe3, 0x0f][..])
        );
        let record = catalog_record(&listed).unwrap();
        let board = resolve(b"FLASH_V126", Overrides::default(), Some(record));
        assert!(board.video_pak);
        assert_eq!(board.save.hardware, SaveHardware::None);
        assert_eq!(catalog_record(&[0; 32]), None);
        assert!(!resolve(&[0; 64], Overrides::default(), None).video_pak);
    }

    #[test]
    fn no_evidence_means_no_save_and_unresolved_is_distinct() {
        let found = resolve(&[0; 64], Overrides::default(), None);
        assert_eq!(found.save.hardware, SaveHardware::None);
        assert_eq!(found.save.source, SaveSource::Unidentified);
        assert!(!found.mirroring && !found.rtc);
        assert_eq!(SaveHardware::None.status(), SaveStatus::NoSave);
        assert_eq!(
            SaveHardware::EepromUnresolved.status(),
            SaveStatus::Unresolved
        );
        assert_eq!(SaveHardware::EepromUnresolved.payload_len(), None);
    }
}
