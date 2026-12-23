// SPDX-License-Identifier: MPL-2.0
//! Mega Drive family console region, read from the game — the host rule
//! behind the automatic Region setting.
//!
//! # Used in
//!
//! Mega Drive, 32X, Mega-CD and 32X CD launches, desktop and headless. The
//! result is one of the three consoles that have a Mega-CD: Japan (domestic,
//! 60 Hz), USA (export, 60 Hz) and Europe (export, 50 Hz).
//!
//! # Overview
//!
//! A cartridge or disc does not set the console's region: that is board
//! wiring, and the software reads it from the version register. The host
//! picks the console before power-on, so it may look at what the game
//! declares. Nothing here reaches the emulated machine as data.
//!
//! # Behaviour
//!
//! 1. **Cartridge.** Read the territory field, `$1F0–$1FF`, in both of its
//!    conventions (`crates/top-cart/src/image.rs`, `Territories::parse`).
//! 2. **Disc.** Look at the security block first, because the console's own
//!    boot ROM compares it and refuses a disc of another region \[1\]. If it
//!    says nothing, read the territory field of the disc header, which has
//!    the cartridge layout.
//! 3. **Several territories.** Prefer USA, then Japan, then Europe. This is
//!    project policy: the 60 Hz consoles come first because a game that
//!    allows them was normally paced for them, and USA leads because it was
//!    the console used for every game before this rule existed.
//! 4. **Nothing usable.** `None`. The caller keeps the USA console. A field
//!    that declares only domestic PAL is in this group, because that console
//!    has no Mega-CD and no place in the three-way choice.
//!
//! ## Security block
//!
//! The block starts at disc offset `$200`. In the USA and Europe discs the
//! program enters it at the top and leaves it through a `BRA.W` whose opcode
//! is at block offset 8. The branch ends exactly at the end of the block, so
//! its span is the block's length:
//!
//! ```text
//! Region | Block length | BRA.W displacement at disc $20A
//! USA    | $584         | $057A
//! Europe | $56E         | $0564
//! ```
//!
//! Only that length is examined here. The block's contents are not in this
//! repository, not even as a hash, and the tests use synthetic sectors that
//! carry the branch and nothing else.
//!
//! # Known unknowns
//!
//! - [U-3440](../../../docs/unknowns/U-3440-mcd-japan-security-block.md):
//!   how to recognise the Japanese block. Such a disc is placed by its header.
//!
//! # References
//!
//! 1. Own reading of catalogued Mega-CD boot ROM images, by SHA-1:
//!    `f4f315ad…` (USA) and `f891e0ea…` (Europe). Each holds a reference
//!    block that opens with the branch above and a loop that compares
//!    `$2C2` words (USA) or `$2B7` words (Europe) with disc offset `$200`.
//!    Confidence: `verified` for these two images; `likely` for the other
//!    revisions of the same regions.
//! 2. Territory field: `crates/top-cart/src/lib.rs`, ROM header.

use top_cart::Territories;
use top_core::CdRegion;

const TERRITORY: std::ops::Range<usize> = 0x1f0..0x200;
const SECURITY: usize = 0x200;
/// Block offset of the branch that leaves the security block.
const EXIT: usize = 8;

/// The console for a game that declares `territories` (rule 3).
#[must_use]
pub fn preferred_region(territories: Territories) -> Option<CdRegion> {
    [
        (Territories::EXPORT_NTSC, CdRegion::Usa),
        (Territories::JAPAN, CdRegion::Japan),
        (Territories::EXPORT_PAL, CdRegion::Europe),
    ]
    .into_iter()
    .find_map(|(territory, region)| territories.contains(territory).then_some(region))
}

/// The console for a cartridge image, whole or its first bytes with the
/// file's length. `None` when it declares nothing usable (rule 4).
#[must_use]
pub fn cartridge_region(bytes: &[u8], len: u64) -> Option<CdRegion> {
    let header = top_cart::header_from_prefix(bytes, usize::try_from(len).ok()?)?;
    preferred_region(top_cart::Header::new(&header).territories()?)
}

/// The console for a Sega disc whose first data sector is `sector` (rule 2).
pub(crate) fn disc_region(sector: &[u8; 2048]) -> Option<CdRegion> {
    security_region(sector).or_else(|| preferred_region(Territories::parse(&sector[TERRITORY])?))
}

fn security_region(sector: &[u8; 2048]) -> Option<CdRegion> {
    let word = |at: usize| u16::from_be_bytes([sector[at], sector[at + 1]]);
    let exit = SECURITY + EXIT;
    // BRA.W counts from its extension word.
    match (word(exit) == 0x6000).then(|| EXIT + 2 + usize::from(word(exit + 2)))? {
        0x584 => Some(CdRegion::Usa),
        0x56e => Some(CdRegion::Europe),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sector(territory: &[u8], length: Option<u16>) -> [u8; 2048] {
        let mut sector = [0; 2048];
        sector[TERRITORY.start..][..territory.len()].copy_from_slice(territory);
        if let Some(length) = length {
            sector[0x208..0x20a].copy_from_slice(&0x6000u16.to_be_bytes());
            sector[0x20a..0x20c].copy_from_slice(&(length - 10).to_be_bytes());
        }
        sector
    }

    #[test]
    fn several_territories_prefer_usa_then_japan_then_europe() {
        for (field, expected) in [
            (&b"JUE"[..], Some(CdRegion::Usa)),
            (b"UE", Some(CdRegion::Usa)),
            (b"JE", Some(CdRegion::Japan)),
            (b"J", Some(CdRegion::Japan)),
            (b"E", Some(CdRegion::Europe)),
            (b"F", Some(CdRegion::Usa)),
            (b"4", Some(CdRegion::Usa)),
            (b"1", Some(CdRegion::Japan)),
            (b"8", Some(CdRegion::Europe)),
            // Domestic PAL alone, an empty field and other text.
            (b"2", None),
            (b"", None),
            (b"XYZ", None),
        ] {
            let mut rom = vec![0; 0x400];
            rom[0x100..0x104].copy_from_slice(b"SEGA");
            rom[TERRITORY.start..][..field.len()].copy_from_slice(field);
            assert_eq!(cartridge_region(&rom, 0x400), expected, "{field:?}");
        }
        assert_eq!(cartridge_region(&[], 0), None);
    }

    #[test]
    fn disc_security_block_comes_before_the_header() {
        for (territory, length, expected) in [
            (&b"J"[..], Some(0x584), Some(CdRegion::Usa)),
            (b"U", Some(0x56e), Some(CdRegion::Europe)),
            (b"", Some(0x584), Some(CdRegion::Usa)),
            // Another length says nothing, so the header decides.
            (b"J", Some(0x156), Some(CdRegion::Japan)),
            (b"E", Some(0x586), Some(CdRegion::Europe)),
            (b"E", None, Some(CdRegion::Europe)),
            (b"JUE", None, Some(CdRegion::Usa)),
            (b"", None, None),
        ] {
            assert_eq!(
                disc_region(&sector(territory, length)),
                expected,
                "{territory:?} {length:?}"
            );
        }
    }
}
