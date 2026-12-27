// SPDX-License-Identifier: MPL-2.0
//! The files on a PlayStation memory card, for a host that lists, copies and
//! deletes them. The console does not use this module: its programs read the card
//! themselves.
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
//! | 16..=35 | 4 bytes each: the sector that a spare one stands in for, or all ones |
//!
//! | Byte of a directory frame | Holds |
//! |---|---|
//! | `0x00` | `0x51` first block of a file, `0x52` middle, `0x53` last; `0xa0`..=`0xa3` free |
//! | `0x04`, 4 bytes | length in bytes in the first entry, little endian |
//! | `0x08`, 2 bytes | the next block of the file, minus 1; `0xffff` for the last |
//! | `0x0a`, 21 bytes | name, ASCII, ends with 0 |
//! | `0x7f` | the exclusive or of the others |
//!
//! The first frame of a file has `SC`, an icon flag at byte 2, a 64-byte
//! Shift JIS title at byte 4 and 16 little-endian palette words at byte 96.
//!
//! Whole-card images contain exactly one 128 KiB card after an optional
//! header (\[3], `doc (psx-spx)`, single source for the wrappers).
//!
//! | File format | Initial bytes | Card offset |
//! |---|---|---|
//! | Raw (including MCR and MCD) | Card data | 0 |
//! | Connectix Virtual Game Station (MEM) | `VgsM` | 64 |
//! | PlayStation Magazine (PSX) | `PSV` | 256 |
//! | InterAct DexDrive (GME) | `123-456-STD` then zero | 3904 |
//!
//! # Behaviour and quirks
//!
//! 1. A block is free only if its frame says so with a right checksum. A
//!    damaged frame counts as used and names no file (`inferred`).
//! 2. The size of a file is the length of its chain of blocks. A chain that
//!    comes back to a block, or goes to one that is free, ends there
//!    (`inferred`).
//! 3. Damage can give two files the same block. Deleting one of them would free
//!    a block of the other, so neither is deleted or copied (`inferred`).
//! 4. A sector with a stand-in has its contents in frames 36 to 55. No file is
//!    copied from or to such a card, instead of copying the broken sector.
//! 5. Deleting a file changes the states `0x51`, `0x52` and `0x53` to `0xa1`,
//!    `0xa2` and `0xa3`, and nothing else.
//! 6. Flags `0x11` through `0x13` select one to three consecutive icon
//!    frames after the title. Each holds 16 rows of 16 four-bit indices,
//!    left pixel in the low nibble. Preserve all colour bits so transparent
//!    zero and opaque black (`0x8000`) stay distinct \[1]\[2] (high confidence).
//! 7. Raw export includes the title and icons, then all remaining bytes in
//!    chain order. Require matching block roles and declared length as well
//!    as a complete, exclusive chain with no stand-ins. This is a host
//!    integrity check. Browsing can still show a damaged file's header.
//! 8. Import by signature and length, independent of the file name. Use the
//!    card itself even when the directory copy in a DexDrive header differs
//!    \[3]. Accept the `MC` mark or a new, zero-filled card. Keep damaged
//!    entries and unused frames intact. Refuse single saves and images with
//!    missing or extra blocks (host policy, ADR-0070 §2.6 and B6).
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards" (memory card data format),
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/>. Community
//!    specification.
//! 2. `psx-spx`, "Graphics Processing Unit (GPU)", texture formats,
//!    <https://psx-spx.consoledev.net/graphicsprocessingunitgpu/>.
//!    See also `top-psx-gpu/src/cache.rs:70-99` for four-bit fetch order.
//! 3. `psx-spx`, "Memory Card Data Format" and "Memory Card Images",
//!    `psx-spx/psx-spx.github.io@6d7d1bc106a7e0b616b0330fe58401ab1ba57f0f:docs/controllersandmemorycards.md:2454-2471,2607-2662`.

use crate::card::{CARD_LEN, FRAME_LEN};

/// Blocks that hold files.
pub const FILE_BLOCKS: u8 = 15;
const BLOCK_LEN: usize = CARD_LEN / 16;
const NEXT: usize = 0x08;
/// The next block of the last one.
const LAST: u16 = 0xffff;
/// The frames that name the sectors with a stand-in.
const STAND_INS: core::ops::Range<usize> = 16..36;
const NAME: core::ops::Range<usize> = 0x0a..0x1f;
const TITLE: core::ops::Range<usize> = 0x04..0x44;
const DEXDRIVE_HEADER: usize = 0xf40;

/// Largest supported whole-card file, including its wrapper.
pub const MAX_IMAGE_LEN: usize = DEXDRIVE_HEADER + CARD_LEN;

/// Borrow the original card bytes from a complete image (note 8).
/// Recognition does not guarantee that every save on the card is sound.
#[must_use]
pub fn import_image(file: &[u8]) -> Option<&[u8; CARD_LEN]> {
    let offset = if file.starts_with(b"123-456-STD\0") {
        DEXDRIVE_HEADER
    } else if file.starts_with(b"VgsM") {
        64
    } else if file.starts_with(b"PSV") {
        256
    } else {
        0
    };
    let card: &[u8; CARD_LEN] = file.get(offset..)?.try_into().ok()?;
    (is_formatted(card) || card.iter().all(|&byte| byte == 0)).then_some(card)
}

/// One file of a card.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardFile<'a> {
    /// Its first block, and its name in the directory without the end mark.
    pub key: FileKey<'a>,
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
            key: FileKey {
                block: first,
                name: until_zero(&frame[NAME]),
            },
            title,
            blocks: u8::try_from(chain(card, first, frame).len).unwrap_or(FILE_BLOCKS),
        })
    })
}

/// Decode the icon frames of a first block in display order. A missing
/// title or an unknown flag leaves the file without an icon (quirk 6).
pub fn icon_frames(card: &[u8; CARD_LEN], first: u8) -> impl Iterator<Item = [u16; 256]> + '_ {
    let start = usize::from(first) * BLOCK_LEN;
    let data = card.get(start..start + BLOCK_LEN).unwrap_or_default();
    let count = match data {
        [b'S', b'C', flag @ 0x11..=0x13, ..] if first != 0 => usize::from(*flag & 3),
        _ => 0,
    };
    data.chunks_exact(FRAME_LEN)
        .skip(1)
        .take(count)
        .map(move |frame| {
            core::array::from_fn(|pixel| {
                let index = (frame[pixel / 2] >> (4 * (pixel % 2))) & 15;
                let offset = 96 + 2 * usize::from(index);
                u16::from_le_bytes([data[offset], data[offset + 1]])
            })
        })
}

/// The blocks of a file, in order.
struct Chain {
    blocks: [u8; FILE_BLOCKS as usize],
    len: usize,
    /// It ends with the mark for the last block, not at damage.
    whole: bool,
}

impl Chain {
    fn blocks(&self) -> &[u8] {
        &self.blocks[..self.len]
    }
}

/// The blocks of the file whose first one is `first`, with that directory frame.
fn chain<'a>(card: &'a [u8; CARD_LEN], first: u8, mut frame: &'a [u8]) -> Chain {
    let mut chain = Chain {
        blocks: [first; FILE_BLOCKS as usize],
        len: 1,
        whole: false,
    };
    loop {
        let next = u16::from_le_bytes([frame[NEXT], frame[NEXT + 1]]);
        if next == LAST {
            chain.whole = true;
            return chain;
        }
        let following = u8::try_from(next)
            .ok()
            .filter(|&next| next < FILE_BLOCKS && !chain.blocks().contains(&(next + 1)))
            .and_then(|next| Some((next + 1, state(card, next + 1)?)));
        let Some((block, (0x52 | 0x53, following))) = following else {
            return chain;
        };
        chain.blocks[chain.len] = block;
        chain.len += 1;
        frame = following;
    }
}

/// Which file of a card is meant: its first block and its name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileKey<'a> {
    pub block: u8,
    pub name: &'a [u8],
}

/// Why a file is not removed or copied. The cards are as before.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// The card does not have the file.
    Missing,
    /// The file is not whole, or a sector of the card has a stand-in.
    Damaged,
    /// The target has a file with this name.
    Exists,
    /// The target is a new card.
    Unformatted,
    /// The target does not have the blocks.
    Full { needed: u8, free: u8 },
}

/// The directory frame of a file and its blocks, if no other file has one of them
/// (quirk 3).
fn find<'a>(card: &'a [u8; CARD_LEN], key: FileKey<'_>) -> Result<(&'a [u8], Chain), EditError> {
    let first = (1..=FILE_BLOCKS).contains(&key.block);
    let found = first.then(|| state(card, key.block)).flatten();
    let Some((0x51, frame)) = found.filter(|(_, frame)| until_zero(&frame[NAME]) == key.name)
    else {
        return Err(EditError::Missing);
    };
    let own = chain(card, key.block, frame);
    let shared = (1..=FILE_BLOCKS)
        .filter(|&other| other != key.block)
        .any(|other| {
            let Some((0x51, frame)) = state(card, other) else {
                return false;
            };
            let blocks = chain(card, other, frame);
            blocks
                .blocks()
                .iter()
                .any(|block| own.blocks().contains(block))
        });
    if shared {
        return Err(EditError::Damaged);
    }
    Ok((frame, own))
}

/// The card has a stand-in for a broken sector (quirk 4).
fn has_stand_ins(card: &[u8; CARD_LEN]) -> bool {
    let frames = &card[STAND_INS.start * FRAME_LEN..STAND_INS.end * FRAME_LEN];
    frames.chunks_exact(FRAME_LEN).any(|frame| {
        let sector = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
        usize::try_from(sector)
            .is_ok_and(|sector| (BLOCK_LEN / FRAME_LEN..CARD_LEN / FRAME_LEN).contains(&sector))
    })
}

/// Borrow the blocks of a file for raw export, or refuse the entire file
/// when its directory cannot establish the exact contents (quirk 7).
#[must_use]
pub fn export_blocks<'a>(
    card: &'a [u8; CARD_LEN],
    key: FileKey<'_>,
) -> Option<impl Iterator<Item = &'a [u8]>> {
    let (frame, chain) = find(card, key).ok()?;
    let size = u32::from_le_bytes(frame[4..8].try_into().ok()?);
    if !is_formatted(card)
        || !chain.whole
        || has_stand_ins(card)
        || usize::try_from(size).ok()? != chain.len * BLOCK_LEN
    {
        return None;
    }
    for (index, &block) in chain.blocks().iter().enumerate().skip(1) {
        let expected = if index + 1 == chain.len { 0x53 } else { 0x52 };
        if card[usize::from(block) * FRAME_LEN] != expected {
            return None;
        }
    }
    Some(chain.blocks.into_iter().take(chain.len).map(move |block| {
        let start = usize::from(block) * BLOCK_LEN;
        &card[start..start + BLOCK_LEN]
    }))
}

fn seal(card: &mut [u8; CARD_LEN], block: u8) {
    let frame = &mut card[usize::from(block) * FRAME_LEN..][..FRAME_LEN];
    let (rest, sum) = frame.split_at_mut(FRAME_LEN - 1);
    sum[0] = rest.iter().fold(0, |sum, byte| sum ^ byte);
}

/// Frees the blocks of a file. As on the console, its name and contents stay
/// until another file takes the blocks.
///
/// # Errors
/// Refuses a file that is not there, and one that shares a block with another.
pub fn remove(card: &mut [u8; CARD_LEN], key: FileKey<'_>) -> Result<(), EditError> {
    let (_, chain) = find(card, key)?;
    for &block in chain.blocks() {
        // 0x51, 0x52 and 0x53 become 0xa1, 0xa2 and 0xa3.
        let state = &mut card[usize::from(block) * FRAME_LEN];
        *state = 0xa0 | (*state & 0x0f);
        seal(card, block);
    }
    Ok(())
}

/// Puts a copy of a file into free blocks of another card.
///
/// # Errors
/// Refuses a file that is not there or not whole, a card with stand-ins for
/// broken sectors, and a target that is new, full, or has a file of this name.
pub fn copy(
    from: &[u8; CARD_LEN],
    key: FileKey<'_>,
    to: &mut [u8; CARD_LEN],
) -> Result<(), EditError> {
    let (frame, chain) = find(from, key)?;
    if !is_formatted(to) {
        return Err(EditError::Unformatted);
    }
    if !chain.whole || has_stand_ins(from) || has_stand_ins(to) {
        return Err(EditError::Damaged);
    }
    if files(to).any(|file| file.key.name == key.name) {
        return Err(EditError::Exists);
    }
    let is_free = |&block: &u8| matches!(state(to, block), Some((0xa0..=0xa3, _)));
    let mut targets = [0; FILE_BLOCKS as usize];
    let mut free = 0;
    for block in (1..=FILE_BLOCKS).filter(is_free) {
        targets[free] = block;
        free += 1;
    }
    let count = chain.len;
    if free < count {
        let blocks = |count| u8::try_from(count).unwrap_or(FILE_BLOCKS);
        return Err(EditError::Full {
            needed: blocks(count),
            free: blocks(free),
        });
    }
    for (place, (&source, &target)) in chain.blocks().iter().zip(&targets).enumerate() {
        let entry = &mut to[usize::from(target) * FRAME_LEN..][..FRAME_LEN];
        entry.fill(0);
        if place == 0 {
            entry.copy_from_slice(frame);
        }
        let last = place + 1 == count;
        entry[0] = match place {
            0 => 0x51,
            _ if last => 0x53,
            _ => 0x52,
        };
        let next = if last {
            LAST
        } else {
            u16::from(targets[place + 1] - 1)
        };
        entry[NEXT..NEXT + 2].copy_from_slice(&next.to_le_bytes());
        seal(to, target);
        let [source, target] = [source, target].map(|block| usize::from(block) * BLOCK_LEN);
        to[target..target + BLOCK_LEN].copy_from_slice(&from[source..source + BLOCK_LEN]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{boxed::Box, vec, vec::Vec};

    use super::*;

    fn filled(byte: u8) -> Box<[u8; CARD_LEN]> {
        vec![byte; CARD_LEN].into_boxed_slice().try_into().unwrap()
    }

    fn key(block: u8, name: &[u8]) -> FileKey<'_> {
        FileKey { block, name }
    }

    fn entry(card: &mut [u8; CARD_LEN], block: u8, state: u8, next: u16, name: &[u8]) {
        let frame = &mut card[usize::from(block) * FRAME_LEN..][..FRAME_LEN];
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

    /// Note 8, single-source wrapper offsets from psx-spx. Deliberately
    /// leave the directory copies in the outer header inconsistent.
    #[test]
    fn whole_card_import_preserves_every_frame_in_each_container() {
        let mut card = with_three_blocks();
        card[4 * FRAME_LEN + 1] ^= 1;
        card[CARD_LEN - 1] = 0x81;
        let formats: [(&[u8], usize); 4] = [
            (b"", 0),
            (b"VgsM", 64),
            (b"PSV", 256),
            (b"123-456-STD\0", 3904),
        ];
        for (signature, offset) in formats {
            let mut file = vec![0x5a; offset];
            file[..signature.len()].copy_from_slice(signature);
            file.extend_from_slice(&*card);
            let image = import_image(&file).unwrap();
            assert_eq!(image, &*card);
            assert_eq!(files(image).next().unwrap().blocks, 3);
            assert!(import_image(&file[..file.len() - 1]).is_none());
            file.push(0);
            assert!(import_image(&file).is_none());
            if offset != 0 {
                file[signature.len() - 1] ^= 1;
                assert!(import_image(&file[..offset + CARD_LEN]).is_none());
            }
        }
    }

    #[test]
    fn whole_card_import_recognises_blank_cards_and_rejects_unrelated_data() {
        let mut blank = vec![0; CARD_LEN];
        assert!(import_image(&blank).is_some());
        blank[CARD_LEN - 1] = 1;
        assert!(import_image(&blank).is_none());
        let mut file = vec![0; 64];
        file[..4].copy_from_slice(b"VgsM");
        file.extend_from_slice(&blank);
        assert!(import_image(&file).is_none());
        file[64..66].copy_from_slice(b"MC");
        assert!(import_image(&file[..CARD_LEN]).is_none());
        file[..4].copy_from_slice(b"PSV\0");
        assert!(import_image(&file).is_none());
        assert!(import_image(b"123-456-STD\0").is_none());
        assert!(import_image(&[]).is_none());
        assert!(import_image(&formatted()[..BLOCK_LEN]).is_none());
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
                    key: key(2, b"ONE"),
                    title: b"First",
                    blocks: 3
                },
                CardFile {
                    key: key(7, b"ABCDEFGHIJKLMNOPQRSTU"),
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
        let found: Vec<_> = files(&card)
            .map(|file| (file.key.name, file.blocks))
            .collect();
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

    /// A file of three blocks that are not in order, each with contents of its own.
    fn with_three_blocks() -> Box<[u8; CARD_LEN]> {
        let mut card = formatted();
        entry(&mut card, 2, 0x51, 4, b"ONE");
        entry(&mut card, 5, 0x52, 2, b"");
        entry(&mut card, 3, 0x53, 0xffff, b"");
        for (block, byte) in [(2, 1), (5, 2), (3, 3)] {
            card[block * BLOCK_LEN..][..BLOCK_LEN].fill(byte);
        }
        title(&mut card, 2, b"First\0");
        card
    }

    #[test]
    fn card_icons_use_the_title_palette_and_low_nibble_first() {
        let mut card = formatted();
        title(&mut card, 15, b"Icon");
        let start = 15 * BLOCK_LEN;
        card[start + 98..start + 100].copy_from_slice(&0x8000_u16.to_le_bytes());
        card[start + 126..start + 128].copy_from_slice(&0x1234_u16.to_le_bytes());
        card[start + FRAME_LEN] = 0xf1;
        card[start + 2 * FRAME_LEN + 8] = 0x0f;
        card[start + 4 * FRAME_LEN - 1] = 0x10;
        for (flag, count) in [(0, 0), (0x11, 1), (0x12, 2), (0x13, 3), (0x14, 0)] {
            card[start + 2] = flag;
            assert_eq!(icon_frames(&card, 15).count(), count);
        }
        card[start + 2] = 0x13;
        let frames: Vec<_> = icon_frames(&card, 15).collect();
        assert_eq!(frames[0][..3], [0x8000, 0x1234, 0]);
        assert_eq!(frames[1][16], 0x1234);
        assert_eq!(frames[2][255], 0x8000);
        card[start] = 0;
        for block in [0, 15, 16, u8::MAX] {
            assert_eq!(icon_frames(&card, block).count(), 0);
        }
    }

    #[test]
    fn card_export_follows_the_chain_and_refuses_ambiguous_data() {
        let mut card = with_three_blocks();
        let file = key(2, b"ONE");
        // The three blocks need a matching byte count for export.
        assert!(export_blocks(&card, file).is_none());
        card[2 * FRAME_LEN + 4..][..4].copy_from_slice(&0x6000_u32.to_le_bytes());
        seal(&mut card, 2);
        let blocks: Vec<_> = export_blocks(&card, file).unwrap().collect();
        for (bytes, block) in blocks.iter().zip([2, 5, 3]) {
            assert_eq!(*bytes, &card[block * BLOCK_LEN..][..BLOCK_LEN]);
        }
        assert_eq!(blocks.len(), 3);
        assert!(export_blocks(&card, key(2, b"OTHER")).is_none());

        for (block, state, next) in [
            (5, 0x53, 2),      // premature last block
            (3, 0x52, 0xffff), // missing last block
            (3, 0x53, 1),      // cycle
            (7, 0x51, 4),      // another chain shares block 5
        ] {
            let mut damaged = card.clone();
            entry(&mut damaged, block, state, next, b"");
            assert!(export_blocks(&damaged, file).is_none());
        }
        let mut damaged = card.clone();
        damaged[5 * FRAME_LEN + 127] ^= 1;
        assert!(export_blocks(&damaged, file).is_none());
        card[16 * FRAME_LEN..][..4].copy_from_slice(&0x140_u32.to_le_bytes());
        assert!(export_blocks(&card, file).is_none());
    }

    #[test]
    fn a_file_goes_into_the_free_blocks_of_another_card() {
        let from = with_three_blocks();
        let mut to = formatted();
        entry(&mut to, 1, 0x51, 0xffff, b"HERE");
        entry(&mut to, 3, 0x51, 0xffff, b"THERE");
        copy(&from, key(2, b"ONE"), &mut to).unwrap();
        let found: Vec<_> = files(&to).map(|file| (file.key, file.blocks)).collect();
        assert_eq!(
            found,
            [
                (key(1, b"HERE"), 1),
                (key(2, b"ONE"), 3),
                (key(3, b"THERE"), 1)
            ]
        );
        assert_eq!(files(&to).nth(1).unwrap().title, b"First");
        for (source, target) in [(2, 2), (5, 4), (3, 5)] {
            let [source, target] = [source, target].map(|block| block * BLOCK_LEN);
            assert_eq!(
                from[source..source + BLOCK_LEN],
                to[target..target + BLOCK_LEN]
            );
        }
        assert_eq!(free_blocks(&to), 10);

        // And again: the name is there.
        let before = to.clone();
        let again = copy(&from, key(2, b"ONE"), &mut to);
        assert_eq!(again, Err(EditError::Exists));
        assert_eq!(to, before);
    }

    #[test]
    fn a_deleted_file_frees_its_blocks_and_no_others() {
        let mut card = with_three_blocks();
        entry(&mut card, 4, 0x51, 0xffff, b"TWO");
        let before = card.clone();
        assert_eq!(remove(&mut card, key(2, b"TWO")), Err(EditError::Missing));
        assert_eq!(remove(&mut card, key(5, b"")), Err(EditError::Missing));
        assert_eq!(remove(&mut card, key(16, b"")), Err(EditError::Missing));
        assert_eq!(card, before);
        remove(&mut card, key(2, b"ONE")).unwrap();
        let names: Vec<_> = files(&card).map(|file| file.key.name).collect();
        assert_eq!(names, [b"TWO"]);
        assert_eq!(free_blocks(&card), 14);
        assert_eq!(
            [2, 5, 3].map(|block| card[block * FRAME_LEN]),
            [0xa1, 0xa2, 0xa3]
        );
        assert_eq!(card[BLOCK_LEN..], before[BLOCK_LEN..], "the contents stay");
    }

    /// Quirks 3 and 4, and what a target can refuse.
    #[test]
    fn a_copy_that_cannot_be_whole_changes_nothing() {
        let from = with_three_blocks();
        let refused = |from: &[u8; CARD_LEN], to: &[u8; CARD_LEN]| {
            let mut after = filled(0);
            after.copy_from_slice(to);
            let error = copy(from, key(2, b"ONE"), &mut after).unwrap_err();
            assert_eq!(*after, *to);
            error
        };
        assert_eq!(refused(&from, &filled(0)), EditError::Unformatted);
        let mut full = formatted();
        for block in 1..=13 {
            entry(&mut full, block, 0x51, 0xffff, &[b'A' + block]);
        }
        let short = EditError::Full { needed: 3, free: 2 };
        assert_eq!(refused(&from, &full), short);

        let mut spare = formatted();
        for frame in STAND_INS {
            spare[frame * FRAME_LEN..][..4].fill(0xff);
        }
        copy(&from, key(2, b"ONE"), &mut spare.clone()).unwrap();
        spare[20 * FRAME_LEN..][..4].copy_from_slice(&0x140_u32.to_le_bytes());
        assert_eq!(refused(&from, &spare), EditError::Damaged);

        let mut cut = from.clone();
        entry(&mut cut, 5, 0x52, 9, b"");
        assert_eq!(refused(&cut, &formatted()), EditError::Damaged);
        let mut crossed = from.clone();
        entry(&mut crossed, 7, 0x51, 4, b"OTHER");
        assert_eq!(refused(&crossed, &formatted()), EditError::Damaged);
        let removed = remove(&mut crossed, key(7, b"OTHER"));
        assert_eq!(removed, Err(EditError::Damaged));
    }
}
