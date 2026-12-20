// SPDX-License-Identifier: MPL-2.0
use super::{Eeprom, EepromChip, EepromOrg, Format, Geometry, Rotation};

const TABLE: &str = include_str!("catalogue.tsv");

/// Reviewed hardware facts for one complete image digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub sha1: &'static str,
    pub format: Format,
    pub size: usize,
    pub geometry: Geometry,
    /// Absent when the table has no verified EEPROM fact.
    pub eeprom: Option<Eeprom>,
    pub rotation: Rotation,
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

pub(super) fn hex_sha1(sha1: &[u8; 20]) -> [u8; 40] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = [0; 40];
    for (&byte, digits) in sha1.iter().zip(result.chunks_exact_mut(2)) {
        digits[0] = HEX[usize::from(byte >> 4)];
        digits[1] = HEX[usize::from(byte & 15)];
    }
    result
}

fn parse_row(fields: &str, sha1: &'static str) -> Option<CatalogueEntry> {
    let mut fields = fields.split('\t').skip(2); // ID and title.
    let format = match fields.next()? {
        "lnx" => Format::Lnx,
        "lyx" => Format::Lyx,
        _ => return None,
    };
    let size = fields.next()?.parse().ok()?;
    let bank0 = fields.next()?.parse().ok()?;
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
    Some(CatalogueEntry {
        sha1,
        format,
        size,
        geometry: Geometry::legacy(bank0, bank1, audin),
        eeprom,
        rotation,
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

    #[test]
    fn all_141_catalogue_rows_parse() {
        let mut previous = "";
        let mut count = 0;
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
            assert!(parse_row(fields, sha1).is_some());
            previous = sha1;
            count += 1;
        }
        assert_eq!(count, 141);
    }
}
