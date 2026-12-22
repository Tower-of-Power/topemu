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
//! and ROM mirroring also come from those two sources alone.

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
