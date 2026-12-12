// SPDX-License-Identifier: MPL-2.0
use crate::tables::{EXP, LOG_SIN};

// Missing PM terms are shifts of seven, which discard every bit of F.
const PM_SHIFTS: [[(u8, u8); 8]; 6] = [
    [(7, 7); 8],
    [
        (7, 7),
        (7, 7),
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (2, 7),
        (2, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (2, 7),
        (1, 7),
        (1, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (1, 7),
        (1, 7),
        (1, 2),
        (1, 2),
    ],
    [
        (7, 7),
        (7, 7),
        (2, 7),
        (1, 7),
        (1, 7),
        (1, 7),
        (1, 2),
        (0, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (1, 7),
        (1, 2),
        (0, 7),
        (0, 7),
        (0, 2),
        (0, 1),
    ],
];
pub(crate) const PHASE_MASK: u32 = (1 << 20) - 1;

pub(crate) fn key_code(pitch: u16) -> u8 {
    let note = match (pitch >> 7) & 15 {
        0..=6 => 0,
        7 => 1,
        8 => 2,
        _ => 3,
    };
    ((pitch >> 11).to_le_bytes()[0] << 2) | note
}

fn pm_offset(fnum: u16, pm: u8, pms: u8) -> u16 {
    let column = if pm & 8 == 0 { pm & 7 } else { 7 - (pm & 7) };
    let (a, b) = PM_SHIFTS[usize::from(pms.min(5))][usize::from(column)];
    let f = fnum >> 4;
    let amount = (((f >> a) + (f >> b)) << pms.saturating_sub(5)) >> 2;
    if pm & 16 == 0 {
        amount
    } else {
        amount.wrapping_neg()
    }
}

pub(crate) fn phase_increment(pitch: u16, pm: u8, pms: u8, dt_mul: u8) -> u32 {
    let fnum = pitch & 0x7ff;
    let pm_frequency = (fnum * 2).wrapping_add(pm_offset(fnum, pm, pms)) & 0xfff;
    let base = (u32::from(pm_frequency) << (pitch >> 11)) >> 2;
    let code = key_code(pitch).min(28);
    let detune = match (dt_mul >> 4) & 3 {
        0 => 0,
        magnitude => {
            let bias = [0, 0, 2, 3][usize::from(magnitude)];
            let x = (code >> 2) + 9 + bias;
            let mantissas = [[16, 17, 19, 20], [22, 24, 27, 29]];
            mantissas[usize::from(x & 1)][usize::from(code & 3)] >> (9 - (x >> 1))
        }
    };
    let base = (if dt_mul & 0x40 == 0 {
        base + detune
    } else {
        base.wrapping_sub(detune)
    }) & 0x1ffff;
    let mul = u32::from(dt_mul & 15);
    if mul == 0 {
        base >> 1
    } else {
        (base * mul) & PHASE_MASK
    }
}

/// Shared OPN log-sine and exponential ROM conversion (YM2612 spec).
pub(crate) fn operator_sample(phase: u32, modulation: i16, attenuation: u16) -> i16 {
    let [low, high, ..] = (phase >> 10).to_le_bytes();
    let angle = u16::from_le_bytes([low, high]).wrapping_add_signed(modulation) & 1023;
    let index = angle.to_le_bytes()[0];
    let index = if angle & 256 == 0 { index } else { !index };
    let log = LOG_SIN[usize::from(index)] + 4 * attenuation.min(1023);
    let magnitude = u32::from(4 * (1024 + EXP[usize::from(!log.to_le_bytes()[0])])) >> (log >> 8);
    let magnitude = i16::try_from(magnitude).expect("14-bit operator");
    if angle & 512 == 0 {
        magnitude
    } else {
        -magnitude
    }
}
