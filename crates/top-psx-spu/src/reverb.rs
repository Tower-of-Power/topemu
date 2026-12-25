// SPDX-License-Identifier: MPL-2.0
//! The reverberation unit (crate header, notes 12 and 13).

use crate::{SoundMemory, Watch, saturate, voice::ADDRESS};
use top_state::pod_struct;

/// Registers from `0x1f80_1dc0`, by halfword. Where a pair exists, the
/// left one comes first.
mod register {
    pub(super) const PASS_BACK: [usize; 2] = [0, 1];
    pub(super) const REFLECT: usize = 2;
    pub(super) const COMB: [usize; 4] = [3, 4, 5, 6];
    pub(super) const WALL: usize = 7;
    pub(super) const PASS: [usize; 2] = [8, 9];
    pub(super) const SAME: usize = 10;
    pub(super) const COMB_AT: [usize; 4] = [12, 14, 20, 22];
    pub(super) const SAME_FROM: usize = 16;
    pub(super) const OTHER: usize = 18;
    pub(super) const OTHER_FROM: usize = 24;
    pub(super) const PASS_AT: [usize; 2] = [26, 28];
    pub(super) const INPUT: usize = 30;
}

/// Every second weight of the 39-tap filter; the ones between are zero
/// except the middle one, which is one half.
const TAPS: [i32; 20] = [
    -0x001, 0x002, -0x00a, 0x023, -0x067, 0x10a, -0x268, 0x534, -0xb90, 0x2806, 0x2806, -0xb90,
    0x534, -0x268, 0x10a, -0x067, 0x023, -0x00a, 0x002, -0x001,
];

/// State of the unit besides its work area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reverb {
    /// Input of the last 64 samples, left and right.
    input: [[i16; 64]; 2],
    /// Output of the last 32 rounds, left and right.
    output: [[i16; 32]; 2],
    /// Samples counted, modulo 64.
    position: u8,
    /// Present halfword address in the work area.
    pub(crate) address: u32,
}

pod_struct!(Reverb {
    1 => input: [[i16; 64]; 2], 2 => output: [[i16; 32]; 2], 3 => position: u8 => 0 .. 64,
    4 => address: u32,
});

/// The work area as the unit sees it for one sample.
struct Area<'a> {
    memory: &'a mut SoundMemory,
    watch: &'a mut Watch,
    base: u32,
    address: u32,
    writes: bool,
}

impl Area<'_> {
    /// The halfword address of an offset (note 13).
    const fn at(&self, offset: u32) -> u32 {
        let sum = self.address + (offset & ADDRESS);
        if sum > ADDRESS {
            (sum + self.base) & ADDRESS
        } else {
            sum
        }
    }

    fn read(&mut self, offset: u32) -> i32 {
        let at = self.at(offset);
        self.watch.check(at);
        i32::from(self.memory.get(at as usize) as i16)
    }

    fn write(&mut self, offset: u32, value: i32) {
        if self.writes {
            let at = self.at(offset);
            self.watch.check(at);
            self.memory.set(at as usize, value as u16);
        }
    }
}

/// Changes the sign; the lowest number becomes the highest.
const fn negate(value: i32) -> i32 {
    if value == -0x8000 { 0x7fff } else { -value }
}

fn clamp(value: i32) -> i32 {
    i32::from(saturate(value))
}

impl Reverb {
    pub(crate) const RESET: Self = Self {
        input: [[0; 64]; 2],
        output: [[0; 32]; 2],
        position: 0,
        address: 0,
    };

    pub(crate) const fn is_valid(&self) -> bool {
        self.position < 64 && self.address <= ADDRESS
    }

    /// Runs one sample. `registers` starts at the first register of the
    /// unit, `base` is the halfword address of the work area.
    pub(crate) fn step(
        &mut self,
        input: [i16; 2],
        registers: &[u16],
        base: u32,
        writes: bool,
        memory: &mut SoundMemory,
        watch: &mut Watch,
    ) -> [i32; 2] {
        let position = usize::from(self.position);
        for (ring, sample) in self.input.iter_mut().zip(input) {
            ring[position] = sample;
        }
        // Left in the odd samples, right in the even ones after them.
        let side = usize::from(self.position % 2 == 0);
        let area = Area {
            memory,
            watch,
            base,
            address: self.address,
            writes,
        };
        let sample = round(side, self.halve(side), registers, area);
        let newest = position / 2;
        self.output[side][newest] = sample;
        if side == 1 {
            self.address = (self.address + 1) & ADDRESS;
            if self.address == 0 {
                self.address = base;
            }
        }
        self.position = (self.position + 1) % 64;

        let mut output = [0; 2];
        output[side] = self.double(side, newest);
        // The other side is between two rounds: the middle tap alone.
        let other = 1 - side;
        output[other] = i32::from(self.output[other][(newest + 32 - 10) % 32]);
        output
    }

    /// The filtered input of one side, up to the present sample.
    fn halve(&self, side: usize) -> i32 {
        let ring = &self.input[side];
        let ago = |samples: usize| {
            let at = (usize::from(self.position) + 64 - samples) % 64;
            i32::from(ring[at])
        };
        let outer: i32 = (0..)
            .step_by(2)
            .zip(TAPS)
            .map(|(at, tap)| ago(at) * tap)
            .sum();
        clamp((outer + ago(19) * 0x4000) >> 15)
    }

    /// The filtered output of one side at its newest round.
    fn double(&self, side: usize, newest: usize) -> i32 {
        let ring = &self.output[side];
        let sum: i32 = (0..)
            .zip(TAPS)
            .map(|(ago, tap): (usize, i32)| i32::from(ring[(newest + 32 - ago) % 32]) * tap)
            .sum();
        clamp(sum >> 14)
    }
}

/// One round of one side: the reflections, the four echoes and the two
/// all-pass filters (note 12).
fn round(side: usize, input: i32, registers: &[u16], mut area: Area<'_>) -> i16 {
    let factor = |register: usize| i32::from(registers[register] as i16);
    let offset = |register: usize| u32::from(registers[register]) << 2;
    let reflect = factor(register::REFLECT);
    let wall = factor(register::WALL);
    let input = (input * factor(register::INPUT + side)) >> 14;

    let mut reflection = |from: usize, to: usize| {
        let echo = (area.read(offset(from)) * wall) >> 14;
        let target = clamp((echo + input) >> 1);
        let before = area.read(offset(to).wrapping_sub(1));
        let kept = match (reflect, before) {
            (-0x8000, -0x8000) => 0,
            (-0x8000, _) => -0x1_0000 * before,
            _ => (0x8000 - reflect) * before,
        };
        clamp((((target * reflect) >> 14) + (kept >> 14)) >> 1)
    };
    let same = reflection(register::SAME_FROM + side, register::SAME + side);
    let other = reflection(register::OTHER_FROM + (side ^ 1), register::OTHER + side);
    area.write(offset(register::SAME + side), same);
    area.write(offset(register::OTHER + side), other);

    let mut comb = 0;
    for (volume, at) in register::COMB.into_iter().zip(register::COMB_AT) {
        comb += (area.read(offset(at + side)) * factor(volume)) >> 14;
    }

    let [first, second] = register::PASS.map(factor);
    let [first_at, second_at] = register::PASS_AT.map(|at| registers[at + side]);
    let [first_back, second_back] = register::PASS_BACK.map(|back| registers[back]);
    let mut delayed = |at: u16, back: u16| area.read(u32::from(at.wrapping_sub(back)) << 2);
    let first_old = delayed(first_at, first_back);
    let second_old = delayed(second_at, second_back);

    let into_first = clamp((comb + ((first_old * negate(first)) >> 14)) >> 1);
    let feed = ((into_first * first) >> 14) + ((second_old * negate(second)) >> 14);
    let into_second = clamp(first_old + (feed >> 1));
    area.write(u32::from(first_at) << 2, into_first);
    area.write(u32::from(second_at) << 2, into_second);
    saturate(second_old + ((into_second * second) >> 15))
}
