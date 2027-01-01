// SPDX-License-Identifier: MPL-2.0
//! Spreading of fractional envelope rates over eight counter steps.
//!
//! A rate is six bits. The upper four choose how often the envelope moves.
//! The lower two add a quarter, a half or three quarters to the average speed
//! by making some of every eight steps larger. Consensus \[2]\[3].

/// Whether a slow rate moves at counter step `index`.
///
/// The average over eight steps is (4 + `rate` modulo 4) / 8.
#[must_use]
pub const fn moves(rate: u8, index: u8) -> bool {
    let pattern: u8 = match rate & 3 {
        0 => 0b1010_1010,
        1 => 0b1011_1010,
        2 => 0b1110_1110,
        _ => 0b1111_1110,
    };
    (pattern >> (index & 7)) & 1 != 0
}

/// Whether a fast rate doubles its increment at counter step `index`.
///
/// The average increment over eight steps is 1 + (`rate` modulo 4) / 4.
#[must_use]
pub const fn doubles(rate: u8, index: u8) -> bool {
    let pattern: u8 = match rate & 3 {
        0 => 0,
        1 => 0b1000_1000,
        2 => 0b1010_1010,
        _ => 0b1110_1110,
    };
    (pattern >> (index & 7)) & 1 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_follow_the_low_two_bits() {
        for rate in 0..64_u8 {
            let count = |f: fn(u8, u8) -> bool| (0..8).filter(|&i| f(rate, i)).count();
            assert_eq!(count(moves), 4 + usize::from(rate % 4));
            assert_eq!(count(doubles), 2 * usize::from(rate % 4));
        }
    }

    #[test]
    fn only_the_low_three_index_bits_count() {
        for index in 0..=255 {
            assert_eq!(moves(5, index), moves(5, index % 8));
            assert_eq!(doubles(7, index), doubles(7, index % 8));
        }
    }
}
