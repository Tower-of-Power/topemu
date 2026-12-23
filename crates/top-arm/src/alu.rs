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

/// Carry path of the GBA Booth multiplier (GBA-3 and hardware research G4).
/// Compute the carry-save pair only: the architectural product can use the
/// host multiply. The low two bits finalized by each compressor feed the
/// eventual shifter while the other bits feed back into the array.
///
/// The array starts with the lowest multiplier bit already applied: when it is
/// set the carry rail holds the inverted multiplicand. Both rails enter the
/// first adder one place down, so digit `d` is the Booth chunk `Rs[2d+2:2d]`
/// and the result bits sit one place lower than in the product.
pub(crate) fn gba_multiply_carry(
    rm: u32,
    rs: u32,
    accumulator: u64,
    signed: bool,
    long: bool,
    iterations: u32,
) -> bool {
    const LOW_33: u64 = (1 << 33) - 1;

    if !long && iterations == 4 {
        return rs >> 30 == 2;
    }

    let multiplicand = if signed {
        i64::from(rm as i32)
    } else {
        i64::from(rm)
    };
    let stream = if signed {
        i64::from(rs as i32)
    } else {
        i64::from(rs)
    };
    let mut sum = (accumulator >> 1) & LOW_33;
    let mut upper = accumulator >> 34;
    let mut carry = if rs & 1 == 0 {
        0
    } else {
        (!multiplicand >> 1) as u64 & LOW_33
    };
    let mut finished = 0;
    for digit in 0..(iterations * 4) {
        let chunk = ((stream >> (2 * digit)) & 7) as u8;
        let coefficient =
            i64::from((chunk >> 1) & 1) + i64::from(chunk & 1) - i64::from(chunk >> 2) * 2;
        let product = (multiplicand * coefficient) as u64;
        // A negative Booth digit supplies an inverted addend and inserts its
        // correction bit where the carry rail shifts a zero into bit 0.
        let subtract = coefficient < 0;
        let row = product.wrapping_sub(u64::from(subtract));
        let x = row & LOW_33;
        let partial = sum ^ x ^ carry;
        let majority = (sum & x) | ((sum | x) & carry);
        let shifted = (majority << 1) | u64::from(subtract);
        finished |= (shifted & 3) << (2 * digit);

        // Sign correction on the two highest slice bits. The accumulator
        // feeds two more high bits into the top of the array at each step.
        let sign_column = (upper & 1) + (1 ^ ((carry >> 32) & 1)) + (1 ^ ((row >> 33) & 1));
        sum = (partial >> 2) | (sign_column << 31);
        carry = (shifted >> 2) | ((1 ^ ((upper >> 1) & 1)) << 32);
        upper >>= 2;
    }
    let carry_path = finished | (carry << (8 * iterations));
    let shifter_bit = if iterations == 4 { 62 } else { 30 };
    (carry_path >> shifter_bit) & 1 != 0
}
