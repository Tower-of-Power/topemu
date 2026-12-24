// SPDX-License-Identifier: MPL-2.0
//! The cartridge's lockout chip (CIC): which one a cartridge has, and its
//! answer to a challenge.
//!
//! A cartridge image does not say which chip it needs. Its boot code does: the
//! chip sends the PIF a checksum of 48 bits, the boot ROM computes the same
//! checksum over the boot code with the seed of the chip, and the PIF stops
//! the processor when they differ (`doc-verified` \[6]). So a boot code runs on
//! a console with one chip only, and [`Cic::recognise`] finds it by trying
//! each seed.

#![allow(
    clippy::cast_possible_truncation,
    reason = "the checksum takes the two halves of a product"
)]

use crate::pif::Cic;

/// Bytes of the boot code, at offset `0x40` of the cartridge.
pub const BOOT_CODE_BYTES: usize = 0xfc0;
/// Offset of the boot code in the cartridge.
pub const BOOT_CODE_OFFSET: usize = 0x40;

/// Words of the boot code.
const WORDS: u32 = BOOT_CODE_BYTES as u32 / 4;

/// The checksum that each chip sends (`doc-verified` \[6], "IPL2 checksum
/// algorithm"). A libdragon boot code signed for the 6102 confirms that row.
pub const CHECKSUMS: [(Cic, u64); 6] = [
    (Cic::Nus6101, 0x45cc_73ee_317a),
    (Cic::Nus6102, 0xa536_c0f1_d859),
    (Cic::Nus7102, 0x4416_0ec5_d9af),
    (Cic::Nus6103, 0x586f_d470_9867),
    (Cic::Nus6105, 0x8618_a45b_c2d3),
    (Cic::Nus6106, 0x2bba_d4e6_eb74),
];

/// The step of the checksum: the difference of the two halves of a product.
/// A factor of zero is replaced by the number of the round, and a result of
/// zero by the first factor.
fn fold(first: u32, second: u32, round: u32) -> u32 {
    let second = if second == 0 { round } else { second };
    let product = u64::from(first) * u64::from(second);
    match ((product >> 32) as u32).wrapping_sub(product as u32) {
        0 => first,
        difference => difference,
    }
}

/// Adds to a word of the checksum state.
const fn add(word: &mut u32, value: u32) {
    *word = word.wrapping_add(value);
}

/// The checksum that the boot ROM computes over a boot code (`reference`
/// \[15], whose author read it out of the boot ROM).
///
/// The state is 16 words. Each word of the boot code goes through all of
/// them, together with the word before it and the one after it. The first word
/// counts as its own predecessor.
#[must_use]
pub fn checksum(boot_code: &[u8; BOOT_CODE_BYTES], seed: u8) -> u64 {
    const FACTOR: u32 = 0x6c07_8965;
    let word = |index: usize| {
        let bytes = &boot_code[4 * index..4 * index + 4];
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    };

    let start = FACTOR.wrapping_mul(u32::from(seed)).wrapping_add(1) ^ word(0);
    let mut state = [start; 16];
    let mut before = word(0);
    for round in 1..=WORDS {
        let own = word(round as usize - 1);
        let right = own.rotate_right(before & 31);
        let left = own.rotate_left(before >> 27);

        let left_over = (WORDS - 1).wrapping_sub(round);
        add(&mut state[0], fold(left_over, own, round));
        state[1] = fold(state[1], own, round);
        state[2] ^= own;
        add(&mut state[3], fold(own.wrapping_add(5), FACTOR, round));
        if before < own {
            state[9] = fold(state[9], own, round);
        } else {
            add(&mut state[9], own);
        }
        add(&mut state[4], right);
        state[7] = fold(state[7], own.rotate_left(before & 31), round);
        state[6] = if own < state[6] {
            state[3].wrapping_add(state[6]) ^ own.wrapping_add(round)
        } else {
            state[4].wrapping_add(own) ^ state[6]
        };
        add(&mut state[5], left);
        state[8] = fold(state[8], own.rotate_right(before >> 27), round);

        if round < WORDS {
            let after = word(round as usize);
            let half = fold(state[15], left, round);
            state[15] = fold(half, after.rotate_left(own >> 27), round);
            let half = fold(state[14], right, round);
            state[14] = fold(half, after.rotate_right(own & 31), round);
            add(&mut state[13], own.rotate_right(own & 31));
            add(&mut state[13], after.rotate_right(after & 31));
            state[10] = fold(state[10].wrapping_add(own), after, round);
            state[11] = fold(state[11] ^ own, after, round);
            let mixed = state[8] ^ own;
            add(&mut state[12], mixed);
        }
        before = own;
    }

    let mut sums = [state[0]; 4];
    for (round, own) in (0..).zip(state) {
        add(&mut sums[0], own.rotate_right(own & 31));
        if own < sums[0] {
            add(&mut sums[1], own);
        } else {
            sums[1] = fold(sums[1], own, round);
        }
        if own >> 1 & 1 == own & 1 {
            add(&mut sums[2], own);
        } else {
            sums[2] = fold(sums[2], own, round);
        }
        if own & 1 == 1 {
            sums[3] ^= own;
        } else {
            sums[3] = fold(sums[3], own, round);
        }
    }
    let high = fold(sums[0], sums[1], 16) & 0xffff;
    u64::from(high) << 32 | u64::from(sums[2] ^ sums[3])
}

impl Cic {
    /// The chip that lets a boot code run, or `None` when no chip of
    /// [`CHECKSUMS`] does. A console with any of them stops at such a code.
    #[must_use]
    pub fn recognise(boot_code: &[u8; BOOT_CODE_BYTES]) -> Option<Self> {
        CHECKSUMS
            .into_iter()
            .find(|(cic, wanted)| checksum(boot_code, cic.seed()) == *wanted)
            .map(|(cic, _)| cic)
    }

    /// The answer to the 15 bytes of a challenge. The 6105 transforms them
    /// (`reference` \[16]); the other chips invert them (`doc-verified` \[6]).
    #[must_use]
    pub fn answer(self, challenge: [u8; 15]) -> [u8; 15] {
        if !self.has_challenge() {
            return challenge.map(|byte| !byte);
        }
        // Four-bit arithmetic over 30 nibbles, upper ones first. The key of a
        // nibble is the answer to the one before.
        let (mut key, mut carry) = (5, 1);
        challenge.map(|byte| {
            [byte >> 4, byte & 15].into_iter().fold(0, |answer, own| {
                let mut sum = key + if own & 1 == 0 { 8 } else { 0 };
                if sum & 2 == 0 {
                    sum += 4;
                }
                let mixed = (sum + own) & 15;
                let twice = (2 * mixed + if carry == 0 { 7 } else { 0 }) & 15;
                let total = twice + mixed + carry;
                carry = total >> 4;
                key = !total & 15;
                answer << 4 | key
            })
        })
    }
}
