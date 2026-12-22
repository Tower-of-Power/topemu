// SPDX-License-Identifier: MPL-2.0
//! PC-FX boot record probe, board identity and bootability verdict (#703).
//!
//! # Boot record
//!
//! Sector numbers count from `INDEX 01` of a Mode 1 data track; offsets are
//! into the 2,048-byte user data; words are little-endian. The layout was
//! observed on three retail discs, two of them PC-FXGA discs
//! (`single-source (corpus)`).
//!
//! ```text
//! Sector 0   00  "PC-FX:Hu_CD-ROM", then a space and a copyright text
//! Sector 1   00  title, 32 bytes, NUL padded (Shift-JIS)
//!            20  u32  first program sector, from INDEX 01 (2 on all three)
//!            24  u32  program sector count
//!            28  u32  load address in main RAM
//!            2C  u32  entry address
//!            30  maker ID, 4 bytes
//! ```
//!
//! # Behaviour
//!
//! 1. **Selected track (project policy).** The first data track, in track
//!    order, whose sector 0 starts with the marker. It is not always the
//!    first data track: one retail disc carries the marker on its second.
//! 2. **Family and bootability are separate.** The marker alone makes a PC-FX
//!    disc. A record that cannot be loaded changes the verdict only, and the
//!    firmware still has the last word.
//! 3. **PC-FXGA titles** are listed by the SHA-256 of the two record sectors,
//!    never guessed from content (ADR-0037 §1). The key is the same for every
//!    container. A disc that is not listed is a console disc. The data-only
//!    second *N-nyuu* disc is not listed (U-1758).
//! 4. **Precedence.** No family silences another: a disc that also matches
//!    PC Engine CD or any other probe is reported as ambiguous.
//!
//! # Known unknowns
//!
//! - U-1721: how the console BIOS picks the boot track, and which record
//!   values it refuses.

use super::{Block, DiscError};
use sha2::{Digest, Sha256};
use top_core::pcfx::board::PCFX_RAM_SIZE;

const MARKER: &[u8] = b"PC-FX:Hu_CD-ROM";

/// SHA-256 of sectors 0 and 1 of the PC-FXGA retail discs: *Same Game FX* and
/// *N-nyuu* disc 1.
const FXGA_RECORDS: [[u8; 32]; 2] = [
    hex("88a20aae53df330cc46e09c3a275fffc7df479db10f4888c8a7375494e226737"),
    hex("8291397f873c4f28ddb0c9b58b2146e244fa4e0286bddd78d372c471740a5562"),
];

const fn hex(text: &str) -> [u8; 32] {
    const fn nibble(digit: u8) -> u8 {
        match digit {
            b'0'..=b'9' => digit - b'0',
            _ => digit - b'a' + 10,
        }
    }
    let text = text.as_bytes();
    assert!(text.len() == 64);
    let mut out = [0; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(text[2 * i]) << 4 | nibble(text[2 * i + 1]);
        i += 1;
    }
    out
}

/// Board a PC-FX disc is made for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBoard {
    Console,
    /// PC-FXGA only. No machine can be built for it yet.
    Fxga,
}

/// The fields of sector 1 of the boot record, as stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxBootRecord {
    /// Shift-JIS, NUL padded.
    pub title: [u8; 32],
    /// Counted from `INDEX 01` of the boot track.
    pub program_sector: u32,
    pub sector_count: u32,
    pub load_address: u32,
    pub entry: u32,
    pub maker: [u8; 4],
}

/// Why a boot record cannot be loaded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxRecordFault {
    /// The track ends before sector 1.
    Missing,
    EmptyProgram,
    ProgramOutsideTrack,
    LoadOutsideRam,
    EntryOutsideRam,
}

/// Whether the disc can be started. This is separate from recognizing it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBootVerdict {
    Bootable,
    /// The title needs the PC-FXGA board, which is not supported.
    UnsupportedFxga,
    Invalid(PcfxRecordFault),
}

/// What the probe found on a PC-FX disc.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxDisc {
    /// Number of the track that carries the boot record.
    pub track: u8,
    pub board: PcfxBoard,
    /// `None` when the track ends before sector 1.
    pub record: Option<PcfxBootRecord>,
    pub verdict: PcfxBootVerdict,
}

pub(super) fn probe(
    number: u8,
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
) -> Result<Option<PcfxDisc>, DiscError> {
    probe_with(&FXGA_RECORDS, number, blocks, read)
}

fn probe_with(
    fxga: &[[u8; 32]],
    number: u8,
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
) -> Result<Option<PcfxDisc>, DiscError> {
    if blocks == 0 {
        return Ok(None);
    }
    let header = read(0)?;
    if !header.starts_with(MARKER) {
        return Ok(None);
    }
    let mut disc = PcfxDisc {
        track: number,
        board: PcfxBoard::Console,
        record: None,
        verdict: PcfxBootVerdict::Invalid(PcfxRecordFault::Missing),
    };
    if blocks < 2 {
        return Ok(Some(disc));
    }
    let sector = read(1)?;
    let digest: [u8; 32] = Sha256::new()
        .chain_update(header)
        .chain_update(sector)
        .finalize()
        .into();
    let word = |at: usize| u32::from_le_bytes(sector[at..at + 4].try_into().unwrap());
    let record = PcfxBootRecord {
        title: sector[..32].try_into().unwrap(),
        program_sector: word(0x20),
        sector_count: word(0x24),
        load_address: word(0x28),
        entry: word(0x2c),
        maker: sector[0x30..0x34].try_into().unwrap(),
    };
    disc.record = Some(record);
    if fxga.contains(&digest) {
        disc.board = PcfxBoard::Fxga;
        disc.verdict = PcfxBootVerdict::UnsupportedFxga;
    } else {
        disc.verdict = match check(&record, blocks) {
            Ok(()) => PcfxBootVerdict::Bootable,
            Err(fault) => PcfxBootVerdict::Invalid(fault),
        };
    }
    Ok(Some(disc))
}

fn check(record: &PcfxBootRecord, blocks: u32) -> Result<(), PcfxRecordFault> {
    const RAM: u64 = PCFX_RAM_SIZE as u64;
    if record.sector_count == 0 {
        return Err(PcfxRecordFault::EmptyProgram);
    }
    if u64::from(record.program_sector) + u64::from(record.sector_count) > u64::from(blocks) {
        return Err(PcfxRecordFault::ProgramOutsideTrack);
    }
    if u64::from(record.load_address) + u64::from(record.sector_count) * 2048 > RAM {
        return Err(PcfxRecordFault::LoadOutsideRam);
    }
    if u64::from(record.entry) >= RAM {
        return Err(PcfxRecordFault::EntryOutsideRam);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sectors(words: [u32; 4]) -> [Block; 2] {
        let mut sectors = [[0; 2048]; 2];
        sectors[0][..MARKER.len()].copy_from_slice(MARKER);
        for (i, word) in words.into_iter().enumerate() {
            sectors[1][0x20 + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
        }
        sectors
    }

    fn run(sectors: &[Block; 2], blocks: u32, fxga: &[[u8; 32]]) -> PcfxDisc {
        probe_with(fxga, 2, blocks, &mut |lba| Ok(sectors[lba as usize]))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn verdict_is_separate_from_recognition() {
        use PcfxRecordFault::*;
        for (words, expected) in [
            ([2, 8, 0x8000, 0x8000], None),
            ([2, 0, 0x8000, 0x8000], Some(EmptyProgram)),
            ([2, 9, 0x8000, 0x8000], Some(ProgramOutsideTrack)),
            ([u32::MAX, 8, 0x8000, 0x8000], Some(ProgramOutsideTrack)),
            ([2, 8, 0x1F_C001, 0x8000], Some(LoadOutsideRam)),
            ([2, 8, 0x8000, 0x20_0000], Some(EntryOutsideRam)),
        ] {
            let disc = run(&sectors(words), 10, &[]);
            assert_eq!((disc.track, disc.board), (2, PcfxBoard::Console));
            assert_eq!(
                disc.verdict,
                expected.map_or(PcfxBootVerdict::Bootable, PcfxBootVerdict::Invalid)
            );
        }
        let short = run(&sectors([2, 8, 0x8000, 0x8000]), 1, &[]);
        assert_eq!(short.record, None);
        assert_eq!(short.verdict, PcfxBootVerdict::Invalid(Missing));
    }

    #[test]
    fn a_listed_record_digest_selects_the_fxga_board() {
        let sectors = sectors([2, 8, 0x8000, 0x8000]);
        let digest: [u8; 32] = Sha256::digest(sectors.as_flattened()).into();
        let disc = run(&sectors, 10, &[digest]);
        assert_eq!(disc.board, PcfxBoard::Fxga);
        assert_eq!(disc.verdict, PcfxBootVerdict::UnsupportedFxga);
        assert_eq!(hex(&"0f".repeat(32)), [15; 32]);
    }
}
