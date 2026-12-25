// SPDX-License-Identifier: MPL-2.0
//! Colour packs of the `VBoyColor` project (`.vbcp`), read as they are
//! (ADR-0043, amendment "Foreign pack formats").
//!
//! # Overview
//!
//! A pack gives colours to the pixels of a game's characters. It names a
//! character by a hash of its 16 bytes and holds no graphics. Which rule wins
//! for a dot is in [`super::repaint`]. This text describes the file. It was
//! written from the format's documentation and source \[1], and none of that
//! code is here.
//!
//! # File layout
//!
//! Every integer is little-endian, and nothing is aligned.
//!
//! A **hash** is 32-bit FNV-1a (start 2,166,136,261, factor 16,777,619) of the
//! character's 16 bytes in memory order: row 0 first, the low byte of a row
//! first.
//!
//! A **paint** is 200 bytes: a 64-bit mask, then 64 colours of red, green and
//! blue. Pixel `row * 8 + column` has bit `row * 8 + column` of the mask set if
//! it has a colour. Pixels count before any flip.
//!
//! | Part | Versions | Contents |
//! |---|---|---|
//! | signature | all | `VBGOCP01`, `VBGOCP02` or `VBGOCP03` |
//! | characters | all | count `u32`, then hash and paint |
//! | worlds | 2, 3 | count `u32`, then hash, world `u32` and paint |
//! | left alone | 2, 3 | count `u32`, then hash and mask `u64`. For the painting tool only |
//! | palettes | 3 | count `u32`, then hash, palette `u32` and paint |
//! | cells | 3 | count `u32`, then map cell `u16`, palette `u16`, hash, mask `u64`, bare mask `u64` and 64 colours |
//! | reference | 3 | `u32`, 1 to 63 |
//!
//! These blocks of version 3 may follow, in this order:
//!
//! | Signature | Contents |
//! |---|---|
//! | `VBGOCTX1` | contexts: count of groups `u32`, for each its marker count `u32` and hashes; then a count `u32` of hash, group `u32` and paint |
//! | `VBGOCTXL` or `VBGOCTXW` | one bit for each group, in 64 or 256 bits: its markers count only in the world that draws them. Only after `VBGOCTX1` |
//! | `VBGOAMB1` | count `u32` of hashes: ambiguous characters |
//! | `VBGOEYT1` | count `u32` of hash and mask `u64`: pixels painted for the right eye. Read and not used: here a paint counts for both eyes |
//!
//! `VBGOROM1`, the CRC-32 of the ROM and its size as `u32` are the last 16
//! bytes of a file that names its game.
//!
//! # Behaviour
//!
//! 1. A *map cell* is the number of a halfword in the background area, which
//!    is where [`Placed::Map`] counts from too.
//! 2. The reference is the light of level 3 at which the colours are meant to
//!    be seen, in 63rds of full light.
//! 3. A cell's *bare* pixels have no colour on purpose there.
//! 4. Every count is checked against the bytes that are left before room is
//!    made for it. A file that ends early or has a number out of its range is
//!    refused whole. So is one with more than 256 groups or 2^20 markers. If a
//!    name occurs twice, the last one counts.
//! 5. An unknown block ends the reading, as the format asks of older readers.
//!
//! # References
//!
//! 1. `VBoyColor`, <https://github.com/yuk27/VBoyColor>, commit
//!    `9d1e5178a913d7244cd8d9ae0c3054f79915fc62`: `docs/COLOR_PACKS.md` and
//!    `core/emu/TileColorPack.{h,cpp}`, read on 2026-12-25. The table was
//!    checked against the 17 packs of that repository: each is used up to its
//!    last byte.
//!
//! [`Placed::Map`]: top_core::vb::debug::vip::origin::Placed::Map

use alloc::vec::Vec;
use core::fmt;

/// The largest file that is read (ADR-0043).
pub const MAX_PACK_BYTES: usize = 64 << 20;

/// Groups of contexts a file can have.
const MAX_GROUPS: usize = 256;
/// Markers of all groups.
const MAX_MARKERS: usize = 1 << 20;

/// Why a pack is not used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackFault {
    /// Not a pack, or one of a later version.
    Unknown,
    TooLarge,
    /// It ends early or has a number out of its range.
    Damaged,
    /// It names another game.
    OtherGame,
}

impl fmt::Display for PackFault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Unknown => "not a color pack of a known version",
            Self::TooLarge => "the color pack is too large",
            Self::Damaged => "the color pack is damaged",
            Self::OtherGame => "the color pack is for another game",
        })
    }
}

impl core::error::Error for PackFault {}

/// The colours of a character's pixels.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Paint {
    mask: u64,
    colours: [[u8; 3]; 64],
}

impl Paint {
    /// The colour of a pixel as XRGB8888.
    pub(super) fn colour(&self, pixel: u8) -> Option<u32> {
        let [red, green, blue] = self.colours[usize::from(pixel & 63)];
        (self.mask >> (pixel & 63) & 1 != 0).then(|| u32::from_be_bytes([0, red, green, blue]))
    }
}

/// The colours of one map cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CellPaint {
    pub bare: u64,
    pub paint: Paint,
}

/// A bit for each group.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Groups(pub [u64; MAX_GROUPS / 64]);

impl Groups {
    pub(super) const fn has(&self, group: usize) -> bool {
        self.0[group / 64] >> (group % 64) & 1 != 0
    }

    pub(super) const fn insert(&mut self, group: usize) {
        self.0[group / 64] |= 1 << (group % 64);
    }

    pub(super) fn any(&self) -> bool {
        self.0 != [0; 4]
    }

    /// Adds the groups of `other` that `wanted` has.
    pub(super) fn add(&mut self, other: &Self, wanted: &Self) {
        for ((to, from), wanted) in self.0.iter_mut().zip(other.0).zip(wanted.0) {
            *to |= from & wanted;
        }
    }

    pub(super) fn others(&self) -> Self {
        Self(self.0.map(|word| !word))
    }
}

/// Rows sorted by their key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Table<K, V>(Vec<(K, V)>);

impl<K: Copy + Ord, V> Table<K, V> {
    fn new(mut rows: Vec<(K, V)>) -> Self {
        // Behaviour 4: a stable sort of the reversed rows puts the last first.
        rows.reverse();
        rows.sort_by_key(|row| row.0);
        rows.dedup_by_key(|row| row.0);
        Self(rows)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn get(&self, key: K) -> Option<&V> {
        let at = self.0.binary_search_by_key(&key, |row| row.0).ok()?;
        Some(&self.0[at].1)
    }
}

/// A pack in memory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColourPack {
    pub(super) characters: Table<u32, Paint>,
    pub(super) worlds: Table<(u32, u8), Paint>,
    pub(super) palettes: Table<(u32, u8), Paint>,
    pub(super) cells: Table<(u16, u8, u32), CellPaint>,
    /// By hash and group.
    pub(super) contexts: Table<(u32, u16), Paint>,
    /// The groups that a character marks.
    pub(super) markers: Table<u32, Groups>,
    /// Groups whose markers count only in their own world.
    pub(super) bound: Groups,
    pub(super) ambiguous: Table<u32, ()>,
    /// 1 to 63 (behaviour 2).
    pub(super) reference: u8,
    /// CRC-32 and size of the ROM.
    rom: Option<(u32, u32)>,
}

/// The bytes that are left.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], PackFault> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(PackFault::Damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], PackFault> {
        self.take(N)?.try_into().map_err(|_| PackFault::Damaged)
    }

    fn half(&mut self) -> Result<u16, PackFault> {
        self.array().map(u16::from_le_bytes)
    }

    fn word(&mut self) -> Result<u32, PackFault> {
        self.array().map(u32::from_le_bytes)
    }

    fn double(&mut self) -> Result<u64, PackFault> {
        self.array().map(u64::from_le_bytes)
    }

    /// A number below `limit`.
    fn below(&mut self, limit: u8) -> Result<u8, PackFault> {
        let value = u8::try_from(self.word()?).ok();
        value.filter(|&v| v < limit).ok_or(PackFault::Damaged)
    }

    fn colours(&mut self) -> Result<[[u8; 3]; 64], PackFault> {
        let mut colours = [[0; 3]; 64];
        colours
            .as_flattened_mut()
            .copy_from_slice(self.take(64 * 3)?);
        Ok(colours)
    }

    fn paint(&mut self) -> Result<Paint, PackFault> {
        Ok(Paint {
            mask: self.double()?,
            colours: self.colours()?,
        })
    }

    /// A count and that many rows of `size` bytes (behaviour 4).
    fn rows<T>(
        &mut self,
        size: usize,
        row: impl FnMut(&mut Self) -> Result<T, PackFault>,
    ) -> Result<Vec<T>, PackFault> {
        self.rows_up_to(usize::MAX, size, row)
    }

    /// The same, for tables that take more room here than in the file.
    fn rows_up_to<T>(
        &mut self,
        most: usize,
        size: usize,
        mut row: impl FnMut(&mut Self) -> Result<T, PackFault>,
    ) -> Result<Vec<T>, PackFault> {
        let count = usize::try_from(self.word()?).map_err(|_| PackFault::Damaged)?;
        if count > most.min(self.0.len() / size) {
            return Err(PackFault::Damaged);
        }
        (0..count).map(|_| row(self)).collect()
    }

    /// Passes over a signature if it comes next.
    fn block(&mut self, signature: [u8; 8]) -> bool {
        match self.0.strip_prefix(&signature) {
            Some(rest) => {
                self.0 = rest;
                true
            }
            None => false,
        }
    }
}

const PAINT: usize = 200;
const ROM: &[u8; 8] = b"VBGOROM1";

impl ColourPack {
    /// Read a file.
    ///
    /// # Errors
    /// Refuses a file that is too large, of an unknown version or damaged.
    pub fn read(bytes: &[u8]) -> Result<Self, PackFault> {
        if bytes.len() > MAX_PACK_BYTES {
            return Err(PackFault::TooLarge);
        }
        let mut reader = Reader(bytes);
        let version = [*b"VBGOCP01", *b"VBGOCP02", *b"VBGOCP03"]
            .into_iter()
            .position(|signature| reader.block(signature))
            .ok_or(PackFault::Unknown)?
            + 1;
        let rom = match bytes.last_chunk::<16>() {
            Some(end) if end.starts_with(ROM) => {
                let mut end = Reader(&end[8..]);
                Some((end.word()?, end.word()?))
            }
            _ => None,
        };
        // Its bytes are no part of the tables.
        if rom.is_some() {
            reader.0 = &reader.0[..reader.0.len().saturating_sub(16)];
        }
        let characters = reader.rows(4 + PAINT, |r| Ok((r.word()?, r.paint()?)))?;
        let (mut worlds, mut palettes, mut cells) = (Vec::new(), Vec::new(), Vec::new());
        let mut reference = 63;
        if version >= 2 {
            worlds = reader.rows(8 + PAINT, |r| Ok(((r.word()?, r.below(32)?), r.paint()?)))?;
            reader.rows(12, |r| r.take(12).map(|_| ()))?;
        }
        let mut contexts = Contexts::default();
        let mut ambiguous = Vec::new();
        if version >= 3 {
            palettes = reader.rows(8 + PAINT, |r| Ok(((r.word()?, r.below(4)?), r.paint()?)))?;
            cells = reader.rows(16 + PAINT, |r| {
                let [cell, palette] = [r.half()?, r.half()?];
                let palette = u8::try_from(palette).ok().filter(|&p| p < 4);
                let key = (cell, palette.ok_or(PackFault::Damaged)?, r.word()?);
                let [mask, bare] = [r.double()?, r.double()?];
                let paint = Paint {
                    mask,
                    colours: r.colours()?,
                };
                Ok((key, CellPaint { bare, paint }))
            })?;
            reference = match reader.below(64)? {
                0 => return Err(PackFault::Damaged),
                level => level,
            };
            if reader.block(*b"VBGOCTX1") {
                contexts = Contexts::read(&mut reader)?;
            }
            if reader.block(*b"VBGOAMB1") {
                ambiguous = reader.rows(4, |r| Ok((r.word()?, ())))?;
            }
            if reader.block(*b"VBGOEYT1") {
                reader.rows(12, |r| Ok((r.word()?, r.double()?)))?;
            }
        }
        Ok(Self {
            characters: Table::new(characters),
            worlds: Table::new(worlds),
            palettes: Table::new(palettes),
            cells: Table::new(cells),
            contexts: Table::new(contexts.paints),
            markers: contexts.markers,
            bound: contexts.bound,
            ambiguous: Table::new(ambiguous),
            reference,
            rom,
        })
    }

    /// Whether this pack is for a ROM, or `None` if it does not say.
    #[must_use]
    pub fn is_for(&self, rom: &[u8]) -> Option<bool> {
        let (crc, size) = self.rom?;
        Some(u32::try_from(rom.len()) == Ok(size) && crc32(rom) == crc)
    }

    /// The CRC-32 and the size of the ROM that a file names, without reading
    /// the rest.
    #[must_use]
    pub fn game(bytes: &[u8]) -> Option<(u32, u32)> {
        let end = bytes.last_chunk::<16>()?.strip_prefix(ROM)?;
        let mut end = Reader(end);
        Some((end.word().ok()?, end.word().ok()?))
    }

    /// The groups in which a character has colours of its own.
    pub(super) fn contexts_of(&self, hash: u32) -> &[((u32, u16), Paint)] {
        let rows = &self.contexts.0;
        let start = rows.partition_point(|row| row.0.0 < hash);
        let count = rows[start..].partition_point(|row| row.0.0 == hash);
        &rows[start..start + count]
    }
}

struct Contexts {
    paints: Vec<((u32, u16), Paint)>,
    markers: Table<u32, Groups>,
    bound: Groups,
}

impl Default for Contexts {
    fn default() -> Self {
        Self {
            paints: Vec::new(),
            markers: Table(Vec::new()),
            bound: Groups::default(),
        }
    }
}

impl Contexts {
    fn read(reader: &mut Reader<'_>) -> Result<Self, PackFault> {
        let mut left = MAX_MARKERS;
        let groups = reader.rows_up_to(MAX_GROUPS, 4, |r| {
            let group = r.rows_up_to(left, 4, Reader::word)?;
            left -= group.len();
            Ok(group)
        })?;
        let mut markers: Vec<(u32, Groups)> = Vec::new();
        let mut hashes: Vec<(u32, usize)> = groups
            .iter()
            .enumerate()
            .flat_map(|(group, hashes)| hashes.iter().map(move |&hash| (hash, group)))
            .collect();
        hashes.sort_unstable();
        for (hash, group) in hashes {
            if markers.last().is_none_or(|last| last.0 != hash) {
                markers.push((hash, Groups::default()));
            }
            if let Some(last) = markers.last_mut() {
                last.1.insert(group);
            }
        }
        let paints = reader.rows(8 + PAINT, |r| {
            let hash = r.word()?;
            let group = usize::try_from(r.word()?).map_err(|_| PackFault::Damaged)?;
            if group >= groups.len() {
                return Err(PackFault::Damaged);
            }
            let group = u16::try_from(group).map_err(|_| PackFault::Damaged)?;
            Ok(((hash, group), r.paint()?))
        })?;
        let mut bound = Groups::default();
        if reader.block(*b"VBGOCTXL") {
            bound.0[0] = reader.double()?;
        } else if reader.block(*b"VBGOCTXW") {
            for word in &mut bound.0 {
                *word = reader.double()?;
            }
        }
        Ok(Self {
            paints,
            markers: Table(markers),
            bound,
        })
    }
}

/// The hash of a character's 16 bytes.
pub(super) fn character_hash(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2_166_136_261, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

/// CRC-32 with the reflected polynomial 0xEDB88320, as in zip files.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0_u32;
        while index < 256 {
            let mut value = index;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ (0xedb8_8320 & (value & 1).wrapping_neg());
                bit += 1;
            }
            table[index as usize] = value;
            index += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, &byte| {
        TABLE[usize::from(crc.to_le_bytes()[0] ^ byte)] ^ (crc >> 8)
    })
}

/// Writes packs of our own for tests.
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use alloc::vec;

    /// Pixels and their colours.
    type Pixels = Vec<(u8, u32)>;

    /// The parts of a file, before their counts.
    #[derive(Clone, Default)]
    pub(crate) struct Written {
        pub characters: Vec<(u32, Pixels)>,
        pub worlds: Vec<(u32, u32, Pixels)>,
        pub palettes: Vec<(u32, u32, Pixels)>,
        /// Cell, palette, hash, bare mask and paint.
        pub cells: Vec<(u16, u16, u32, u64, Pixels)>,
        pub groups: Vec<Vec<u32>>,
        pub contexts: Vec<(u32, u32, Pixels)>,
        pub bound: u64,
        pub ambiguous: Vec<u32>,
        pub right: Vec<(u32, u64)>,
        pub rom: Option<(u32, u32)>,
    }

    fn count(out: &mut Vec<u8>, count: usize) {
        out.extend(u32::try_from(count).unwrap().to_le_bytes());
    }

    fn mask(pixels: &[(u8, u32)]) -> [u8; 8] {
        let bits = pixels
            .iter()
            .fold(0_u64, |mask, (pixel, _)| mask | 1 << pixel);
        bits.to_le_bytes()
    }

    fn colours(pixels: &[(u8, u32)]) -> Vec<u8> {
        let mut colours = vec![0; 192];
        for &(pixel, colour) in pixels {
            let at = usize::from(pixel) * 3;
            colours[at..at + 3].copy_from_slice(&colour.to_be_bytes()[1..]);
        }
        colours
    }

    impl Written {
        pub(crate) fn bytes(&self) -> Vec<u8> {
            let mut out = b"VBGOCP03".to_vec();
            let named = |out: &mut Vec<u8>, rows: &[(u32, u32, Pixels)]| {
                count(out, rows.len());
                for (hash, which, pixels) in rows {
                    out.extend(hash.to_le_bytes());
                    out.extend(which.to_le_bytes());
                    out.extend(mask(pixels));
                    out.extend(colours(pixels));
                }
            };
            count(&mut out, self.characters.len());
            for (hash, pixels) in &self.characters {
                out.extend(hash.to_le_bytes());
                out.extend(mask(pixels));
                out.extend(colours(pixels));
            }
            named(&mut out, &self.worlds);
            count(&mut out, 1);
            out.extend([7; 12]);
            named(&mut out, &self.palettes);
            count(&mut out, self.cells.len());
            for (cell, palette, hash, bare, pixels) in &self.cells {
                out.extend(cell.to_le_bytes());
                out.extend(palette.to_le_bytes());
                out.extend(hash.to_le_bytes());
                out.extend(mask(pixels));
                out.extend(bare.to_le_bytes());
                out.extend(colours(pixels));
            }
            count(&mut out, 63);
            if !self.groups.is_empty() {
                out.extend(b"VBGOCTX1");
                count(&mut out, self.groups.len());
                for group in &self.groups {
                    count(&mut out, group.len());
                    out.extend(group.iter().flat_map(|hash| hash.to_le_bytes()));
                }
                named(&mut out, &self.contexts);
                if self.bound != 0 {
                    out.extend(b"VBGOCTXL");
                    out.extend(self.bound.to_le_bytes());
                }
            }
            if !self.ambiguous.is_empty() {
                out.extend(b"VBGOAMB1");
                count(&mut out, self.ambiguous.len());
                out.extend(self.ambiguous.iter().flat_map(|hash| hash.to_le_bytes()));
            }
            if !self.right.is_empty() {
                out.extend(b"VBGOEYT1");
                count(&mut out, self.right.len());
                for (hash, mask) in &self.right {
                    out.extend(hash.to_le_bytes());
                    out.extend(mask.to_le_bytes());
                }
            }
            if let Some((crc, size)) = self.rom {
                out.extend(ROM);
                out.extend(crc.to_le_bytes());
                out.extend(size.to_le_bytes());
            }
            out
        }
    }

    fn full() -> Written {
        Written {
            characters: vec![
                (9, vec![(0, 0x1)]),
                (5, vec![(63, 0x12_3456)]),
                (9, vec![(1, 0x2)]),
            ],
            worlds: vec![(5, 31, vec![(0, 0x3)])],
            palettes: vec![(5, 3, vec![(0, 0x4)])],
            cells: vec![(0xffff, 2, 5, 1 << 7, vec![(6, 0x5)])],
            groups: vec![vec![5, 9], vec![9]],
            contexts: vec![(5, 1, vec![(0, 0x6)]), (5, 0, vec![(0, 0x7)])],
            bound: 0b10,
            ambiguous: vec![9],
            right: vec![(5, 3)],
            rom: Some((0xcbf4_3926, 9)),
        }
    }

    #[test]
    fn every_part_of_a_file_is_read() {
        let bytes = full().bytes();
        let pack = ColourPack::read(&bytes).unwrap();
        assert_eq!(pack.characters.get(5).unwrap().colour(63), Some(0x12_3456));
        assert_eq!(pack.characters.get(5).unwrap().colour(62), None);
        // The last row of a name counts.
        let last = pack.characters.get(9).unwrap();
        assert_eq!([last.colour(0), last.colour(1)], [None, Some(2)]);
        assert!(pack.characters.get(1).is_none());
        assert_eq!(pack.worlds.get((5, 31)).unwrap().colour(0), Some(3));
        assert_eq!(pack.palettes.get((5, 3)).unwrap().colour(0), Some(4));
        let cell = pack.cells.get((0xffff, 2, 5)).unwrap();
        assert_eq!((cell.paint.colour(6), cell.bare), (Some(5), 1 << 7));
        let contexts = pack.contexts_of(5);
        assert_eq!(
            contexts.iter().map(|row| row.0.1).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(pack.contexts_of(9).is_empty());
        assert_eq!(pack.markers.get(9).unwrap().0[0], 0b11);
        assert_eq!(pack.markers.get(5).unwrap().0[0], 0b01);
        assert!(pack.bound.has(1) && !pack.bound.has(0));
        assert!(pack.ambiguous.get(9).is_some());
        assert_eq!(pack.reference, 63);
        // The check value of CRC-32.
        assert_eq!(pack.is_for(b"123456789"), Some(true));
        assert_eq!(pack.is_for(b"123456780"), Some(false));
        assert_eq!(ColourPack::game(&bytes), Some((0xcbf4_3926, 9)));
    }

    #[test]
    fn older_versions_have_fewer_parts() {
        let mut one = b"VBGOCP01".to_vec();
        count(&mut one, 0);
        let pack = ColourPack::read(&one).unwrap();
        assert_eq!((pack.is_for(b""), pack.reference), (None, 63));
        // Version 2 has the tables of version 3 up to the palettes.
        let mut two = Written {
            worlds: vec![(5, 31, vec![(0, 0x3)])],
            ..Written::default()
        }
        .bytes();
        two[7] = b'2';
        two.truncate(8 + 4 + (4 + 208) + (4 + 12));
        let pack = ColourPack::read(&two).unwrap();
        assert_eq!(pack.worlds.get((5, 31)).unwrap().colour(0), Some(3));
        two.pop();
        assert_eq!(ColourPack::read(&two), Err(PackFault::Damaged));
        assert_eq!(ColourPack::read(b"VBGOCP04"), Err(PackFault::Unknown));
        assert_eq!(ColourPack::read(b""), Err(PackFault::Unknown));
    }

    #[test]
    fn a_damaged_file_is_refused_and_asks_for_no_room() {
        let mut written = full();
        written.rom = None;
        let bytes = written.bytes();
        for length in 8..bytes.len() {
            // A file may end before an optional block and in no other place.
            if let Err(fault) = ColourPack::read(&bytes[..length]) {
                assert_eq!(fault, PackFault::Damaged);
            }
        }
        let mut huge = b"VBGOCP01".to_vec();
        huge.extend([0xff; 4]);
        assert_eq!(ColourPack::read(&huge), Err(PackFault::Damaged));
        let mut large = full().bytes();
        large.resize(MAX_PACK_BYTES + 1, 0);
        assert_eq!(ColourPack::read(&large), Err(PackFault::TooLarge));
        for wrong in [
            Written {
                worlds: vec![(5, 32, Vec::new())],
                ..Written::default()
            },
            Written {
                palettes: vec![(5, 4, Vec::new())],
                ..Written::default()
            },
            Written {
                groups: vec![vec![5]],
                contexts: vec![(5, 1, Vec::new())],
                ..Written::default()
            },
            Written {
                groups: vec![Vec::new(); 257],
                ..Written::default()
            },
            Written {
                groups: vec![vec![5; 1 << 19], vec![5; (1 << 19) + 1]],
                ..Written::default()
            },
        ] {
            assert_eq!(ColourPack::read(&wrong.bytes()), Err(PackFault::Damaged));
        }
    }

    #[test]
    fn a_hash_goes_byte_by_byte() {
        // FNV-1a of nothing, and of "a".
        assert_eq!(character_hash(b""), 0x811c_9dc5);
        assert_eq!(character_hash(b"a"), 0xe40c_292c);
    }
}
