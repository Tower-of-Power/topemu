// SPDX-License-Identifier: MPL-2.0
//! Data Encryption Standard, single key, one 64-bit block at a time.
//!
//! The tables are those of FIPS PUB 46-3 with its numbering: bit 1 is the
//! most significant bit of the block. The eight parity bits of the key take
//! no part. The permutations of a whole block go through byte tables, and
//! each S-box holds its output after the permutation P, because a game image
//! has up to 2^26 blocks.

use alloc::vec::Vec;

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
    64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61,
    53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];

const P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19,
    13, 30, 6, 22, 11, 4, 25,
];

const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60,
    52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29,
    21, 13, 5, 28, 20, 12, 4,
];

const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52,
    31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];

const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

/// Rows 0 to 3 of each S-box, 16 columns in each row.
const S: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12,
        11, 9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9,
        1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1,
        10, 6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15,
        4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5,
        14, 12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6,
        9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2,
        12, 1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1,
        13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15,
        10, 3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14,
        2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13,
        14, 0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5,
        15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5,
        12, 2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4,
        10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6,
        11, 0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10,
        8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

/// Selects bits of a value of `width` bits. The first entry of `table` gives
/// the most significant bit of the result.
fn select(value: u64, width: u32, table: &[u8]) -> u64 {
    table.iter().fold(0, |out, &bit| {
        (out << 1) | ((value >> (width - u32::from(bit))) & 1)
    })
}

/// The selection of a whole block, one table for each byte of the input.
fn byte_tables(table: &[u8; 64]) -> Vec<[u64; 256]> {
    (0..8u32)
        .map(|byte| {
            let mut out = [0; 256];
            for (value, slot) in (0u64..).zip(&mut out) {
                *slot = select(value << (56 - byte * 8), 64, table);
            }
            out
        })
        .collect()
}

fn lookup(tables: &[[u64; 256]], value: u64) -> u64 {
    tables
        .iter()
        .zip(value.to_be_bytes())
        .fold(0, |out, (table, byte)| out | table[usize::from(byte)])
}

/// The low `bits` of a value, which is how the callers make it fit.
fn low(value: u64, bits: u32) -> u32 {
    u32::try_from(value & ((1 << bits) - 1)).unwrap_or(0)
}

/// Decryption with one key.
pub(super) struct Decryptor {
    /// Six bits for each S-box, in the order of decryption.
    keys: [[u8; 8]; 16],
    boxes: [[u32; 64]; 8],
    initial: Vec<[u64; 256]>,
    last: Vec<[u64; 256]>,
}

impl Decryptor {
    pub(super) fn new(key: u64) -> Self {
        let mut keys = [[0; 8]; 16];
        let halves = select(key, 64, &PC1);
        let (mut c, mut d) = (low(halves >> 28, 28), low(halves, 28));
        // The first round of decryption uses the last key of the schedule.
        for (round, shift) in keys.iter_mut().rev().zip(SHIFTS) {
            let turn = |half: u32| ((half << shift) | (half >> (28 - shift))) & 0x0FFF_FFFF;
            (c, d) = (turn(c), turn(d));
            let key = select((u64::from(c) << 28) | u64::from(d), 56, &PC2);
            for (group, at) in round.iter_mut().zip((0..8).rev()) {
                *group = low(key >> (at * 6), 6).to_le_bytes()[0];
            }
        }
        let mut boxes = [[0; 64]; 8];
        for ((out, table), at) in boxes.iter_mut().zip(&S).zip((0..8u32).rev()) {
            for (input, slot) in (0usize..).zip(out) {
                let row = ((input >> 4) & 2) | (input & 1);
                let value = table[row * 16 + ((input >> 1) & 15)];
                *slot = low(select(u64::from(value) << (at * 4), 32, &P), 32);
            }
        }
        let mut inverse = [0; 64];
        for (to, from) in (1u8..).zip(IP) {
            inverse[usize::from(from) - 1] = to;
        }
        Self {
            keys,
            boxes,
            initial: byte_tables(&IP),
            last: byte_tables(&inverse),
        }
    }

    pub(super) fn block(&self, block: u64) -> u64 {
        let halves = lookup(&self.initial, block);
        let (mut left, mut right) = (low(halves >> 32, 32), low(halves, 32));
        for round in &self.keys {
            let mut mixed = 0;
            for ((table, key), turn) in self.boxes.iter().zip(round).zip((5..).step_by(4)) {
                // The expansion E: each group of four bits with its neighbours.
                let group = right.rotate_left(turn).to_le_bytes()[0] & 0x3F;
                mixed |= table[usize::from(group ^ key)];
            }
            (left, right) = (right, left ^ mixed);
        }
        lookup(&self.last, (u64::from(right) << 32) | u64::from(left))
    }
}

#[cfg(test)]
mod tests {
    use super::Decryptor;

    #[test]
    fn known_blocks_decrypt() {
        for (key, cipher, plain) in [
            (
                0x1334_5779_9BBC_DFF1,
                0x85E8_1354_0F0A_B405,
                0x0123_4567_89AB_CDEF,
            ),
            (0x0E32_9232_EA6D_0D73, 0, 0x8787_8787_8787_8787),
        ] {
            assert_eq!(Decryptor::new(key).block(cipher), plain);
        }
    }

    /// The block that OpenSSL gives at the end of the same chain.
    const CHAIN: u64 = 0x8620_509D_5E15_205C;

    /// Inputs that give every entry of each table a part.
    #[test]
    fn a_chain_of_blocks_decrypts() {
        let mut key = 0x0123_4567_89AB_CDEF_u64;
        let mut block = 0xFEDC_BA98_7654_3210_u64;
        for _ in 0..256 {
            block = Decryptor::new(key).block(block);
            key = key.rotate_left(9) ^ block;
        }
        assert_eq!(block, CHAIN);
    }
}
