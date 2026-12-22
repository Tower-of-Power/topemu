// SPDX-License-Identifier: MPL-2.0
use top_core::jag::Pad;

pub(super) fn standard_pad(buttons: u16) -> Pad {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libretro_standard_pad_buttons_map_to_jaguar_switch_rows() {
        let bits = (1 << 8) | (1 << 3) | (1 << 7) | (1 << 0) | (1 << 1) | (1 << 2);
        assert_eq!(standard_pad(bits).rows, [0x38, 0x10, 0x10, 0x10]);
    }
}
