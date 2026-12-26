// SPDX-License-Identifier: MPL-2.0
use top_core::jag::Pad;

/// Bits of the matrix rows that carry A, B, C, Option and Pause, and on
/// row zero the directions too. The other row bits are the keypad.
const BUTTON_BITS: [u8; 4] = [0x3f, 0x10, 0x10, 0x10];

/// Libretro X, L, R, L2 and R2 carry `ProController` X, Y, Z, L and R.
const PRO_IDS: [u8; 5] = [9, 10, 11, 12, 13];

/// Replace the directions and buttons of `held`, `ProController` controls
/// included, keeping its keypad keys.
pub(super) fn with_buttons(held: Pad, buttons: u16) -> Pad {
    let sample = standard_pad(buttons);
    Pad {
        pro: sample.pro,
        ..merge(held, sample, BUTTON_BITS)
    }
}

/// Replace the keypad keys of `held`, keeping its directions and buttons.
/// `keys` holds three bits per keypad row (`1 2 3`, `4 5 6`, `7 8 9`,
/// `* 0 #`), the left column in the lowest bit.
pub(super) fn with_keypad(held: Pad, keys: u16) -> Pad {
    let mut keypad = Pad::default();
    // A keypad column is a matrix row; `1 4 7 *` run from J11 down to J8.
    for column in 0..3 {
        for row in 0..4 {
            if keys & (1 << (3 * row + column)) != 0 {
                keypad.rows[column + 1] |= 1 << (3 - row);
            }
        }
    }
    merge(held, keypad, BUTTON_BITS.map(|bits| !bits))
}

/// The twelve keypad bits currently held on `pad` (bit `3 * row + column`
/// for `1 2 3`, `4 5 6`, `7 8 9`, `* 0 #`), inverse of [`with_keypad`].
pub(super) fn keypad_mask(pad: Pad) -> u16 {
    let mut keys = 0u16;
    for column in 0..3 {
        for row in 0..4 {
            if pad.rows[column + 1] & (1 << (3 - row)) != 0 {
                keys |= 1 << (3 * row + column);
            }
        }
    }
    keys
}

fn merge(held: Pad, sample: Pad, mask: [u8; 4]) -> Pad {
    Pad {
        rows: core::array::from_fn(|row| {
            held.rows[row] & !mask[row] | sample.rows[row] & mask[row]
        }),
        pro: held.pro,
    }
}

/// The [`HostEventKind::AtariKeypad`] rows as one mask, or `None` when a row
/// names a fourth column.
///
/// [`HostEventKind::AtariKeypad`]: top_host_api::HostEventKind::AtariKeypad
pub(super) fn keypad_keys(rows: [u8; 4]) -> Option<u16> {
    rows.iter().rev().try_fold(0, |keys, &row| {
        (row < 8).then_some(keys << 3 | u16::from(row))
    })
}

fn standard_pad(buttons: u16) -> Pad {
    let pressed = |id: u8| u8::from(buttons & (1 << id) != 0);
    Pad {
        rows: [
            pressed(4)
                | pressed(5) << 1
                | pressed(6) << 2
                | pressed(7) << 3
                | pressed(8) << 4
                | pressed(3) << 5,
            pressed(0) << 4,
            pressed(1) << 4,
            pressed(2) << 4,
        ],
        pro: PRO_IDS
            .iter()
            .enumerate()
            .fold(0, |pro, (bit, &id)| pro | pressed(id) << bit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libretro_standard_pad_buttons_map_to_jaguar_switch_rows() {
        let bits = (1 << 8) | (1 << 3) | (1 << 7) | (1 << 0) | (1 << 1) | (1 << 2);
        assert_eq!(standard_pad(bits).rows, [0x38, 0x10, 0x10, 0x10]);
        assert_eq!(standard_pad(bits).pro, 0);
        let extra = with_keypad(with_buttons(Pad::default(), 0x3e00), 0xfff);
        assert_eq!(extra.pro, 0x1f);
        assert_eq!(with_buttons(extra, 0).pro, 0);
    }

    #[test]
    fn all_twelve_keypad_keys_reach_their_matrix_switch() {
        // (keypad row, column, matrix row, J line) for 1 2 3 ... * 0 #.
        let keys = [
            (0, 0, 1, 3),
            (0, 1, 2, 3),
            (0, 2, 3, 3),
            (1, 0, 1, 2),
            (1, 1, 2, 2),
            (1, 2, 3, 2),
            (2, 0, 1, 1),
            (2, 1, 2, 1),
            (2, 2, 3, 1),
            (3, 0, 1, 0),
            (3, 1, 2, 0),
            (3, 2, 3, 0),
        ];
        for (row, column, matrix_row, line) in keys {
            let mut rows = [0; 4];
            rows[row] = 1 << column;
            let pad = with_keypad(Pad::default(), keypad_keys(rows).unwrap());
            let mut expected = [0; 4];
            expected[matrix_row] = 1 << line;
            assert_eq!(pad.rows, expected);
            assert_eq!(keypad_mask(pad), 1 << (3 * row + column));
        }
        assert_eq!(keypad_mask(with_keypad(Pad::default(), 0x0fff)), 0x0fff);
        assert_eq!(keypad_keys([8, 0, 0, 0]), None);
    }

    #[test]
    fn button_and_keypad_samples_keep_each_other() {
        let keys = with_keypad(Pad::default(), 0xfff);
        let both = with_buttons(keys, 0x1ff);
        assert_eq!(both.rows, [0x3f, 0x1f, 0x1f, 0x1f]);
        assert_eq!(with_buttons(both, 0), keys);
        assert_eq!(with_keypad(both, 0).rows, [0x3f, 0x10, 0x10, 0x10]);
    }
}
