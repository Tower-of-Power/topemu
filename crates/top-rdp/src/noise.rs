// SPDX-License-Identifier: MPL-2.0
//! The noise source: three shift registers that run on the RCP clock.
//!
//! 1. The combiner's noise input is three bits, one from each register. The
//!    registers have 29, 28 and 27 bits (`hardware-verified` \[8], from
//!    pictures that a console drew).
//! 2. They step once for each RCP clock from power on, also while nothing is
//!    drawn (`derived` from the captures in \[8]). In each capture two registers
//!    can be recovered. Both have made the same number of steps since the state
//!    of [`Noise::default`], 161 to 257 million. Four pictures drawn one after
//!    the other are 1787 steps apart, more than the 1016 pixels of each.
//! 3. Where the dither and the alpha comparison take their noise is not known
//!    (U-5140). Here they take other bits of the same registers.

use top_state::pod_struct;

/// A shift register. Bit 0 of its state is the output, and each step puts the
/// parity of the bits in `taps` on top.
struct Register {
    bits: u32,
    taps: u32,
}

const REGISTERS: [Register; 3] = [
    Register {
        bits: 29,
        taps: 1 << 27 | 1,
    },
    Register {
        bits: 28,
        taps: 1 << 25 | 1,
    },
    Register {
        bits: 27,
        taps: 1 << 26 | 1 << 25 | 1 << 22 | 1,
    },
];

/// Up to this many clocks, single steps are faster than a jump.
const SHORT: u64 = 256;

impl Register {
    const fn step(&self, state: u32) -> u32 {
        state >> 1 | ((state & self.taps).count_ones() & 1) << (self.bits - 1)
    }

    /// Product of two polynomials over one bit, modulo the one of the
    /// register: `x^bits` equals `taps`.
    fn multiply(&self, first: u32, second: u32) -> u32 {
        (0..self.bits).rev().fold(0, |product, bit| {
            let carry = product >> (self.bits - 1) & 1;
            let shifted = (product << 1) & ((1 << self.bits) - 1);
            let reduced = if carry == 0 {
                shifted
            } else {
                shifted ^ self.taps
            };
            if second >> bit & 1 == 0 {
                reduced
            } else {
                reduced ^ first
            }
        })
    }

    /// The state after `clocks` steps. The output that many steps ahead is a
    /// sum of the bits in the state. The power `x^clocks` says which ones.
    fn jump(&self, state: u32, mut clocks: u64) -> u32 {
        let (mut power, mut square) = (1, 2);
        while clocks != 0 {
            if clocks & 1 != 0 {
                power = self.multiply(power, square);
            }
            square = self.multiply(square, square);
            clocks >>= 1;
        }
        let mut window = state;
        (0..self.bits).fold(0, |result, bit| {
            let output = (window & power).count_ones() & 1;
            window = self.step(window);
            result | output << bit
        })
    }
}

/// State of the three registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Noise {
    registers: [u32; 3],
}

impl Default for Noise {
    /// Power on: all bits set, and in the third register one step after that
    /// (`derived`, rule 2). No capture shows this moment. The evidence is that
    /// from here the least step counts of the two registers in a capture are
    /// the same number, which chance gives in one of 2^27 cases. With all bits
    /// set in the third register too, its counts would be one too high.
    fn default() -> Self {
        Self {
            registers: [0x1fff_ffff, 0x0fff_ffff, 0x03ff_ffff],
        }
    }
}

impl Noise {
    /// The registers, for a capture.
    pub(crate) const fn registers(&self) -> [u32; 3] {
        self.registers
    }

    /// The state with these registers. Bits that a register does not have are
    /// dropped.
    pub(crate) fn from_registers(registers: [u32; 3]) -> Self {
        Self {
            registers: core::array::from_fn(|index| {
                registers[index] & ((1 << REGISTERS[index].bits) - 1)
            }),
        }
    }

    /// One RCP clock: [`Register::step`] of the three registers, with their
    /// few taps written out. It runs once or twice for each pixel.
    pub(crate) const fn step(&mut self) {
        let [a, b, c] = self.registers;
        self.registers = [
            a >> 1 | ((a ^ a >> 27) & 1) << 28,
            b >> 1 | ((b ^ b >> 25) & 1) << 27,
            c >> 1 | ((c ^ c >> 22 ^ c >> 25 ^ c >> 26) & 1) << 26,
        ];
    }

    /// Lets time pass.
    pub fn pass(&mut self, clocks: u64) {
        if clocks <= SHORT {
            for _ in 0..clocks {
                self.step();
            }
            return;
        }
        for (state, register) in self.registers.iter_mut().zip(&REGISTERS) {
            *state = register.jump(*state, clocks);
        }
    }

    /// One bit of each register, the first register on top.
    fn bits(&self, at: u32) -> i32 {
        self.registers
            .iter()
            .fold(0, |bits, state| bits << 1 | i32::from(state >> at & 1 != 0))
    }

    /// The noise input of the combiner (rule 1).
    pub(crate) fn combiner(&self) -> i32 {
        self.bits(0) << 6 | 0x20
    }

    /// Three bits for each colour channel (rule 3).
    pub(crate) fn color(&self) -> [i32; 3] {
        [4, 10, 16].map(|at| self.bits(at))
    }

    /// Three bits for the alpha (rule 3).
    pub(crate) fn alpha(&self) -> i32 {
        self.bits(22)
    }

    /// Eight bits for the alpha comparison (rule 3).
    pub(crate) fn threshold(&self) -> i32 {
        self.bits(7) << 5 | self.bits(13) << 2 | self.bits(19) >> 1
    }
}

pod_struct!(Noise { 1 => registers: [u32; 3] });

#[cfg(test)]
mod tests {
    use super::{Noise, REGISTERS, Register};

    /// The captures of \[8]. The states follow from their pixels, and the
    /// number of steps from the states. The pictures leave one register open.
    #[test]
    fn captures() {
        for (clocks, expected) in [
            (161_302_898, [Some(0x0ccc_bd69), None, Some(0x018c_3d2f)]),
            (161_304_685, [Some(0x049b_00fc), None, Some(0x0620_f2fd)]),
            (161_306_472, [Some(0x0ac7_c2e9), None, Some(0x0179_699d)]),
            (161_308_259, [Some(0x1d80_4a64), None, Some(0x045f_6b41)]),
            (256_586_636, [Some(0x09bd_bd5a), Some(0x0740_e2ec), None]),
        ] {
            let mut noise = Noise::default();
            noise.pass(clocks);
            for (state, expected) in noise.registers.into_iter().zip(expected) {
                assert_eq!(state, expected.unwrap_or(state), "{clocks}");
            }
        }
    }

    #[test]
    fn a_jump_is_many_steps() {
        for clocks in [0, 1, 2, 28, 29, 30, 257, 1787, 20_000] {
            let mut noise = Noise::default();
            for _ in 0..clocks {
                noise.step();
            }
            let jumped = Noise::default().registers;
            for ((state, register), jumped) in noise.registers.iter().zip(&REGISTERS).zip(jumped) {
                assert_eq!(register.jump(jumped, clocks), *state, "{clocks}");
            }
        }
    }

    #[test]
    fn a_step_uses_the_taps() {
        let mut noise = Noise::default();
        for _ in 0..1000 {
            let expected: [u32; 3] =
                core::array::from_fn(|index| REGISTERS[index].step(noise.registers[index]));
            noise.step();
            assert_eq!(noise.registers, expected);
        }
    }

    #[test]
    fn the_period_is_the_longest() {
        for register in &REGISTERS {
            let Register { bits, .. } = register;
            assert_eq!(register.jump(1, (1 << bits) - 1), 1);
        }
    }
}
