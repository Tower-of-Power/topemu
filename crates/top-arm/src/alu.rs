// SPDX-License-Identifier: MPL-2.0
//! Barrel shifter, adder and multiplier timing (`armv4t` header, quirks 4 and 5).

/// Logical shift left by a register-specified amount (0..=255). `c` is the carry in.
#[must_use]
pub(crate) fn lsl(v: u32, n: u32, c: bool) -> (u32, bool) {
    match n {
        0 => (v, c),
        1..=31 => (v << n, (v >> (32 - n)) & 1 != 0),
        32 => (0, v & 1 != 0),
        _ => (0, false),
    }
}

#[must_use]
pub(crate) fn lsr(v: u32, n: u32, c: bool) -> (u32, bool) {
    match n {
        0 => (v, c),
        1..=31 => (v >> n, (v >> (n - 1)) & 1 != 0),
        32 => (0, v >> 31 != 0),
        _ => (0, false),
    }
}

#[must_use]
pub(crate) fn asr(v: u32, n: u32, c: bool) -> (u32, bool) {
    match n {
        0 => (v, c),
        1..=31 => ((v as i32).wrapping_shr(n) as u32, (v >> (n - 1)) & 1 != 0),
        _ => {
            let neg = v >> 31 != 0;
            (if neg { u32::MAX } else { 0 }, neg)
        }
    }
}

#[must_use]
pub(crate) fn ror(v: u32, n: u32, c: bool) -> (u32, bool) {
    if n == 0 {
        return (v, c);
    }
    let r = v.rotate_right(n & 31);
    (r, r >> 31 != 0)
}

/// Rotate right by one through the carry (`ROR #0` in an immediate shift).
#[must_use]
pub(crate) fn rrx(v: u32, c: bool) -> (u32, bool) {
    ((v >> 1) | (u32::from(c) << 31), v & 1 != 0)
}

/// `a + b + carry_in` with the carry out and the signed overflow.
#[must_use]
pub(crate) fn add_with_carry(a: u32, b: u32, carry_in: bool) -> (u32, bool, bool) {
    let wide = u64::from(a) + u64::from(b) + u64::from(carry_in);
    let r = wide as u32;
    let overflow = (!(a ^ b) & (a ^ r)) >> 31 != 0;
    (r, wide >> 32 != 0, overflow)
}

/// Internal cycles `m` of a multiply, from the multiplier operand `rs` (`armv4t` header, cycle
/// timing table). `signed` selects the all-ones test as well as the all-zeros test.
#[must_use]
pub(crate) fn multiply_cycles(rs: u32, signed: bool) -> u32 {
    let fits = |mask: u32| {
        let top = rs & mask;
        top == 0 || (signed && top == mask)
    };
    if fits(0xFFFF_FF00) {
        1
    } else if fits(0xFFFF_0000) {
        2
    } else if fits(0xFF00_0000) {
        3
    } else {
        4
    }
}
