// SPDX-License-Identifier: MPL-2.0

use super::{
    interpolate::{intensity, lanes},
    registers::{
        ADDDSEL, B_CMD, B_IINC, B_PATD, GOURD, GOURZ, PATDSEL, Registers, SRCSHADE, TOPBEN, halves,
    },
};

pub(super) fn align(previous: u64, current: u64, shift: u32, phrase: bool) -> u64 {
    match (shift, phrase) {
        (0, _) => current,
        (_, true) => (previous << (64 - shift)) | (current >> shift),
        (_, false) => ((previous & 255) << (8 - shift)) | ((current & 255) >> shift),
    }
}

pub(super) fn expansion_inhibit(source: u64, phrase: bool, next_count: u16) -> u64 {
    if phrase {
        let bits = source >> 56;
        (0..8).fold(0, |mask, byte| {
            mask | ((((bits >> byte) & 1) ^ 1) * 0xff) << (byte * 8)
        })
    } else if source & (1 << (next_count & 7)) == 0 {
        u64::MAX
    } else {
        0
    }
}

pub(super) fn compare_inhibit(
    operand: u64,
    pattern: u64,
    bpp: u32,
    phrase: bool,
    source: bool,
) -> u64 {
    let matches = |value, key| value == key || (source && matches!(bpp, 8 | 16) && value == 0);
    if bpp == 16 {
        lanes(operand, |value, shift| {
            let key = (pattern >> shift) as u16;
            let hit = value
                .to_le_bytes()
                .into_iter()
                .zip(key.to_le_bytes())
                .all(|(value, key)| matches(value, key));
            u16::from(hit).wrapping_neg()
        })
    } else if phrase || bpp == 8 {
        let mut bytes = operand.to_le_bytes();
        for (value, key) in bytes.iter_mut().zip(pattern.to_le_bytes()) {
            *value = u8::from(matches(*value, key)).wrapping_neg();
        }
        u64::from_le_bytes(bytes)
    } else {
        0
    }
}

pub(super) fn select(regs: &Registers, source: u64, destination: u64) -> u64 {
    let cmd = regs.0[B_CMD];
    let (delta, _) = halves(regs.0[B_IINC]);
    let source = if cmd & SRCSHADE != 0 {
        lanes(source, |lane, _| adjust_intensity(lane, delta, 0))
    } else {
        source
    };
    if cmd & ADDDSEL != 0 {
        return match cmd {
            _ if cmd & GOURD != 0 => intensity(regs).0,
            _ if cmd & SRCSHADE != 0 => add(cmd, u64::from(delta) * 0x0001_0001_0001_0001, source),
            _ if cmd & GOURZ != 0 => lanes(source, |lane, _| lane.wrapping_add(lane)),
            _ => add(cmd, source, destination),
        };
    }
    if cmd & PATDSEL != 0 {
        return regs.phrase(B_PATD);
    }
    let truth = [
        !source & !destination,
        !source & destination,
        source & !destination,
        source & destination,
    ];
    truth.into_iter().enumerate().fold(0, |result, (i, term)| {
        if cmd & (1 << (21 + i)) != 0 {
            result | term
        } else {
            result
        }
    })
}

fn add(cmd: u32, source: u64, destination: u64) -> u64 {
    lanes(source, |s, shift| {
        let d = ((destination >> shift) & 0xffff) as u16;
        if cmd & TOPBEN != 0 {
            saturate_word(d, s, 0)
        } else {
            let c = ((s & 0xf00) + (d & 0xf00)) & 0xf00;
            let r = ((s & 0xf000).wrapping_add(d & 0xf000)) & 0xf000;
            r | c | (adjust_intensity(d, s, 0) & 255)
        }
    })
}

#[expect(clippy::cast_sign_loss, reason = "clamped to the lane range")]
pub(super) fn saturate_word(integer: u16, delta: u16, carry: i32) -> u16 {
    (i32::from(integer) + i32::from(i16::from_ne_bytes(delta.to_ne_bytes())) + carry)
        .clamp(0, 65535) as u16
}

#[expect(clippy::cast_sign_loss, reason = "clamped to the intensity range")]
pub(super) fn adjust_intensity(lane: u16, delta: u16, carry: i32) -> u16 {
    let signed = i32::from(i8::from_ne_bytes([delta.to_le_bytes()[0]]));
    let low = (i32::from(lane & 255) + signed + carry).clamp(0, 255) as u16;
    (lane & 0xff00) | low
}

pub(super) fn merge(result: u64, background: u64, mask: u64) -> u64 {
    (result & mask) | (background & !mask)
}
