// SPDX-License-Identifier: MPL-2.0
//! PC Engine CD signatures from the CD board spec, section 12 (PR #1587).

use super::{Block, DiscError};

const NEC_MARKER: &[u8] = b"PC Engine CD-ROM SYSTEM";
const GAMES_EXPRESS_MARKER: &[u8] = b"HACKER CD ROM SYSTEM";
const GAMES_EXPRESS_CRC32: [u32; 4] = [0xD7B4_7C06, 0x86AE_C522, 0xC8D1_B5EF, 0x0BDB_DE64];

/// Positive Games Express evidence at disc LBA 16 and, for the ISO form, 20.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamesExpressEvidence {
    HackerMarker,
    IsoAndSectorCrc,
}

/// PC Engine CD boot signatures, independent of the installed CD unit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PceCdEvidence {
    pub licensed: bool,
    pub games_express: Option<GamesExpressEvidence>,
}

pub(super) fn probe(
    number: u8,
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
) -> Result<PceCdEvidence, DiscError> {
    let licensed = blocks > 1 && read(1)?[32..].starts_with(NEC_MARKER);
    let mut evidence = PceCdEvidence {
        licensed,
        games_express: None,
    };
    if number != 1 || blocks <= 16 {
        return Ok(evidence);
    }
    let descriptor = read(16)?;
    evidence.games_express = if descriptor[8..].starts_with(GAMES_EXPRESS_MARKER) {
        Some(GamesExpressEvidence::HackerMarker)
    } else if blocks > 20
        && descriptor[1..].starts_with(b"CD001")
        && GAMES_EXPRESS_CRC32.contains(&crc32fast::hash(&read(20)?))
    {
        Some(GamesExpressEvidence::IsoAndSectorCrc)
    } else {
        None
    };
    Ok(evidence)
}
