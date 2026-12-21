// SPDX-License-Identifier: MPL-2.0
use super::{
    Eeprom, EepromChip, EepromOrg, Format, Geometry, Rotation, SdApi, resolver::STANDARD_PAGES,
};

const TABLE: &str = include_str!("catalogue.tsv");

/// Reviewed hardware facts for one complete image digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub sha1: &'static str,
    pub id: &'static str,
    pub title: &'static str,
    pub format: Format,
    pub size: usize,
    pub geometry: Geometry,
    /// Absent when the table explicitly marks EEPROM as `unknown` (`U-2259`).
    pub eeprom: Option<Eeprom>,
    pub rotation: Rotation,
    /// Absent when the table explicitly marks `ComLynx` player count as `unknown` (`U-2259`).
    pub comlynx_players: Option<u8>,
    /// Absent when the table explicitly marks steady-state LCD frame rate as `unknown` (`U-2259`).
    pub frame_rate_hz: Option<&'static str>,
}

/// Explicit classification of a digest against `catalogue.tsv` (`U-2259`, `U-2257`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogueStatus {
    /// Listed in `catalogue.tsv` with verified geometry, EEPROM, and rotation.
    Known(CatalogueEntry),
    /// Listed in `catalogue.tsv`, with one or more unverified `unknown` hardware fields (`U-2259`).
    KnownPartial(CatalogueEntry),
    /// Absent from `catalogue.tsv` (e.g. unlisted aftermarket/private dump, `U-2259`).
    Unknown,
    /// Explicitly classified as unsupported cartridge hardware (e.g. SD-card command API, `U-2257`).
    Unsupported(SdApi),
}

impl CatalogueEntry {
    /// True when the row has verified cartridge hardware (non-`unknown` EEPROM).
    #[must_use]
    pub const fn hardware_complete(self) -> bool {
        self.eeprom.is_some()
    }
}

/// Look up the SHA-1 of a complete uncompressed image or a stripped LNX payload.
#[must_use]
pub fn lookup_sha1(sha1: &[u8; 20]) -> Option<CatalogueEntry> {
    let hex = hex_sha1(sha1);
    let prefix = core::str::from_utf8(&hex).ok()?;
    TABLE.lines().find_map(|line| {
        let (key, fields) = line.split_once('\t')?;
        if key == prefix {
            parse_row(fields, key)
        } else {
            None
        }
    })
}

/// Classify a complete image or stripped payload SHA-1 against `catalogue.tsv`.
#[must_use]
pub fn classify_sha1(sha1: &[u8; 20]) -> CatalogueStatus {
    match lookup_sha1(sha1) {
        Some(entry) if entry.hardware_complete() => CatalogueStatus::Known(entry),
        Some(entry) => CatalogueStatus::KnownPartial(entry),
        None => CatalogueStatus::Unknown,
    }
}

pub(super) fn hex_sha1(sha1: &[u8; 20]) -> [u8; 40] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = [0; 40];
    for (&byte, digits) in sha1.iter().zip(result.chunks_exact_mut(2)) {
        digits[0] = HEX[usize::from(byte >> 4)];
        digits[1] = HEX[usize::from(byte & 15)];
    }
    result
}

fn parse_row(fields: &'static str, sha1: &'static str) -> Option<CatalogueEntry> {
    let mut fields = fields.split('\t');
    let id = fields.next()?;
    let title = fields.next()?;
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let format = match fields.next()? {
        "lnx" => Format::Lnx,
        "lyx" => Format::Lyx,
        "bll" => Format::Bll,
        _ => return None,
    };
    let size = fields.next()?.parse().ok()?;
    let bank0 = fields.next()?.parse::<u16>().ok()?;
    if bank0 == 0 || !STANDARD_PAGES.contains(&bank0) {
        return None;
    }
    let bank1 = fields.next()?.parse().ok()?;
    let nvram = fields.next()?.parse::<u16>().ok()?;
    if !matches!(
        (bank1, nvram),
        (32, 8192) | (0 | 256 | 512 | 1024 | 2048, 0)
    ) {
        return None;
    }
    let audin = match fields.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let eeprom = match fields.next()? {
        "none" => Some(Eeprom::None),
        "unknown" => None,
        value => Some(parse_eeprom(value)?),
    };
    let rotation = match fields.next()? {
        "none" => Rotation::None,
        "cw90" => Rotation::Cw90,
        "ccw90" => Rotation::Ccw90,
        _ => return None,
    };
    let comlynx_players = match fields.next()? {
        "unknown" => None,
        value => Some(value.parse::<u8>().ok()?),
    };
    let frame_rate_hz = match fields.next()? {
        "unknown" => None,
        value if !value.is_empty() => Some(value),
        _ => return None,
    };
    let evidence = fields.next()?;
    let confidence = fields.next()?;
    if evidence.is_empty() || confidence.is_empty() || fields.next().is_some() {
        return None;
    }
    Some(CatalogueEntry {
        sha1,
        id,
        title,
        format,
        size,
        geometry: Geometry::legacy(bank0, bank1, audin),
        eeprom,
        rotation,
        comlynx_players,
        frame_rate_hz,
    })
}

fn parse_eeprom(value: &str) -> Option<Eeprom> {
    let (chip, org) = value.split_once(':')?;
    let chip = match chip {
        "93c46" => EepromChip::C46,
        "93c56" => EepromChip::C56,
        "93c66" => EepromChip::C66,
        "93c76" => EepromChip::C76,
        "93c86" => EepromChip::C86,
        _ => return None,
    };
    let org = match org {
        "16" => EepromOrg::X16,
        "8" => EepromOrg::X8,
        _ => return None,
    };
    Some(Eeprom::Microwire(chip, org))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_sha1(hex: &str) -> [u8; 20] {
        core::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }

    #[test]
    fn all_141_catalogue_rows_parse() {
        let mut previous = "";
        let mut count = 0;
        let mut unknown_eeprom = 0;
        let mut eeprom_rows = 0;
        let mut nvram_rows = 0;
        let mut clockwise_rows = 0;
        let mut counterclockwise_rows = 0;
        let mut known_fps_rows = 0;
        for (sha1, fields) in TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .skip(1)
            .map(|line| line.split_once('\t').unwrap())
        {
            assert_eq!(sha1.len(), 40);
            assert!(
                sha1.bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            );
            assert!(sha1 > previous);
            let entry = parse_row(fields, sha1).expect("catalogue row parses");
            match entry.eeprom {
                None => unknown_eeprom += 1,
                Some(Eeprom::Microwire(_, _)) => eeprom_rows += 1,
                Some(Eeprom::None) => {}
            }
            if entry.geometry.banks[2].kind == super::super::BankKind::PersistentRam {
                nvram_rows += 1;
            }
            match entry.rotation {
                Rotation::None => {}
                Rotation::Cw90 => clockwise_rows += 1,
                Rotation::Ccw90 => counterclockwise_rows += 1,
            }
            if entry.frame_rate_hz.is_some() {
                known_fps_rows += 1;
            }
            previous = sha1;
            count += 1;
        }
        assert_eq!(count, 141);
        assert_eq!(unknown_eeprom, 12);
        assert_eq!(eeprom_rows, 2);
        assert_eq!(nvram_rows, 2);
        assert_eq!(clockwise_rows, 3);
        assert_eq!(counterclockwise_rows, 4);
        assert_eq!(known_fps_rows, 1);
    }

    #[test]
    fn catalogue_rejects_invalid_bank0_page_size() {
        let sha1 = "0000000000000000000000000000000000000000";
        for bad_row in [
            "id\ttitle\tlyx\t65536\t0\t0\t0\t0\tnone\tnone\tunknown\tunknown\tev\tconsensus",
            "id\ttitle\tlyx\t65536\t128\t0\t0\t0\tnone\tnone\tunknown\tunknown\tev\tconsensus",
            "id\ttitle\tlyx\t65536\t4096\t0\t0\t0\tnone\tnone\tunknown\tunknown\tev\tconsensus",
        ] {
            assert_eq!(parse_row(bad_row, sha1), None);
        }
        let valid_row =
            "id\ttitle\tlyx\t65536\t256\t0\t0\t0\tnone\tnone\tunknown\tunknown\tev\tconsensus";
        assert!(parse_row(valid_row, sha1).is_some());
    }

    #[test]
    fn catalogue_classifies_known_partial_and_unknown() {
        // Alpine Games: known AUDIN + 93C46 x16.
        let alpine = hex_to_sha1("fb71ad96f0730f88acd7d51eaa761e475a015d6c");
        assert!(
            matches!(classify_sha1(&alpine), CatalogueStatus::Known(e) if e.id == "mame:alpineg")
        );
        // Eye of the Beholder: known 8 KiB Bank-1 NVRAM.
        let eob = hex_to_sha1("c06fc630278f618b09388ebf05e4f131cb3b8794");
        assert!(matches!(
            classify_sha1(&eob),
            CatalogueStatus::Known(e)
                if e.id == "mame:eyebehol" && e.geometry.banks[2].capacity() == 8192
        ));
        // Klax (cw90) and NFL Football (ccw90).
        let klax = hex_to_sha1("a1d2dc0771f4a30e539ab3261a21cc71adc71550");
        assert!(
            matches!(classify_sha1(&klax), CatalogueStatus::Known(e) if e.rotation == Rotation::Cw90)
        );
        let nfl = hex_to_sha1("caea445bddcf75bcbe13920718279220d1acb869");
        assert!(
            matches!(classify_sha1(&nfl), CatalogueStatus::Known(e) if e.rotation == Rotation::Ccw90)
        );
        // Zaku: listed with explicit `unknown` EEPROM (U-2259).
        let zaku = hex_to_sha1("2723c29b4e00dd76402e9fc4dc50cb59b673b507");
        assert!(matches!(
            classify_sha1(&zaku),
            CatalogueStatus::KnownPartial(e) if e.id == "mame:zaku" && e.eeprom.is_none()
        ));
        // Unlisted digest -> Unknown (never fabricated).
        assert_eq!(classify_sha1(&[0xab; 20]), CatalogueStatus::Unknown);
    }
}
