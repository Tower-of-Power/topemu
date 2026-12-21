// SPDX-License-Identifier: MPL-2.0
//! PC Engine CD signatures from the CD board spec, section 12 (PR #1587).

use super::{Block, DiscError};

const NEC_MARKER: &[u8] = b"PC Engine CD-ROM SYSTEM";
const GAMES_EXPRESS_MARKER: &[u8] = b"HACKER CD ROM SYSTEM";
const GAMES_EXPRESS_CRC32: [u32; 4] = [0xD7B4_7C06, 0x86AE_C522, 0xC8D1_B5EF, 0x0BDB_DE64];

pub(super) fn matches(
    number: u8,
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
) -> Result<bool, DiscError> {
    if blocks > 1 && read(1)?[32..].starts_with(NEC_MARKER) {
        return Ok(true);
    }
    if number != 1 || blocks <= 16 {
        return Ok(false);
    }
    let descriptor = read(16)?;
    if descriptor[8..].starts_with(GAMES_EXPRESS_MARKER) {
        return Ok(true);
    }
    Ok(blocks > 20
        && descriptor[1..].starts_with(b"CD001")
        && GAMES_EXPRESS_CRC32.contains(&crc32fast::hash(&read(20)?)))
}
