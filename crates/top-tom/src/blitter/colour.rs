// SPDX-License-Identifier: MPL-2.0

use super::registers::{ADDDSEL, PATDSEL, TOPBEN};

pub(super) fn align(previous: u64, current: u64, shift: u32, phrase: bool) -> u64 {
    match (shift, phrase) {
        (0, _) => current,
        (_, true) => (previous << (64 - shift)) | (current >> shift),
        (_, false) => ((previous & 255) << (8 - shift)) | ((current & 255) >> shift),
    }
}

pub(super) fn select(cmd: u32, source: u64, destination: u64, pattern: u64) -> u64 {
    if cmd & ADDDSEL != 0 {
        return add(cmd, source, destination);
    }
    if cmd & PATDSEL != 0 {
        return pattern;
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

#[expect(
    clippy::cast_sign_loss,
    reason = "both add results are clamped to unsigned ranges"
)]
fn add(cmd: u32, source: u64, destination: u64) -> u64 {
    let source = source.to_be_bytes();
    let destination = destination.to_be_bytes();
    let mut bytes = [0; 8];
    for ((s, d), output) in source
        .chunks_exact(2)
        .zip(destination.chunks_exact(2))
        .zip(bytes.chunks_exact_mut(2))
    {
        let lane = if cmd & TOPBEN != 0 {
            let s = i32::from(i16::from_be_bytes([s[0], s[1]]));
            let d = i32::from(u16::from_be_bytes([d[0], d[1]]));
            (s + d).clamp(0, 65535) as u16
        } else {
            let intensity =
                (i16::from(d[1]) + i16::from(i8::from_ne_bytes([s[1]]))).clamp(0, 255) as u8;
            let c = ((s[0] & 15) + (d[0] & 15)) & 15;
            let r = ((s[0] >> 4) + (d[0] >> 4)) << 4;
            u16::from_be_bytes([r | c, intensity])
        };
        output.copy_from_slice(&lane.to_be_bytes());
    }
    u64::from_be_bytes(bytes)
}

pub(super) fn merge(result: u64, background: u64, mask: u64) -> u64 {
    (result & mask) | (background & !mask)
}
