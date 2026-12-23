// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance Game Pak resolver: header, save hardware and board wiring.
//!
//! Hardware behaviour lives in the [`cart`] headers. This module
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
//! Only an explicit choice or a catalog record sets an EEPROM size. ROM
//! mirroring also comes from those two sources alone. The Video Pak mapper
//! and the cartridge sensors come from the catalog alone: [`catalog_record`]
//! lists the images that need them, so a header byte or a file size never
//! selects them. The sensor records leave the save chip to the marker scan
//! (U-2662).
//!
//! # Cartridge clock precedence
//!
//! ```text
//! 1. explicit choice (on or off)
//! 2. catalog record matched on the effective payload hash
//! 3. SDK library marker `SIIRTC_V` in the image (declared heuristic)
//! 4. no clock
//! ```
//!
//! The marker is searched like the save markers. It names the SDK library
//! that drives the Game Pak clock, so it is evidence of the wiring and not
//! proof of it: [`BoardProfile::rtc_detected`] reports a clock that rests on
//! it alone. An e-Reader never has a clock, and neither does a catalogued
//! Video Pak.

pub mod cart;
pub mod ports;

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

/// Retail e-Reader board revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EReader {
    Japan = 1,
    NorthAmerica = 2,
    JapanPlus = 3,
}

impl EReader {
    #[must_use]
    pub const fn save(self) -> SaveHardware {
        match self {
            Self::Japan => SaveHardware::Flash64K(FlashId::SST_512K),
            Self::NorthAmerica | Self::JapanPlus => SaveHardware::Flash128K(FlashId::MACRONIX_1M),
        }
    }
}

/// No-Intro's effective ROM SHA-1 for each retail board, from its Nintendo
/// Game Boy Advance catalog (2026-07-28).
///
/// [Catalog listing](https://data.spludlow.co.uk/no-intro/no-intro/Nintendo%20-%20Game%20Boy%20Advance)
#[must_use]
pub fn ereader_record(sha1: &[u8; 20]) -> Option<CatalogRecord> {
    const ROWS: [([u8; 20], EReader); 3] = [
        (
            [
                0x5c, 0xf0, 0x45, 0xa0, 0x83, 0xbf, 0x7c, 0x86, 0xa1, 0x97, 0xa7, 0xf1, 0x9c, 0xaf,
                0x71, 0x53, 0xf3, 0xe2, 0x27, 0xf4,
            ],
            EReader::Japan,
        ),
        (
            [
                0x4b, 0x70, 0x05, 0xe8, 0x1e, 0xe9, 0xff, 0xee, 0x33, 0x3b, 0x3f, 0x60, 0x95, 0xc3,
                0x61, 0x18, 0x00, 0xb5, 0x65, 0x88,
            ],
            EReader::NorthAmerica,
        ),
        (
            [
                0x2a, 0xf4, 0x17, 0x85, 0xdd, 0x72, 0xc6, 0x64, 0xe8, 0xa1, 0xc0, 0xf1, 0xe1, 0xce,
                0x0e, 0xdc, 0xd1, 0x05, 0xdd, 0x5e,
            ],
            EReader::JapanPlus,
        ),
    ];
    let &(_, reader) = ROWS.iter().find(|(hash, _)| hash == sha1)?;
    Some(CatalogRecord {
        ereader: Some(reader),
        ..CatalogRecord::default()
    })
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
    pub sensors: Sensors,
    pub ereader: Option<EReader>,
}

/// Sensors and actuators wired on the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each device is wired independently"
)]
pub struct Sensors {
    pub solar: bool,
    pub gyro: bool,
    pub rumble: bool,
    pub tilt: bool,
}

impl Sensors {
    /// Whether any device sits on the GPIO overlay (tilt uses the backup bus).
    #[must_use]
    pub const fn uses_gpio(self) -> bool {
        self.solar || self.gyro || self.rumble
    }
}

/// Explicit per-game choices. `None` leaves a property to the next source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub save: Option<SaveHardware>,
    pub mirroring: Option<bool>,
    pub rtc: Option<bool>,
    /// An explicit e-Reader board takes precedence over catalog selection.
    pub ereader: Option<EReader>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent board properties.
pub struct BoardProfile {
    pub save: SaveResolution,
    pub mirroring: bool,
    pub rtc: bool,
    /// `rtc` rests on the SDK marker alone, with no choice or record.
    pub rtc_detected: bool,
    pub video_pak: bool,
    pub sensors: Sensors,
    pub ereader: Option<EReader>,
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

/// SHA-256 of the Boktai images (No-Intro): solar sensor and RTC.
const SOLAR_IMAGES: [[u8; 32]; 9] = [
    // Boktai - The Sun Is in Your Hand (Europe) (En,Fr,De,Es,It)
    [
        0x21, 0x42, 0x85, 0xb0, 0x92, 0x00, 0x84, 0x8d, 0x5f, 0x86, 0x39, 0xa6, 0x88, 0x05, 0x1a,
        0x62, 0x7e, 0xc4, 0xaa, 0x64, 0x8e, 0x07, 0x8a, 0xd6, 0xd7, 0x75, 0x79, 0x63, 0x38, 0x22,
        0xdd, 0x6c,
    ],
    // Boktai - The Sun Is in Your Hand (USA) (Sample)
    [
        0xec, 0xfc, 0x68, 0x88, 0x59, 0x42, 0xfa, 0xb1, 0x6a, 0x03, 0xa1, 0x3f, 0xfe, 0x3d, 0xa7,
        0x4a, 0x3d, 0x59, 0x6a, 0x96, 0x92, 0xbe, 0x2e, 0xf9, 0xa9, 0xce, 0x9f, 0x95, 0x75, 0x6f,
        0xf8, 0xe9,
    ],
    // Boktai - The Sun Is in Your Hand (USA)
    [
        0xaa, 0xd4, 0xea, 0xf0, 0xb3, 0xab, 0x9f, 0x80, 0xff, 0xb3, 0xa5, 0x34, 0x6d, 0x66, 0x07,
        0xb2, 0xe2, 0xea, 0x12, 0xf8, 0xe5, 0xf3, 0x85, 0x1d, 0x2e, 0xdd, 0x13, 0x06, 0xa4, 0xf7,
        0xa8, 0xcd,
    ],
    // Boktai 2 - Solar Boy Django (Europe) (En,Fr,De,Es,It)
    [
        0x8a, 0x8c, 0xc8, 0x0b, 0x59, 0x7f, 0xa3, 0x0f, 0x07, 0x92, 0xfd, 0x0d, 0x7e, 0x9b, 0x00,
        0x65, 0x52, 0xe4, 0xdb, 0xcf, 0x52, 0x1b, 0x02, 0x55, 0x63, 0xbe, 0x26, 0x8f, 0x7a, 0x23,
        0x51, 0xd9,
    ],
    // Boktai 2 - Solar Boy Django (USA)
    [
        0xb5, 0x1b, 0x6c, 0x66, 0x7f, 0x4f, 0xf7, 0x8f, 0x2e, 0x14, 0x62, 0xf8, 0x28, 0x0a, 0xf2,
        0xe9, 0x6e, 0x55, 0xfe, 0x87, 0x2e, 0xfd, 0xc8, 0x5e, 0xcf, 0xc1, 0x52, 0xf7, 0xc3, 0x4e,
        0x24, 0x83,
    ],
    // Bokura no Taiyou - Taiyou Action RPG (Japan)
    [
        0x6a, 0x0c, 0x35, 0x85, 0x16, 0x56, 0x7e, 0x10, 0xa5, 0xd5, 0x69, 0x2e, 0xe2, 0x6c, 0xf5,
        0x9a, 0x54, 0xda, 0xb7, 0x1f, 0x9c, 0x4a, 0xab, 0x98, 0xd2, 0x27, 0x66, 0xc1, 0x8d, 0xe2,
        0x64, 0x9c,
    ],
    // Shin Bokura no Taiyou - Gyakushuu no Sabata (Japan)
    [
        0x0b, 0x17, 0x0f, 0xc9, 0x9d, 0xef, 0x2c, 0xa5, 0xbd, 0xeb, 0xbf, 0xd6, 0x42, 0x32, 0x7e,
        0x13, 0x53, 0x04, 0xad, 0xba, 0x1e, 0x3e, 0x0b, 0xfd, 0x5d, 0x66, 0xcd, 0xd2, 0x98, 0xad,
        0xb9, 0x0f,
    ],
    // Zoku Bokura no Taiyou - Taiyou Shounen Django (Japan) (Rev 1)
    [
        0x65, 0x85, 0x6f, 0x9d, 0x2e, 0xff, 0x79, 0x5a, 0xe2, 0xaa, 0x5c, 0x31, 0x62, 0xe6, 0xa5,
        0xf0, 0x93, 0xda, 0xd4, 0x0b, 0xed, 0xcb, 0x14, 0x8b, 0xe5, 0xa7, 0xd7, 0x2c, 0x8d, 0x8e,
        0xe7, 0xe3,
    ],
    // Zoku Bokura no Taiyou - Taiyou Shounen Django (Japan)
    [
        0xdb, 0xdd, 0x96, 0xdc, 0x07, 0xd2, 0x3f, 0x12, 0xf9, 0x04, 0x4e, 0x07, 0x25, 0x07, 0xd2,
        0xbe, 0x19, 0x15, 0xfd, 0x4f, 0x40, 0xb6, 0xf4, 0x08, 0x76, 0xbc, 0x0e, 0xbf, 0x34, 0xb1,
        0x1f, 0xc7,
    ],
];

/// SHA-256 of the `WarioWare`: Twisted! images: gyro and rumble.
const GYRO_RUMBLE_IMAGES: [[u8; 32]; 2] = [
    // Mawaru - Made in Wario (Japan)
    [
        0x14, 0x70, 0xeb, 0x99, 0x7c, 0xb6, 0xdb, 0x23, 0x70, 0x86, 0x03, 0x2d, 0xcb, 0x12, 0x27,
        0x92, 0xed, 0x7d, 0x9a, 0x25, 0xce, 0x6a, 0x5e, 0x78, 0x2b, 0xe1, 0x0a, 0x20, 0xc3, 0xec,
        0xd0, 0x1e,
    ],
    // WarioWare - Twisted! (USA, Australia)
    [
        0xee, 0x1f, 0x05, 0xe0, 0xdd, 0xe1, 0xca, 0x1c, 0x37, 0x11, 0xcc, 0x7e, 0xfd, 0xdc, 0x40,
        0xe1, 0x34, 0x18, 0xb4, 0x5e, 0xdc, 0x21, 0x3f, 0x70, 0x52, 0x12, 0x84, 0x44, 0x4f, 0xf8,
        0x76, 0x05,
    ],
];

/// SHA-256 of the Drill Dozer images: rumble.
const RUMBLE_IMAGES: [[u8; 32]; 3] = [
    // Drill Dozer (Europe) (En,Fr,De,Es,It) (Virtual Console)
    [
        0xe6, 0xcc, 0x0b, 0x52, 0x12, 0xab, 0x52, 0xd5, 0x92, 0xb8, 0xee, 0x6a, 0x53, 0x6c, 0x22,
        0x87, 0x59, 0xfb, 0xf7, 0x83, 0xc4, 0xda, 0x3b, 0x7b, 0xfe, 0x72, 0x60, 0x99, 0xb2, 0xfc,
        0x20, 0xb3,
    ],
    // Drill Dozer (USA)
    [
        0x95, 0xb8, 0xa2, 0xb6, 0x91, 0x03, 0xdc, 0xbc, 0x6f, 0xae, 0x35, 0x04, 0xd6, 0xc8, 0xd9,
        0x36, 0x09, 0xf3, 0xe2, 0x28, 0x44, 0x47, 0x49, 0x67, 0x05, 0x92, 0xce, 0xfc, 0xd6, 0xbc,
        0xf4, 0x7f,
    ],
    // Screw Breaker - Goushin DoriRureRo (Japan)
    [
        0x41, 0x1c, 0xc8, 0xff, 0xda, 0xcd, 0x56, 0x98, 0xa0, 0x64, 0xee, 0x49, 0xcf, 0x28, 0xa5,
        0x31, 0xc3, 0x4c, 0x9a, 0x74, 0x6d, 0x34, 0x1e, 0xf9, 0xc1, 0xcb, 0x1c, 0xdd, 0x5f, 0xb7,
        0xa2, 0x04,
    ],
];

/// SHA-256 of the Yoshi Topsy-Turvy and Koro Koro Puzzle images: tilt.
const TILT_IMAGES: [[u8; 32]; 4] = [
    // Korokoro Puzzle - Happy Panecchu! (Japan)
    [
        0xdd, 0xc4, 0xbc, 0x27, 0x24, 0xcf, 0xfb, 0x03, 0x59, 0x83, 0xc8, 0x54, 0x68, 0x1b, 0xc2,
        0xd7, 0x16, 0x38, 0x1d, 0x62, 0x83, 0xc4, 0xb5, 0xcf, 0x50, 0x66, 0x8e, 0x2f, 0x74, 0x5d,
        0x18, 0x1e,
    ],
    // Yoshi Topsy-Turvy (USA)
    [
        0x0a, 0x65, 0xd4, 0xc4, 0x4c, 0x4c, 0xb8, 0x03, 0x6c, 0xa2, 0xbd, 0x36, 0xa3, 0xed, 0x14,
        0x28, 0x6f, 0xb1, 0xa2, 0x85, 0xf6, 0x84, 0x96, 0x39, 0x67, 0x21, 0x81, 0xd2, 0xfe, 0x1a,
        0xd6, 0xe8,
    ],
    // Yoshi no Banyuuinryoku (Japan)
    [
        0x04, 0x8d, 0x6b, 0x0f, 0x8f, 0x2f, 0x82, 0x30, 0x07, 0xf0, 0xef, 0x93, 0x43, 0x8e, 0x39,
        0x4f, 0xf7, 0xe6, 0x7d, 0xd2, 0xe0, 0xcb, 0xdb, 0x85, 0xf2, 0x5c, 0xa4, 0x0e, 0xbc, 0x44,
        0x38, 0x8a,
    ],
    // Yoshi's Universal Gravitation (Europe) (En,Fr,De,Es,It)
    [
        0x03, 0x60, 0x17, 0xd8, 0x70, 0x77, 0x0c, 0x16, 0x4b, 0xc6, 0x5f, 0x5d, 0xe7, 0x44, 0x4f,
        0x00, 0x19, 0x91, 0xe8, 0x27, 0xe0, 0x9f, 0x78, 0x5d, 0x62, 0x39, 0xf1, 0x46, 0x6f, 0xae,
        0xbc, 0xe7,
    ],
];

/// The catalog row of an image, matched on its effective payload hash. The
/// library reads [`CatalogRecord::video_pak`] from the same row.
#[must_use]
pub fn catalog_record(sha256: &[u8; 32]) -> Option<CatalogRecord> {
    if VIDEO_PAK_IMAGES.contains(sha256) {
        return Some(CatalogRecord {
            save: Some(SaveHardware::None),
            video_pak: true,
            ..CatalogRecord::default()
        });
    }
    let mut record = CatalogRecord::default();
    if SOLAR_IMAGES.contains(sha256) {
        record.rtc = true;
        record.sensors.solar = true;
    } else if GYRO_RUMBLE_IMAGES.contains(sha256) {
        record.sensors.gyro = true;
        record.sensors.rumble = true;
    } else if RUMBLE_IMAGES.contains(sha256) {
        record.sensors.rumble = true;
    } else if TILT_IMAGES.contains(sha256) {
        record.sensors.tilt = true;
    } else {
        return None;
    }
    Some(record)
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

/// Prefix of the version string of the SDK library that drives the clock.
const CLOCK_MARKER: &[u8] = b"SIIRTC_V";

/// Whether the clock library marker sits on a four-byte boundary.
#[must_use]
pub fn has_clock_marker(rom: &[u8]) -> bool {
    (0..rom.len())
        .step_by(4)
        .any(|offset| rom[offset..].starts_with(CLOCK_MARKER))
}

/// Resolve the board once, before construction.
///
/// An e-Reader revision fixes its Flash chip and geometry. Save overrides and
/// SDK markers apply only to boards without an e-Reader.
#[must_use]
pub fn resolve(rom: &[u8], explicit: Overrides, catalog: Option<CatalogRecord>) -> BoardProfile {
    let markers = scan_markers(rom);
    let catalog = catalog.unwrap_or_default();
    let ereader = explicit.ereader.or(catalog.ereader);
    let (hardware, source) = if let Some(reader) = ereader {
        (
            reader.save(),
            if explicit.ereader.is_some() {
                SaveSource::Explicit
            } else {
                SaveSource::Catalog
            },
        )
    } else if let Some(hardware) = explicit.save {
        (hardware, SaveSource::Explicit)
    } else if let Some(hardware) = catalog.save {
        (hardware, SaveSource::Catalog)
    } else if let Some(marker) = markers.first() {
        (marker.hardware, SaveSource::SdkMarker)
    } else {
        (SaveHardware::None, SaveSource::Unidentified)
    };
    let video_pak = ereader.is_none() && catalog.video_pak;
    let rtc_detected = ereader.is_none()
        && !video_pak
        && explicit.rtc.is_none()
        && !catalog.rtc
        && has_clock_marker(rom);
    BoardProfile {
        save: SaveResolution {
            hardware,
            source,
            markers,
        },
        mirroring: ereader.is_none() && explicit.mirroring.unwrap_or(catalog.mirroring),
        rtc: ereader.is_none() && explicit.rtc.unwrap_or(catalog.rtc || rtc_detected),
        rtc_detected,
        video_pak,
        sensors: if ereader.is_none() {
            catalog.sensors
        } else {
            Sensors::default()
        },
        ereader,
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
    fn listed_hashes_select_the_sensors() {
        let sensors = |hash| catalog_record(&hash).map(|record| (record.rtc, record.sensors));
        let only = |solar, gyro, rumble, tilt| Sensors {
            solar,
            gyro,
            rumble,
            tilt,
        };
        for hash in SOLAR_IMAGES {
            assert_eq!(sensors(hash), Some((true, only(true, false, false, false))));
        }
        for hash in GYRO_RUMBLE_IMAGES {
            assert_eq!(sensors(hash), Some((false, only(false, true, true, false))));
        }
        for hash in RUMBLE_IMAGES {
            assert_eq!(
                sensors(hash),
                Some((false, only(false, false, true, false)))
            );
        }
        for hash in TILT_IMAGES {
            assert_eq!(
                sensors(hash),
                Some((false, only(false, false, false, true)))
            );
        }
    }

    #[test]
    fn ereader_hash_overrides_sdk_markers() {
        let known = [
            0x5c, 0xf0, 0x45, 0xa0, 0x83, 0xbf, 0x7c, 0x86, 0xa1, 0x97, 0xa7, 0xf1, 0x9c, 0xaf,
            0x71, 0x53, 0xf3, 0xe2, 0x27, 0xf4,
        ];
        let record = ereader_record(&known).unwrap();
        let profile = resolve(b"SRAM_V113", Overrides::default(), Some(record));
        assert_eq!(profile.ereader, Some(EReader::Japan));
        assert_eq!(profile.save.hardware, FLASH64);
        assert_eq!(ereader_record(&[0; 20]), None);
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

    #[test]
    fn clock_marker_is_an_aligned_heuristic_that_a_choice_overrides() {
        let rom = marked(&[(0x100, b"SIIRTC_V001")]);
        let found = resolve(&rom, Overrides::default(), None);
        assert!(found.rtc && found.rtc_detected);
        for on in [false, true] {
            let explicit = Overrides {
                rtc: Some(on),
                ..Overrides::default()
            };
            let chosen = resolve(&rom, explicit, None);
            assert_eq!((chosen.rtc, chosen.rtc_detected), (on, false));
        }
        let catalogued = CatalogRecord {
            rtc: true,
            ..CatalogRecord::default()
        };
        let profile = resolve(&rom, Overrides::default(), Some(catalogued));
        assert!(profile.rtc && !profile.rtc_detected);
        // Off a four-byte boundary the string is data, not the library.
        let unaligned = resolve(
            &marked(&[(0x102, b"SIIRTC_V001")]),
            Overrides::default(),
            None,
        );
        assert!(!unaligned.rtc && !unaligned.rtc_detected);
    }

    #[test]
    fn readers_and_video_paks_never_detect_a_clock() {
        let rom = marked(&[(0x100, b"SIIRTC_V001")]);
        for record in [
            CatalogRecord {
                ereader: Some(EReader::NorthAmerica),
                ..CatalogRecord::default()
            },
            CatalogRecord {
                video_pak: true,
                ..CatalogRecord::default()
            },
        ] {
            let profile = resolve(&rom, Overrides::default(), Some(record));
            assert!(!profile.rtc && !profile.rtc_detected);
        }
    }
}
