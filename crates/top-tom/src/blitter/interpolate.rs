// SPDX-License-Identifier: MPL-2.0

use core::cmp::Ordering;

use super::{
    colour::{adjust_intensity, saturate_word},
    registers::{
        B_CMD, B_IINC, B_PATD, B_SRCD, B_SRCZ1, B_SRCZ2, B_ZINC, Registers, TOPBEN, halves,
    },
};

pub(super) fn lanes(mut value: u64, mut f: impl FnMut(u16, u32) -> u16) -> u64 {
    let mut result = 0;
    for shift in [0, 16, 32, 48] {
        result |= u64::from(f((value & 0xffff) as u16, shift)) << shift;
        value >>= 16;
    }
    result
}

fn next(integer: u64, fraction: u64, gradient: u32, cry: bool) -> (u64, u64) {
    let (delta, fractional_delta) = halves(gradient);
    let mut next_fraction = 0;
    let next_integer = lanes(integer, |lane, shift| {
        let sum = u32::from(((fraction >> shift) & 0xffff) as u16) + u32::from(fractional_delta);
        next_fraction |= u64::from(sum & 0xffff) << shift;
        let carry = i32::from(sum > 0xffff);
        if cry {
            adjust_intensity(lane, delta, carry)
        } else {
            saturate_word(lane, delta, carry)
        }
    });
    (next_integer, next_fraction)
}

pub(super) fn intensity(regs: &Registers) -> (u64, u64) {
    next(
        regs.phrase(B_PATD),
        regs.phrase(B_SRCD),
        regs.0[B_IINC],
        regs.0[B_CMD] & TOPBEN == 0,
    )
}

pub(super) fn advance_depth(regs: &mut Registers) {
    let (integer, fraction) = next(
        regs.phrase(B_SRCZ1),
        regs.phrase(B_SRCZ2),
        regs.0[B_ZINC],
        false,
    );
    regs.set_phrase(B_SRCZ1, integer);
    regs.set_phrase(B_SRCZ2, fraction);
}

pub(super) fn depth_mask(source: u64, destination: u64, cmd: u32) -> u64 {
    lanes(source, |s, shift| {
        let bit = match s.cmp(&(((destination >> shift) & 0xffff) as u16)) {
            Ordering::Less => 18,
            Ordering::Equal => 19,
            Ordering::Greater => 20,
        };
        if cmd & (1 << bit) == 0 { u16::MAX } else { 0 }
    })
}
