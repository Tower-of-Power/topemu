// SPDX-License-Identifier: MPL-2.0
//! The files on a PlayStation memory card, for a host that lists them. The
//! console does not use this module: its programs read the card themselves.
//!
//! # Overview
//!
//! A card has 16 blocks of 64 frames. The first block is the directory and the
//! others hold files of one or more blocks \[1]. All of it is `doc (psx-spx)`
//! unless a line says otherwise.
//!
//! | Frame | Holds |
//! |---|---|
//! | 0 | `MC` on a formatted card |
//! | 1..=15 | the use of block 1..=15 |
//!
//! | Byte of a directory frame | Holds |
//! |---|---|
//! | `0x00` | `0x51` first block of a file, `0x52` middle, `0x53` last; `0xa0`..=`0xa3` free |
//! | `0x08`, 2 bytes | the next block of the file, minus 1; `0xffff` for the last |
//! | `0x0a`, 21 bytes | name, ASCII, ends with 0 |
//! | `0x7f` | the exclusive or of the others |
//!
//! The first frame of a file has `SC`, and at byte 4 a title of 64 bytes in
//! Shift JIS.
//!
//! # Behaviour and quirks
//!
//! 1. A block is free only if its frame says so with a right checksum. A
//!    damaged frame counts as used and names no file (`inferred`).
//! 2. The size of a file is the length of its chain of blocks. A chain that
//!    comes back to a block, or goes to one that is free, ends there
//!    (`inferred`).
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards" (memory card data format),
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/>. Community
//!    specification.

use crate::card::{CARD_LEN, FRAME_LEN};

/// Blocks that hold files.
pub const FILE_BLOCKS: u8 = 15;
const BLOCK_LEN: usize = CARD_LEN / 16;
const NEXT: usize = 0x08;
const NAME: core::ops::Range<usize> = 0x0a..0x1f;
const TITLE: core::ops::Range<usize> = 0x04..0x44;

/// One file of a card.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardFile<'a> {
    /// Its name in the directory, without the end mark.
    pub name: &'a [u8],
    /// Shift JIS, without the end mark. Empty if the file has no title frame.
    pub title: &'a [u8],
    pub blocks: u8,
}

/// The use of the block, if the directory frame is sound.
fn state(card: &[u8; CARD_LEN], block: u8) -> Option<(u8, &[u8])> {
    let frame = &card[usize::from(block) * FRAME_LEN..][..FRAME_LEN];
    let sum = frame.iter().fold(0, |sum, byte| sum ^ byte);
    (sum == 0 && frame[1..4] == [0; 3]).then_some((frame[0], frame))
}

fn until_zero(text: &[u8]) -> &[u8] {
    text.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// The program of the console formatted this card.
#[must_use]
pub fn is_formatted(card: &[u8; CARD_LEN]) -> bool {
    card.starts_with(b"MC")
}

/// Blocks that a new file can have.
#[must_use]
pub fn free_blocks(card: &[u8; CARD_LEN]) -> u8 {
    let free = |&block: &u8| matches!(state(card, block), Some((0xa0..=0xa3, _)));
    let count = (1..=FILE_BLOCKS).filter(free).count();
    u8::try_from(count).unwrap_or(FILE_BLOCKS)
}

/// The files in the order of their first blocks.
pub fn files(card: &[u8; CARD_LEN]) -> impl Iterator<Item = CardFile<'_>> {
    (1..=FILE_BLOCKS).filter_map(|first| {
        let (0x51, frame) = state(card, first)? else {
            return None;
        };
        let start = &card[usize::from(first) * BLOCK_LEN..];
        let title = if start.starts_with(b"SC") {
            until_zero(&start[TITLE])
        } else {
            &[]
        };
        Some(CardFile {
            name: until_zero(&frame[NAME]),
            title,
            blocks: chain(card, frame),
        })
    })
}

/// The number of blocks from the one with this directory frame on.
fn chain<'a>(card: &'a [u8; CARD_LEN], mut frame: &'a [u8]) -> u8 {
    let mut blocks = 1;
    let mut seen = 0_u16;
    while blocks < FILE_BLOCKS {
        let next = u16::from_le_bytes([frame[NEXT], frame[NEXT + 1]]);
        let Some(block) = u8::try_from(next)
            .ok()
            .filter(|&next| next < FILE_BLOCKS && (seen >> next) & 1 == 0)
        else {
            break;
        };
        seen |= 1 << block;
        let Some((0x52 | 0x53, following)) = state(card, block + 1) else {
            break;
        };
        frame = following;
        blocks += 1;
    }
    blocks
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{boxed::Box, vec, vec::Vec};

    use super::*;

    fn filled(byte: u8) -> Box<[u8; CARD_LEN]> {
        vec![byte; CARD_LEN].into_boxed_slice().try_into().unwrap()
    }

    fn seal(card: &mut [u8; CARD_LEN], frame: usize) {
        let frame = &mut card[frame * FRAME_LEN..][..FRAME_LEN];
        frame[FRAME_LEN - 1] = frame[..FRAME_LEN - 1]
            .iter()
            .fold(0, |sum, byte| sum ^ byte);
    }

    fn entry(card: &mut [u8; CARD_LEN], block: usize, state: u8, next: u16, name: &[u8]) {
        let frame = &mut card[block * FRAME_LEN..][..FRAME_LEN];
        frame.fill(0);
        frame[0] = state;
        frame[NEXT..NEXT + 2].copy_from_slice(&next.to_le_bytes());
        frame[NAME.start..NAME.start + name.len()].copy_from_slice(name);
        seal(card, block);
    }

    fn formatted() -> Box<[u8; CARD_LEN]> {
        let mut card = filled(0);
        card[..2].copy_from_slice(b"MC");
        seal(&mut card, 0);
        for block in 1..=15 {
            entry(&mut card, block, 0xa0, 0xffff, b"");
        }
        card
    }

    fn title(card: &mut [u8; CARD_LEN], block: usize, title: &[u8]) {
        let start = block * BLOCK_LEN;
        card[start..start + 2].copy_from_slice(b"SC");
        card[start + 4..][..title.len()].copy_from_slice(title);
    }

    #[test]
    fn a_new_card_and_a_formatted_one_are_told_apart() {
        let new = filled(0);
        assert!(!is_formatted(&new));
        assert_eq!(files(&new).count(), 0);
        let card = formatted();
        assert!(is_formatted(&card));
        assert_eq!((files(&card).count(), free_blocks(&card)), (0, 15));
    }

    #[test]
    fn a_file_has_its_title_and_the_blocks_of_its_chain() {
        let mut card = formatted();
        entry(&mut card, 2, 0x51, 4, b"ONE");
        entry(&mut card, 5, 0x52, 2, b"");
        entry(&mut card, 3, 0x53, 0xffff, b"");
        title(&mut card, 2, b"First");
        entry(&mut card, 7, 0x51, 0xffff, b"ABCDEFGHIJKLMNOPQRSTU");
        entry(&mut card, 8, 0xa1, 0xffff, b"GONE");
        let found: Vec<_> = files(&card).collect();
        assert_eq!(
            found,
            [
                CardFile {
                    name: b"ONE",
                    title: b"First",
                    blocks: 3
                },
                CardFile {
                    name: b"ABCDEFGHIJKLMNOPQRSTU",
                    title: b"",
                    blocks: 1
                },
            ]
        );
        assert_eq!(free_blocks(&card), 11);
    }

    /// Quirks 1 and 2.
    #[test]
    fn damage_ends_a_file_and_frees_nothing() {
        let mut card = formatted();
        entry(&mut card, 1, 0x51, 1, b"LOOP");
        entry(&mut card, 2, 0x52, 1, b"");
        entry(&mut card, 3, 0x51, 9, b"TO FREE");
        entry(&mut card, 4, 0x51, 0xffff, b"BAD SUM");
        card[4 * FRAME_LEN + 0x20] ^= 1;
        card[5 * FRAME_LEN + 0x20] ^= 1;
        entry(&mut card, 6, 0x51, 15, b"PAST THE END");
        let found: Vec<_> = files(&card).map(|file| (file.name, file.blocks)).collect();
        assert_eq!(
            found,
            [
                (&b"LOOP"[..], 2),
                (&b"TO FREE"[..], 1),
                (&b"PAST THE END"[..], 1),
            ]
        );
        assert_eq!(free_blocks(&card), 9);
        // A state of four bytes with a right checksum.
        entry(&mut card, 9, 0x51, 0xffff, b"WIDE");
        card[9 * FRAME_LEN + 1] = 1;
        seal(&mut card, 9);
        assert_eq!(files(&card).count(), 3);
        // No contents make it fail.
        assert!(files(&filled(0xff)).next().is_none());
        assert_eq!(free_blocks(&filled(0xff)), 0);
    }
}
