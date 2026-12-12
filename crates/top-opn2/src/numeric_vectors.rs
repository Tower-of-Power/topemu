// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors for the pure arithmetic shared by the OPN chips.

pub(crate) fn check_pitch(mut actual: impl FnMut(u16, u8) -> (u8, u32)) {
    for block in 0..8 {
        for fnum in [0, 0x37f, 0x380, 0x400, 0x480, 0x7ff] {
            for dt in 0..8 {
                for mul in [0, 1, 15] {
                    let note = [0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 3, 3, 3, 3, 3, 3];
                    let key = 4 * block + note[usize::from(fnum >> 7)];
                    let code = key.min(28);
                    let biases = [0, 9, 11, 12];
                    let bias = biases[usize::from(dt & 3)];
                    let x = code / 4 + bias;
                    let mantissa = [16, 17, 19, 20, 22, 24, 27, 29];
                    let magnitude = if bias == 0 {
                        0
                    } else {
                        mantissa[usize::from(4 * (x % 2) + code % 4)] >> (9 - x / 2)
                    };
                    let sign = if dt < 4 { 1 } else { -1 };
                    let pitch =
                        ((i32::from(fnum) << block) / 2 + sign * magnitude).rem_euclid(1 << 17);
                    let expected = if mul == 0 {
                        pitch / 2
                    } else {
                        (pitch * i32::from(mul)) & 0xf_ffff
                    };
                    assert_eq!(
                        actual((block << 11) | fnum, (dt << 4) | mul),
                        (u8::try_from(key).unwrap(), u32::try_from(expected).unwrap())
                    );
                }
            }
        }
    }
}

pub(crate) fn check_pitch_modulation(mut actual: impl FnMut(u16, u8, u8, u8) -> u32) {
    // At block 4, F-number $400 and PMS 7, column 7 gives the doubled
    // F-number an offset of ±(64 + 32). Multiplier 1 then gives 8192 ± 384.
    assert_eq!(actual(0x2400, 7, 7, 1), 8576);
    assert_eq!(actual(0x2400, 23, 7, 1), 7808);
}

pub(crate) fn check_operator(mut actual: impl FnMut(u32, i16, u16) -> i16) {
    // Angles and signed DAC codes from the YM2612 spec's ROM equations.
    for (angle, modulation, attenuation, expected) in [
        (0, 0, 0, 25),
        (255, 0, 0, 8168),
        (256, 0, 0, 8168),
        (512, 0, 0, -25),
        (0, -1, 0, -25),
        (8, 0, 0, 426),
        (128, 0, 35, 3966),
        (701, 65, 123, -2156),
        (0, 0, 1023, 0),
        (128, -257, 0, -5792),
    ] {
        assert_eq!(actual(angle << 10, modulation, attenuation), expected);
    }
}
