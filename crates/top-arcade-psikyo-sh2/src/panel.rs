// SPDX-License-Identifier: MPL-2.0
//! Mahjong panel: 19 keys and Start, and the two ways a board reads it.
//!
//! # Used in
//! G-Taste on PS5V2, behind the SK-G001 adapter with its TMIBOD 4
//! controller. The Mahjong games of PS4, two panels with a column drive.
//!
//! # Matrix
//! ```text
//! row   column 0   1      2     3     line of the adapter
//! 0     A          B      C     D     31
//! 1     E          F      G     H     30
//! 2     I          J      K     L     28
//! 3     M          N      Chi   Pon   29
//! 4     Kan        Reach  Ron   -     27
//! 5     Start      -      -     -     26
//! line  23         22     20    21
//! ```
//! Lines are bits of the long at I+0. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. The adapter pulls one row line and one column line low for a key. All
//!    other lines of the upper half read 1. Single-source \[1].
//! 2. The controller was not dumped. The program accepts one key at a time.
//!    What the adapter does with more is unknown (U-6533). Here the lines of
//!    all held keys are low together, so no key has priority.
//! 3. A PS4 game drives a column with the ones in bits 0 to 3 of a port. Bit
//!    n of the returned byte is low when a driven column has a held key in
//!    row n. Without a driven column the byte is FF. Two panels share the
//!    drive and have a byte each. Single-source \[1].
//! 4. The program of G-Taste does not find out which controls the cabinet has.
//!    Its setting `InputKey` in the test menu says it, and the factory value is
//!    the panel. With a joystick and that value the game ignores Start. The
//!    test menu takes both. Observed on the real program.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §7.

/// Bit of Start. The other keys are bits 0 to 18, in the order of the matrix.
pub const START: u32 = 1 << 20;
/// Every key that exists.
pub const KEYS: u32 = 0x7_ffff | START;

const ROWS: [u32; 6] = [1 << 31, 1 << 30, 1 << 28, 1 << 29, 1 << 27, 1 << 26];
const COLUMNS: [u32; 4] = [1 << 23, 1 << 22, 1 << 20, 1 << 21];

/// Lines of the long at I+0 that the adapter pulls low.
pub(crate) fn encoded(keys: u32) -> u32 {
    let mut low = 0;
    for (row, line) in ROWS.into_iter().enumerate() {
        let held = keys >> (4 * row) & 0xf;
        if held != 0 {
            low |= line;
        }
        for (column, line) in COLUMNS.into_iter().enumerate() {
            low |= line * (held >> column & 1);
        }
    }
    low
}

/// Byte that a panel of PS4 returns while it drives the columns in `select`.
#[must_use]
pub fn returned(keys: u32, select: u8) -> u8 {
    let select = u32::from(select & 0xf);
    let low = (0..6).filter(|row| keys >> (4 * row) & select != 0);
    low.fold(0xff, |byte, row| byte & !(1 << row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Contacts, Harness};

    const A: u32 = 1;
    const H: u32 = 1 << 7;
    const RON: u32 = 1 << 18;

    #[test]
    fn every_key_has_a_row_line_and_a_column_line() {
        // A to N, Chi, Pon, Kan, Reach, Ron and Start.
        let halves = [
            0x7f7f, 0x7fbf, 0x7fef, 0x7fdf, 0xbf7f, 0xbfbf, 0xbfef, 0xbfdf, 0xef7f, 0xefbf, 0xefef,
            0xefdf, 0xdf7f, 0xdfbf, 0xdfef, 0xdfdf, 0xf77f, 0xf7bf, 0xf7ef, 0xfb7f,
        ];
        let bits = (0..21).filter(|bit| KEYS >> bit & 1 != 0);
        assert_eq!(bits.clone().count(), halves.len());
        for (bit, half) in bits.zip(halves) {
            assert_eq!(!encoded(1 << bit) >> 16, half, "key {bit}");
            assert_eq!(encoded(1 << bit) & 0xffff, 0);
        }
        assert_eq!(encoded(0), 0);
        assert_eq!(encoded(A | H), encoded(A) | encoded(H));
    }

    #[test]
    fn the_adapter_leaves_the_cabinet_contacts_alone() {
        let harness = Harness::MahjongEncoder;
        let asked = Contacts {
            closed: !Contacts::panel(KEYS) | Contacts::panel(A) | Contacts::COIN_1,
        };
        let taken = asked.through(harness, Contacts::NONE);
        let cabinet = Contacts::SERVICE | Contacts::TEST | Contacts::COIN_1 | Contacts::COIN_2;
        assert_eq!(taken.closed, cabinet | Contacts::panel(A));
        assert!(taken.valid(harness) && !asked.valid(harness));
        assert_eq!(taken.port(harness, 0)[0], 0x7f7f_ffcc);
        // The same bits are buttons of a cabinet with sticks.
        assert_eq!(taken.port(Harness::Joystick, 0)[0], 0xffff_fecc);
    }

    #[test]
    fn a_driven_column_returns_its_keys_low() {
        for bit in 0..24 {
            let key = 1 << bit & KEYS;
            for column in 0..4 {
                let low = key != 0 && bit % 4 == column;
                let value = if low { !(1 << (bit / 4)) } else { 0xff };
                assert_eq!(returned(key, 1 << column), value, "{bit} {column}");
            }
            assert_eq!(returned(key, 0xf0), 0xff);
        }
        // Start answers with A, E, I, M and Kan. Columns join when driven
        // together.
        assert_eq!(returned(A | START | RON | H, 1), 0b1101_1110);
        assert_eq!(returned(A | START | RON | H, 0b1100), 0b1110_1101);
        assert_eq!(returned(KEYS, 0xf), 0b1100_0000);
    }

    #[test]
    fn two_panels_do_not_share_keys() {
        let (first, second) = (A | RON, H);
        let pair = |select| [returned(first, select), returned(second, select)];
        assert_eq!(pair(1), [0xfe, 0xff]);
        assert_eq!(pair(4), [0xef, 0xff]);
        assert_eq!(pair(8), [0xff, 0xfd]);
    }
}
