// SPDX-License-Identifier: MPL-2.0
//! Fractional datapath and Appendix I's branch equations (crate notes 2–6).

pub(crate) const N: u8 = 0x10;
pub(crate) const V: u8 = 0x08;
pub(crate) const C: u8 = 0x04;
pub(crate) const Z: u8 = 0x02;
pub(crate) const X: u8 = 0x01;
const MASK: i32 = 0xf_ffff;
const MIN: i32 = -0x8_0000;
const MAX: i32 = 0x7_ffff;

const MULT1: u8 = 1 << 0;
const MULT2: u8 = 1 << 1;
const ALU1: u8 = 1 << 2;
const ALU2: u8 = 1 << 3;
const SHIFT: u8 = 1 << 4;

pub(crate) fn signed_sample(word: u16) -> i16 {
    i16::from_le_bytes(word.to_le_bytes())
}

pub(crate) fn sample_word(value: i32) -> u16 {
    let [low, high, _, _] = (value >> 4).to_le_bytes();
    u16::from_le_bytes([low, high])
}

const fn signed20(value: i32) -> i32 {
    (value << 12) >> 12
}

#[derive(Clone, Copy)]
pub(crate) struct Arithmetic(pub(crate) u16);

impl Arithmetic {
    const fn a(self) -> u16 {
        (self.0 >> 10) & 3
    }

    const fn b(self) -> u16 {
        (self.0 >> 8) & 3
    }

    const fn asel(self) -> u16 {
        (self.0 >> 4) & 15
    }

    const fn bsel(self) -> u16 {
        self.0 & 15
    }

    const fn uses_multiply(self) -> bool {
        self.a() == 3 || self.b() == 3
    }

    const fn uses_mult2(self) -> bool {
        self.0 & 0x1000 != 0
    }

    pub(crate) fn timing(self) -> u8 {
        1 + u8::from(self.uses_multiply()) + u8::from(self.asel() & 7 != 0)
    }

    pub(crate) fn requests(self, mask: u8) -> (u8, u8) {
        let mut requested = 0;
        if self.uses_multiply() {
            requested |= MULT1;
            if self.uses_mult2() {
                requested |= MULT2;
            }
        }
        if self.a() == 1 || self.b() == 1 {
            requested |= ALU1;
        }
        if self.a() == 2 || self.b() == 2 {
            requested |= ALU2;
        }
        if self.bsel() == 8 {
            requested |= SHIFT;
        }
        // OP_MASK runs from bit 4 (MULT1) to bit 0 (shift). The loader
        // consumes its requests low bit first, in operand array order.
        requested &= !(mask.reverse_bits() >> 3);
        let count = match (self.0 >> 13) & 3 {
            0 if requested & (ALU1 | ALU2) != 0 => 4,
            count => count.to_le_bytes()[0],
        };
        (requested, count + u8::from(requested & SHIFT != 0))
    }

    pub(crate) fn compute(self, acc: i32, flags: u8, operands: [u16; 5]) -> (i32, u8) {
        let [mult1, mult2, alu1, alu2, shift] = operands;
        let carry = flags & C != 0;
        let asel = self.asel();
        let acsbu = matches!(asel, 3 | 5);
        let product = if self.uses_multiply() {
            let operand = if self.uses_mult2() {
                mult2
            } else if acsbu {
                u16::from(carry) << 15
            } else {
                sample_word(acc)
            };
            let full = i32::from(signed_sample(mult1)) * i32::from(signed_sample(operand));
            signed20(full >> 11)
        } else {
            0
        };
        let mux = [
            acc,
            i32::from(signed_sample(alu1)) << 4,
            i32::from(signed_sample(alu2)) << 4,
            product,
        ];
        let a = mux[usize::from(self.a())];
        let b = if acsbu {
            i32::from(carry) << 4
        } else {
            mux[usize::from(self.b())]
        };
        let (y, mut next_flags) = alu(asel, a, b);
        let (shift, logical) = if self.bsel() == 8 {
            (shift & 15, shift & 16 != 0)
        } else {
            (self.bsel(), asel & 8 != 0)
        };
        let result = barrel(shift, logical, y, &mut next_flags);
        (result, next_flags)
    }
}

fn alu(asel: u16, a: i32, b: i32) -> (i32, u8) {
    // Use a full-width signed result for V and a separate unsigned carry
    // chain for C. Subtraction uses carry out of the complemented adder.
    let (full, carry) = match asel {
        1 => (-b, b == 0),
        2 | 3 => (a + b, (a & MASK) + (b & MASK) > MASK),
        4 | 5 => (a - b, (a & MASK) >= (b & MASK)),
        6 => (a + 1, a & MASK == MASK),
        7 => (a - 1, a != 0),
        9 => (!a, false),
        10 => (a & b, false),
        11 => (!(a & b), false),
        12 => (a | b, false),
        13 => (!(a | b), false),
        14 => (a ^ b, false),
        15 => (!(a ^ b), false),
        _ => (a, false),
    };
    let y = signed20(full);
    let flags = (u8::from(y < 0) * N)
        | (u8::from(full != y) * V)
        | (u8::from(carry) * C)
        | (u8::from(y >> 4 == 0) * Z)
        | (u8::from(y.trailing_zeros() >= 4) * X);
    (y, flags)
}

fn barrel(shift: u16, logical: bool, y: i32, flags: &mut u8) -> i32 {
    match shift {
        1..=5 => signed20(y << shift),
        6 => signed20(y << 8),
        7 if *flags & V != 0 => {
            if *flags & N != 0 {
                MAX
            } else {
                MIN
            }
        }
        8 => {
            // U-1053: rotate the sample field, retain its guard bits and
            // copy the former sign bit to C.
            *flags = (*flags & !C) | if y < 0 { C } else { 0 };
            let rotated = sample_word(y).rotate_left(1);
            (i32::from(signed_sample(rotated)) << 4) | (y & 15)
        }
        9..=15 => {
            const RIGHT: [u8; 7] = [16, 8, 5, 4, 3, 2, 1];
            let input = if logical { y & MASK } else { y };
            input >> RIGHT[usize::from(shift - 9)]
        }
        _ => y,
    }
}

pub(crate) fn branch(word: u16, flags: u8) -> bool {
    let mode = (word >> 13) & 3;
    let select = word & 0x1000 != 0;
    let mask = (word >> 10) & 3;
    let negative = flags & N != 0;
    let overflow = flags & V != 0;
    let carry = flags & C != 0;
    let zero = flags & Z != 0;
    let guard_zero = flags & X != 0;
    match mode {
        // Really_Dcare suppresses Md12_Success for mask zero. The two
        // Super_Duper terms can succeed only in mode 01.
        1 | 2 if mask == 0 => mode == 1 && ((zero && guard_zero) != select),
        1 | 2 => {
            let (high, low) = if select {
                (carry, zero)
            } else {
                (negative, overflow)
            };
            let polarity = mode == 1;
            (mask & 2 == 0 || high == polarity) && (mask & 1 == 0 || low == polarity)
        }
        3 if !select => {
            let success = (negative ^ overflow) || (mask & 1 != 0 && zero);
            success ^ (mask & 2 != 0)
        }
        3 => match mask {
            0 => carry && !zero,
            1 => !carry || zero,
            2 => guard_zero,
            _ => !guard_zero,
        },
        _ => false,
    }
}
