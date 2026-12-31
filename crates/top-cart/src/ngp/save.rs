// SPDX-License-Identifier: MPL-2.0
//! The durable flash save of one cartridge: the body of the `NPFD` member
//! (parent module, Flash §7, and ADR-0019 "Flash save v1").
//!
//! The save is a versioned diff over the immutable, hash-identified base. It
//! holds the full replacement bytes of every physical block that differs
//! from the normalized base, in ascending (chip, block) order, including
//! blocks that are now entirely `$FF` and the BIOS-owned top blocks. A block
//! with no record is the normalized base. Block locks are not durable: they
//! clear when the cartridge power cycles (parent module quirk 4, U-1353), so
//! the save never records them. A chip without a writable identity never
//! contributes a record.
//!
//! The envelope (magic, version, generation and the SHA-256 trailer) belongs
//! to the host writer in `top-ngp`. This module owns the body and refuses
//! anything that does not belong to the cartridge it is applied to:
//!
//! ```text
//! base SHA-256 (32) | base length u64 | normalized SHA-256 (32)
//! | geometry SHA-256 (32) | count u32 | count × (chip u8 | block u16 | length u32 | bytes)
//! ```
//!
//! Integers are big-endian. The count is bounded by the number of physical
//! blocks of the fitted chips. Savestates keep their own XOR-cell patch over
//! the same base; this encoding is only for the host save file.
//!
//! A record also holds the unchanged bytes of its block, which are bytes of
//! the game. A file that a player hands on, such as a movie, therefore carries
//! the same body with the base taken out of each record
//! ([`FlashSave::xor_base`]): the unchanged bytes are then zero.
use super::{Density, Profile};
use alloc::vec::Vec;

/// What binds a save to its cartridge: the full base hash, its length, the
/// digest of the normalized per-select images and the digest of the resolved
/// geometry. The system computes the digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub base: [u8; 32],
    pub base_len: u64,
    pub normalized: [u8; 32],
    pub geometry: [u8; 32],
}

impl Identity {
    const LEN: usize = 32 + 8 + 32 + 32;
}

/// Why a body was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveError {
    Truncated,
    /// The save belongs to another base, normalization or geometry.
    Identity,
    /// More records than the fitted chips have blocks.
    Count,
    /// A record names a chip that is absent or not writable, or a block that
    /// does not exist.
    Target,
    /// Records are not in strictly ascending (chip, block) order.
    Order,
    /// A record's length is not the physical block length.
    Length,
    Trailing,
}

/// The replacement bytes of one physical block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    pub chip: u8,
    pub block: u16,
    pub data: Vec<u8>,
}

/// A decoded, validated flash save.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlashSave {
    pub identity: Identity,
    pub records: Vec<Record>,
}

fn writable(profile: &Profile, chip: usize) -> Option<Density> {
    profile.chip(chip).filter(|c| c.writable).map(|c| c.density)
}

impl FlashSave {
    /// The save of the machine's current arrays: every block of a writable
    /// chip whose bytes differ from `base`. `None` marks an absent select.
    ///
    /// Arrays of the wrong length are skipped, never partially compared.
    #[must_use]
    pub fn capture(
        identity: Identity,
        profile: &Profile,
        base: [Option<&[u8]>; 2],
        current: [Option<&[u8]>; 2],
    ) -> Self {
        let mut records = Vec::new();
        for chip in 0..2 {
            let (Some(density), Some(base), Some(now)) =
                (writable(profile, chip), base[chip], current[chip])
            else {
                continue;
            };
            let cap = density.bytes() as usize;
            if base.len() != cap || now.len() != cap {
                continue;
            }
            for block in 0..density.blocks() {
                let Some((start, len)) = density.block(block) else {
                    continue;
                };
                let range = start as usize..(start + len) as usize;
                if base[range.clone()] != now[range.clone()] {
                    records.push(Record {
                        chip: u8::try_from(chip).unwrap_or(0),
                        block: u16::from(block),
                        data: now[range].to_vec(),
                    });
                }
            }
        }
        Self { identity, records }
    }

    /// The canonical body bytes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            Identity::LEN + 4 + self.records.iter().map(|r| 7 + r.data.len()).sum::<usize>(),
        );
        out.extend_from_slice(&self.identity.base);
        out.extend_from_slice(&self.identity.base_len.to_be_bytes());
        out.extend_from_slice(&self.identity.normalized);
        out.extend_from_slice(&self.identity.geometry);
        out.extend_from_slice(
            &u32::try_from(self.records.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        for r in &self.records {
            out.push(r.chip);
            out.extend_from_slice(&r.block.to_be_bytes());
            out.extend_from_slice(
                &u32::try_from(r.data.len())
                    .unwrap_or(u32::MAX)
                    .to_be_bytes(),
            );
            out.extend_from_slice(&r.data);
        }
        out
    }

    /// Validate `body` against the cartridge it is meant for, before any of
    /// it is applied.
    ///
    /// # Errors
    /// The first defect found: identity, count, target, order, length or
    /// trailing bytes.
    pub fn from_body(body: &[u8], expect: &Identity, profile: &Profile) -> Result<Self, SaveError> {
        let mut r = Reader(body);
        let identity = Identity {
            base: r.array()?,
            base_len: u64::from_be_bytes(r.array()?),
            normalized: r.array()?,
            geometry: r.array()?,
        };
        if &identity != expect {
            return Err(SaveError::Identity);
        }
        let count = u32::from_be_bytes(r.array()?) as usize;
        let blocks: usize = (0..2)
            .filter_map(|chip| writable(profile, chip))
            .map(|d| usize::from(d.blocks()))
            .sum();
        if count > blocks {
            return Err(SaveError::Count);
        }
        let mut records: Vec<Record> = Vec::with_capacity(count);
        for _ in 0..count {
            let chip = u8::from_be_bytes(r.array()?);
            let block = u16::from_be_bytes(r.array()?);
            let len = u32::from_be_bytes(r.array()?);
            let density = writable(profile, usize::from(chip)).ok_or(SaveError::Target)?;
            let (_, want) = u8::try_from(block)
                .ok()
                .and_then(|b| density.block(b))
                .ok_or(SaveError::Target)?;
            if records
                .last()
                .is_some_and(|last| (last.chip, last.block) >= (chip, block))
            {
                return Err(SaveError::Order);
            }
            if len != want {
                return Err(SaveError::Length);
            }
            records.push(Record {
                chip,
                block,
                data: r.take(len as usize)?.to_vec(),
            });
        }
        if !r.0.is_empty() {
            return Err(SaveError::Trailing);
        }
        Ok(Self { identity, records })
    }

    /// XOR each record with the bytes of `base` under it. It takes the game out
    /// of a save and, done again, puts it back. `None` if a record lands
    /// outside `base`; a validated save over the images of its own profile
    /// never does.
    #[must_use]
    pub fn xor_base(mut self, profile: &Profile, base: [Option<&[u8]>; 2]) -> Option<Self> {
        for record in &mut self.records {
            let chip = usize::from(record.chip);
            let (start, len) = writable(profile, chip)?.block(u8::try_from(record.block).ok()?)?;
            let under = base[chip]?.get(start as usize..(start + len) as usize)?;
            if record.data.len() != under.len() {
                return None;
            }
            for (byte, game) in record.data.iter_mut().zip(under) {
                *byte ^= game;
            }
        }
        Some(self)
    }

    /// Where each record lands: `(select, array offset, bytes)`. The records
    /// of a validated save always fit `profile`'s arrays.
    pub fn spans<'a>(
        &'a self,
        profile: &'a Profile,
    ) -> impl Iterator<Item = (usize, usize, &'a [u8])> + 'a {
        self.records.iter().filter_map(|r| {
            let chip = usize::from(r.chip);
            let density = writable(profile, chip)?;
            let (start, _) = density.block(u8::try_from(r.block).ok()?)?;
            Some((chip, start as usize, r.data.as_slice()))
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], SaveError> {
        if self.0.len() < len {
            return Err(SaveError::Truncated);
        }
        let (head, tail) = self.0.split_at(len);
        self.0 = tail;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], SaveError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Chip, Timing};
    use super::*;
    use alloc::vec;

    fn profile(chips: [Option<Chip>; 2]) -> Profile {
        Profile {
            chips,
            timing: Timing::IMMEDIATE,
        }
    }

    fn id() -> Identity {
        Identity {
            base: [1; 32],
            base_len: 0x8_0000,
            normalized: [2; 32],
            geometry: [3; 32],
        }
    }

    fn one_chip() -> Profile {
        profile([Some(Chip::toshiba(Density::Mbit4)), None])
    }

    #[test]
    fn only_changed_blocks_are_captured_in_ascending_order() {
        let base = vec![0xff; 0x8_0000];
        let mut now = base.clone();
        // A program in block 0, an erase of a programmed block 3 (all $FF
        // against a programmed base) and a change in the 8 KiB block 8.
        let mut programmed = base.clone();
        programmed[0x3_0000..0x3_0010].fill(0x55);
        now[0x1_0000] = 0x12;
        let (start8, len8) = Density::Mbit4.block(8).unwrap();
        assert_eq!((start8, len8), (0x7_8000, 0x2000));
        now[start8 as usize + 5] = 0;
        let save = FlashSave::capture(
            id(),
            &one_chip(),
            [Some(&programmed), None],
            [Some(&now), None],
        );
        let seen: Vec<(u8, u16, usize)> = save
            .records
            .iter()
            .map(|r| (r.chip, r.block, r.data.len()))
            .collect();
        // Block 3 is now all $FF but differs from the programmed base.
        assert_eq!(
            seen,
            vec![(0, 1, 0x1_0000), (0, 3, 0x1_0000), (0, 8, 0x2000)]
        );
        assert!(save.records[1].data.iter().all(|&b| b == 0xff));
    }

    #[test]
    fn an_unchanged_array_has_no_records_and_round_trips() {
        let base = vec![0xff; 0x8_0000];
        let save = FlashSave::capture(id(), &one_chip(), [Some(&base), None], [Some(&base), None]);
        assert!(save.records.is_empty());
        let body = save.to_body();
        assert_eq!(FlashSave::from_body(&body, &id(), &one_chip()), Ok(save));
    }

    #[test]
    fn a_save_applies_back_to_the_changed_bytes() {
        let base = vec![0xff; 0x8_0000];
        let mut now = base.clone();
        now[0x7_c010] = 0x42;
        now[0x2_0000] = 0x01;
        let save = FlashSave::capture(id(), &one_chip(), [Some(&base), None], [Some(&now), None]);
        let decoded = FlashSave::from_body(&save.to_body(), &id(), &one_chip()).unwrap();
        let mut rebuilt = base;
        for (chip, at, bytes) in decoded.spans(&one_chip()) {
            assert_eq!(chip, 0);
            rebuilt[at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(rebuilt, now);
    }

    #[test]
    fn the_base_comes_out_of_a_save_and_goes_back_in() {
        let mut base = vec![0xff; 0x8_0000];
        for (at, byte) in base.iter_mut().enumerate() {
            *byte = (at % 251) as u8;
        }
        let mut now = base.clone();
        now[0x2_0010] = 0x42;
        now[0x7_c000] = 0;
        let save = FlashSave::capture(id(), &one_chip(), [Some(&base), None], [Some(&now), None]);
        assert_eq!(save.records.len(), 2);
        let images = [Some(base.as_slice()), None];
        let bare = save.clone().xor_base(&one_chip(), images).unwrap();
        // Only what the console changed is left.
        for (record, at) in bare.records.iter().zip([0x10_usize, 0]) {
            assert_ne!(record.data[at], 0);
            let left = record.data.iter().filter(|&&byte| byte != 0);
            assert_eq!(left.count(), 1);
        }
        assert_eq!(bare.identity, save.identity);
        let decoded = FlashSave::from_body(&bare.to_body(), &id(), &one_chip()).unwrap();
        assert_eq!(decoded.xor_base(&one_chip(), images), Some(save.clone()));
        // A base that is absent or too short.
        assert_eq!(save.clone().xor_base(&one_chip(), [None, None]), None);
        let short = [Some(&base[..0x3_0000]), None];
        assert_eq!(save.xor_base(&one_chip(), short), None);
    }

    #[test]
    fn a_non_writable_or_absent_chip_contributes_nothing() {
        let base = vec![0xff; 0x8_0000];
        let mut now = base.clone();
        now[10] = 0;
        let mut locked = Chip::toshiba(Density::Mbit4);
        locked.writable = false;
        for p in [profile([Some(locked), None]), profile([None, None])] {
            let save = FlashSave::capture(id(), &p, [Some(&base), None], [Some(&now), None]);
            assert!(save.records.is_empty());
            // A record cannot be smuggled in either.
            let forged = FlashSave {
                identity: id(),
                records: vec![Record {
                    chip: 0,
                    block: 0,
                    data: vec![0; 0x1_0000],
                }],
            };
            assert_eq!(
                FlashSave::from_body(&forged.to_body(), &id(), &p),
                Err(SaveError::Count)
            );
        }
    }

    fn body_with(records: Vec<Record>) -> Vec<u8> {
        FlashSave {
            identity: id(),
            records,
        }
        .to_body()
    }

    fn rec(chip: u8, block: u16, len: usize) -> Record {
        Record {
            chip,
            block,
            data: vec![0xa5; len],
        }
    }

    #[test]
    fn every_defect_is_refused_before_anything_applies() {
        let p = one_chip();
        let ok = body_with(vec![rec(0, 1, 0x1_0000), rec(0, 9, 0x2000)]);
        assert!(FlashSave::from_body(&ok, &id(), &p).is_ok());
        let wrong = |change: fn(&mut Identity)| {
            let mut other = id();
            change(&mut other);
            FlashSave::from_body(&ok, &other, &p)
        };
        for result in [
            wrong(|i| i.base[0] ^= 1),
            wrong(|i| i.base_len += 1),
            wrong(|i| i.normalized[5] ^= 1),
            wrong(|i| i.geometry[31] ^= 1),
        ] {
            assert_eq!(result, Err(SaveError::Identity));
        }
        let cases = [
            (
                body_with(vec![rec(0, 2, 0x1_0000), rec(0, 1, 0x1_0000)]),
                SaveError::Order,
            ),
            (
                body_with(vec![rec(0, 1, 0x1_0000), rec(0, 1, 0x1_0000)]),
                SaveError::Order,
            ),
            (body_with(vec![rec(1, 0, 0x1_0000)]), SaveError::Target),
            (body_with(vec![rec(0, 11, 0x2000)]), SaveError::Target),
            (body_with(vec![rec(0, 0x100, 0x2000)]), SaveError::Target),
            (body_with(vec![rec(0, 1, 0x2000)]), SaveError::Length),
            (body_with(vec![rec(0, 9, 0x1_0000)]), SaveError::Length),
        ];
        for (body, error) in cases {
            assert_eq!(FlashSave::from_body(&body, &id(), &p), Err(error));
        }
        let many = (0..12).map(|b| rec(0, b, 0)).collect();
        assert_eq!(
            FlashSave::from_body(&body_with(many), &id(), &p),
            Err(SaveError::Count)
        );
        let mut trailing = ok.clone();
        trailing.push(0);
        assert_eq!(
            FlashSave::from_body(&trailing, &id(), &p),
            Err(SaveError::Trailing)
        );
        for cut in [0, 10, ok.len() - 1] {
            assert_eq!(
                FlashSave::from_body(&ok[..cut], &id(), &p),
                Err(SaveError::Truncated)
            );
        }
    }

    #[test]
    fn two_chips_use_their_own_block_tables() {
        let p = profile([
            Some(Chip::toshiba(Density::Mbit16)),
            Some(Chip::toshiba(Density::Mbit4)),
        ]);
        let base0 = vec![0xff; 0x20_0000];
        let base1 = vec![0xff; 0x8_0000];
        let mut now0 = base0.clone();
        let mut now1 = base1.clone();
        now0[0x1f_a000] = 0;
        now1[0] = 0;
        let save = FlashSave::capture(
            id(),
            &p,
            [Some(&base0), Some(&base1)],
            [Some(&now0), Some(&now1)],
        );
        let seen: Vec<(u8, u16)> = save.records.iter().map(|r| (r.chip, r.block)).collect();
        assert_eq!(seen, vec![(0, 33), (1, 0)]);
        let again = FlashSave::from_body(&save.to_body(), &id(), &p).unwrap();
        assert_eq!(again, save);
    }
}
