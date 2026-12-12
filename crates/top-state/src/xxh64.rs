// SPDX-License-Identifier: MPL-2.0
//! Streaming XXH64 from draft-josefsson-xxhash-00 §3.
use crate::Put;

const P1: u64 = 0x9E37_79B1_85EB_CA87;
const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P3: u64 = 0x1656_67B1_9E37_79F9;
const P4: u64 = 0x85EB_CA77_C2B2_AE63;
const P5: u64 = 0x27D4_EB2F_1656_67C5;

pub struct Xxh64 {
    seed: u64,
    lanes: [u64; 4],
    len: u64,
    tail: [u8; 32],
    used: usize,
}

impl Xxh64 {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            lanes: [
                seed.wrapping_add(P1).wrapping_add(P2),
                seed.wrapping_add(P2),
                seed,
                seed.wrapping_sub(P1),
            ],
            len: 0,
            tail: [0; 32],
            used: 0,
        }
    }

    fn stripe(lanes: &mut [u64; 4], stripe: &[u8; 32]) {
        let mut words = &stripe[..];
        for lane in lanes {
            if let Some((word, rest)) = words.split_first_chunk() {
                *lane = round(*lane, u64::from_le_bytes(*word));
                words = rest;
            }
        }
    }

    #[must_use]
    pub fn finish(self) -> u64 {
        let mut hash = if self.len >= 32 {
            let [a, b, c, d] = self.lanes;
            let acc = a
                .rotate_left(1)
                .wrapping_add(b.rotate_left(7))
                .wrapping_add(c.rotate_left(12))
                .wrapping_add(d.rotate_left(18));
            self.lanes.into_iter().fold(acc, |acc, lane| {
                (acc ^ round(0, lane)).wrapping_mul(P1).wrapping_add(P4)
            })
        } else {
            self.seed.wrapping_add(P5)
        }
        .wrapping_add(self.len);

        let mut tail = &self.tail[..self.used];
        while let Some((word, rest)) = tail.split_first_chunk() {
            hash ^= round(0, u64::from_le_bytes(*word));
            hash = hash.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
            tail = rest;
        }
        let tail = if let Some((word, tail)) = tail.split_first_chunk() {
            hash ^= u64::from(u32::from_le_bytes(*word)).wrapping_mul(P1);
            hash = hash.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
            tail
        } else {
            tail
        };
        for &byte in tail {
            hash ^= u64::from(byte).wrapping_mul(P5);
            hash = hash.rotate_left(11).wrapping_mul(P1);
        }
        hash = (hash ^ (hash >> 33)).wrapping_mul(P2);
        hash = (hash ^ (hash >> 29)).wrapping_mul(P3);
        hash ^ (hash >> 32)
    }
}

impl Put for Xxh64 {
    fn put(&mut self, mut bytes: &[u8]) {
        self.len = self.len.wrapping_add(bytes.len() as u64);
        if self.used != 0 {
            let count = bytes.len().min(32 - self.used);
            let (head, rest) = bytes.split_at(count);
            self.tail[self.used..self.used + count].copy_from_slice(head);
            self.used += count;
            if self.used < 32 {
                return;
            }
            Self::stripe(&mut self.lanes, &self.tail);
            bytes = rest;
        }
        while let Some((stripe, rest)) = bytes.split_first_chunk() {
            Self::stripe(&mut self.lanes, stripe);
            bytes = rest;
        }
        self.tail[..bytes.len()].copy_from_slice(bytes);
        self.used = bytes.len();
    }
}

fn round(acc: u64, word: u64) -> u64 {
    acc.wrapping_add(word.wrapping_mul(P2))
        .rotate_left(31)
        .wrapping_mul(P1)
}

#[must_use]
pub fn xxh64(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(seed);
    hash.put(bytes);
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate alloc;

    /// `(i * 7 + 3) mod 256`: lengths chosen to reach every tail path (one
    /// byte, a 4-byte word, 8 + 4 + 2, exactly one stripe, a stripe plus
    /// one byte, six stripes plus 8 + 4 + 2 + 1 + 1).
    fn pattern(len: usize) -> alloc::vec::Vec<u8> {
        (0..len).map(|i| (i * 7 + 3).to_le_bytes()[0]).collect()
    }

    /// Seed 0 answers are those of the reference `xxh64sum` tool. Seeded
    /// answers come from a second implementation written from the
    /// specification, outside this repository.
    #[test]
    fn reference_answers_for_every_tail_path() {
        const SEED: u64 = 0x9E37_79B1;
        for (len, plain, seeded) in [
            (1, 0x1F25_C8D0_BC1F_4BB6, 0x79CF_94F5_ACE3_7FE1),
            (4, 0x9BB6_4B7D_66EE_9FDA, 0x4A86_2FBB_4B73_776E),
            (14, 0xC7F1_D4D0_ACFA_5A14, 0x5134_1A13_8B09_8941),
            (32, 0x23C3_C17E_F790_FD97, 0x9ABD_3154_70AC_276A),
            (33, 0x50A7_CFC7_BA58_8784, 0x72CD_D326_2F46_7933),
            (222, 0x8488_AA61_FC67_F7EB, 0xA0E1_06FB_D1FD_FC38),
        ] {
            let bytes = pattern(len);
            assert_eq!(xxh64(0, &bytes), plain, "length {len}");
            assert_eq!(xxh64(SEED, &bytes), seeded, "length {len}, seeded");
            for split in 0..=len {
                let mut fragmented = Xxh64::new(SEED);
                fragmented.put(&bytes[..split]);
                fragmented.put(&bytes[split..]);
                assert_eq!(fragmented.finish(), seeded, "length {len}, split {split}");
            }
        }
    }

    #[test]
    fn known_answers_and_fragmentation() {
        // Published: the empty input with seed 0 and with seed 2654435761.
        assert_eq!(xxh64(0, b""), 0xEF46_DB37_51D8_E999);
        assert_eq!(xxh64(0x9E37_79B1, b""), 0xAC75_FDA2_929B_17EF);
        assert_eq!(xxh64(0, b"abc"), 0x44BC_2CF5_AD77_0999);
        let message = [0x2a; 222];
        assert_eq!(xxh64(17, &message), 0x2195_37EC_19F3_B1BA);
        let mut fragmented = Xxh64::new(17);
        for fragment in message.chunks(7) {
            fragmented.put(fragment);
        }
        assert_eq!(fragmented.finish(), xxh64(17, &message));
    }
}
