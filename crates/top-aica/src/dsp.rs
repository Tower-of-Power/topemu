// SPDX-License-Identifier: MPL-2.0
//! # DSP: effects program
//!
//! ## Overview
//!
//! [`Dsp`] runs a program of 128 steps for each output sample. A step can
//! read an input, multiply and add, write a result to a work buffer or to an
//! output, and use a ring buffer in the sound memory for delays. The program,
//! its coefficients and its address offsets are registers.
//!
//! ## Register map
//!
//! | Offset | Contents |
//! |---|---|
//! | `3000..=31FF` | 128 coefficients of 13 bits, in bits 15 to 3 |
//! | `3200..=32FF` | 64 word offsets into the ring buffer |
//! | `3400..=3BFF` | 128 steps of four words, the highest word first |
//! | `4000..=43FF` | 128 work values: bits 7 to 0, then bits 23 to 8 |
//! | `4400..=44FF` | 32 values read from the sound memory, in the same form |
//! | `4500..=457F` | 16 inputs of 20 bits: bits 3 to 0, then bits 19 to 4 |
//! | `4580..=45BF` | 16 outputs |
//! | `45C0..=45C7` | 2 external inputs, read only |
//!
//! (official \[5] §8.4.5, confidence high)
//!
//! ## One step
//!
//! | Word | Bits | Field |
//! |---|---|---|
//! | 0 | 15..9, 8, 7..1 | work value to read, write work value, its number |
//! | 1 | 15, 14..13, 12..7, 6, 5..1 | X select, Y select, input to read, store the memory value, its number |
//! | 2 | 15, 14, 13, 12, 11..8 | absolute address, memory write, memory read, write output, its number |
//! | 2 | 7, 6, 5..4, 3, 2, 1, 0 | latch address, latch fraction, shift, latch Y, subtract, add zero, add the sum |
//! | 3 | 15, 14..9, 8, 7 | linear data, address offset number, add the latched address, next address |
//!
//! The fields and their meaning are official \[5] §8.1.1.8, confidence high.
//! The bit positions match \[6] (single-source). In particular the address
//! selector has six bits, as in the program overview of \[1] and \[5].
//!
//! The order inside a step (official \[5] for the parts, inferred for the
//! order):
//!
//! 1. The memory value requested two steps before can go to the input buffer.
//!    This delay agrees with \[6] within a sample. Visibility to a read in
//!    the same step and carry across samples remain open (U-5258).
//! 2. The input is chosen, and widened to 24 bits.
//! 3. The shifter takes the sum of the step before: ×1 or ×2, limited to 24
//!    bits, or ×2 or ×1 without a limit (shift 0 to 3).
//! 4. The new sum is X × Y / 2^12 plus or minus a work value or the old sum.
//! 5. The result of the shifter goes to the work buffer, an output, the sound
//!    memory and the two address latches. Latched values count from the next
//!    step on.
//!
//! ## Behaviour and quirks
//!
//! 1. **Ring buffer.** A counter goes down by one each sample and starts again
//!    from the length. Every address outside a table is relative to it, and so
//!    is the number of every work value. The 12-bit ring base pointer (`RBP`)
//!    selects 2 KiB pages across the full 8 MiB address space
//!    (`0000_0000..=007F_F800`), wrapping modulo [`WaveRamGeometry::bytes`]
//!    (2 MiB on Dreamcast, 8 MiB on NAOMI). (official \[5], confidence high;
//!    8 MiB wrap single-source \[7]\[8])
//! 2. **Memory** is reached in the steps 1, 3, 5 and so on; requests in the
//!    others are ignored here. (official \[5] forbids them)
//! 3. **Packed data.** Without the linear bit a memory word holds a sign, four
//!    bits of exponent and eleven of fraction. The exponent counts how often
//!    the value could be doubled. (inferred from the SCSP, confidence medium,
//!    U-5258)
//! 4. **Interpolation.** Shift 3 also changes what the latches take: the
//!    fraction is the low 12 bits of the result and the address the high 12.
//!    Otherwise the fraction is the high 13 bits, and the address is the top
//!    byte of the input. (official \[5] table 8-20, confidence high)
//!
//! ## Known unknowns
//!
//! U-5258.
//!
//! References are those of the crate header.
// Register words and bit fields: every cast keeps the bits it needs.
#![allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]

use top_state::{MemBlock, pod_struct};

use crate::geometry::WaveRamGeometry;
use crate::mixer::DSP_INPUTS;

/// Steps of the program.
pub const STEPS: usize = 128;
/// First offset of the DSP registers.
pub const DSP_FIRST: u32 = 0x3000;
/// Last offset of the DSP registers.
pub const DSP_LAST: u32 = 0x45C7;

/// Reads the low `bits` bits of `value` as a signed number.
const fn signed(value: i32, bits: u32) -> i32 {
    let spare = 32 - bits;
    (value << spare) >> spare
}

/// Limits a value to 24 bits.
fn limited(value: i32) -> i32 {
    value.clamp(-0x80_0000, 0x7F_FFFF)
}

/// Packs a 24-bit value into a memory word (quirk 3).
#[must_use]
pub fn pack(value: i32) -> u16 {
    let value = signed(value, 24);
    // Equal bits below the sign, at most 12.
    let same = (value ^ (value >> 31)).leading_zeros() - 9;
    let exponent = same.min(12);
    // At 12 the fraction has no hidden bit, so it moves one place less.
    let fraction = (value << exponent.min(11)) >> 11;
    let sign = u16::from(value < 0) << 15;
    sign | low((exponent as i32) << 11) | low(fraction & 0x7FF)
}

/// Unpacks a memory word into a 24-bit value (quirk 3).
#[must_use]
pub fn unpack(word: u16) -> i32 {
    let exponent = u32::from(field(word, 11, 4));
    let negative = word & 0x8000 != 0;
    let sign = if negative { -1 << 23 } else { 0 };
    // The bit below the sign differs from it, unless the value is tiny.
    let hidden = if (exponent < 12) == negative {
        0
    } else {
        1 << 22
    };
    let value = sign | hidden | (i32::from(word & 0x7FF) << 11);
    value >> exponent.min(11)
}

/// `count` bits of `word` from bit `at`.
const fn field(word: u16, at: u32, count: u32) -> u16 {
    (word >> at) & ((1 << count) - 1)
}

/// The low 16 bits.
const fn low(value: i32) -> u16 {
    let [a, b, ..] = value.to_le_bytes();
    u16::from_le_bytes([a, b])
}

/// The program, its data and its state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dsp {
    coefficients: [u16; STEPS],
    offsets: [u16; 64],
    program: [[u16; 4]; STEPS],
    work: [i32; STEPS],
    memory_values: [i32; 32],
    inputs: [i32; DSP_INPUTS],
    outputs: [i16; 16],
    external: [i16; 2],
    /// Counts down through the ring buffer.
    counter: u32,
    /// The sum, 26 bits.
    sum: i32,
    /// Latched Y value, 24 bits.
    y: i32,
    /// Latched fraction, 13 bits.
    fraction: i32,
    /// Latched address, 12 bits.
    address: i32,
    /// Memory values on their way, by the step that can store them.
    arriving: [i32; 4],
}

pod_struct!(Dsp {
    1 => coefficients: [u16; STEPS],
    2 => offsets: [u16; 64],
    3 => program: [[u16; 4]; STEPS],
    4 => work: [i32; STEPS],
    5 => memory_values: [i32; 32],
    6 => inputs: [i32; DSP_INPUTS],
    7 => outputs: [i16; 16],
    8 => external: [i16; 2],
    9 => counter: u32,
    10 => sum: i32 => (-(1 << 25))..(1 << 25),
    11 => y: i32 => (-(1 << 23))..(1 << 23),
    12 => fraction: i32 => (-0x1000)..0x1000,
    13 => address: i32 => 0..0x1000,
    14 => arriving: [i32; 4],
});

/// A value in two registers: `low_bits` bits in the first, the rest in the
/// second.
fn split_read(value: i32, second: bool, low_bits: u32) -> u16 {
    if second {
        low(value >> low_bits)
    } else {
        low(value & ((1 << low_bits) - 1))
    }
}

/// As [`split_read`], the other way.
fn split_write(old: i32, second: bool, low_bits: u32, value: u16) -> i32 {
    let mask = (1 << low_bits) - 1;
    if second {
        (signed(i32::from(value), 16) << low_bits) | (old & mask)
    } else {
        (old & !mask) | (i32::from(value) & mask)
    }
}

impl Dsp {
    /// Whether the stored values have the 24 bits that the program gives
    /// them. A saved state is checked with it.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.work
            .iter()
            .chain(&self.memory_values)
            .chain(&self.arriving)
            .all(|&value| value == signed(value, 24))
    }

    /// Everything clear.
    pub const RESET: Self = Self {
        coefficients: [0; STEPS],
        offsets: [0; 64],
        program: [[0; 4]; STEPS],
        work: [0; STEPS],
        memory_values: [0; 32],
        inputs: [0; DSP_INPUTS],
        outputs: [0; 16],
        external: [0; 2],
        counter: 0,
        sum: 0,
        y: 0,
        fraction: 0,
        address: 0,
        arriving: [0; 4],
    };

    /// The 16 outputs.
    #[must_use]
    pub const fn outputs(&self) -> &[i16; 16] {
        &self.outputs
    }

    /// The register at `offset`. `None` when the DSP has none there.
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u16> {
        let at = (offset & 0xFFF) as usize / 4;
        let second = at % 2 != 0;
        Some(match offset {
            0x3000..=0x31FF => self.coefficients[at],
            0x3200..=0x32FF => self.offsets[at % 64],
            0x3400..=0x3BFF => self.program[at / 4 - 64][at % 4],
            0x4000..=0x43FF => split_read(self.work[at / 2], second, 8),
            0x4400..=0x44FF => split_read(self.memory_values[at / 2 % 32], second, 8),
            0x4500..=0x457F => split_read(self.inputs[at / 2 % 16], second, 4),
            0x4580..=0x45BF => low(i32::from(self.outputs[at % 16])),
            0x45C0..=0x45C7 => low(i32::from(self.external[at % 2])),
            _ => return None,
        })
    }

    /// Writes the register at `offset`. The slots own the inputs, and the
    /// external inputs are read only: both ignore the write.
    pub fn write(&mut self, offset: u32, value: u16) {
        let at = (offset & 0xFFF) as usize / 4;
        let second = at % 2 != 0;
        match offset {
            0x3000..=0x31FF => self.coefficients[at] = value & 0xFFF8,
            0x3200..=0x32FF => self.offsets[at % 64] = value,
            0x3400..=0x3BFF => self.program[at / 4 - 64][at % 4] = value,
            0x4000..=0x43FF => {
                let old = &mut self.work[at / 2];
                *old = split_write(*old, second, 8, value);
            }
            0x4400..=0x44FF => {
                let old = &mut self.memory_values[at / 2 % 32];
                *old = split_write(*old, second, 8, value);
            }
            0x4580..=0x45BF => self.outputs[at % 16] = value as i16,
            _ => {}
        }
    }

    /// Runs the program for one output sample. `inputs` come from the slots,
    /// `external` from the disc drive, and `ring` is the ring buffer register
    /// (`2804`). Wave RAM addresses wrap modulo `memory.bytes().len()`.
    pub fn sample<M: SoundMemory + ?Sized>(
        &mut self,
        inputs: &[i32; DSP_INPUTS],
        external: [i16; 2],
        ring: u16,
        memory: &mut M,
    ) {
        self.sample_inner(inputs, external, RingTarget::new(ring, None), memory);
    }

    /// As [`Self::sample`], wrapping wave RAM ring buffer and table accesses
    /// with an explicit physical [`WaveRamGeometry`].
    pub fn sample_with<M: SoundMemory + ?Sized>(
        &mut self,
        inputs: &[i32; DSP_INPUTS],
        external: [i16; 2],
        ring: u16,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        self.sample_inner(
            inputs,
            external,
            RingTarget::new(ring, Some(geometry)),
            memory,
        );
    }

    fn sample_inner<M: SoundMemory + ?Sized>(
        &mut self,
        inputs: &[i32; DSP_INPUTS],
        external: [i16; 2],
        target: RingTarget,
        memory: &mut M,
    ) {
        self.inputs = inputs.map(|input| signed(input, 20));
        self.external = external;
        for step in 0..STEPS {
            self.step(step, target, memory);
        }
        let length = ring_length(target.ring);
        self.counter = if self.counter == 0 {
            length - 1
        } else {
            (self.counter - 1) % length
        };
    }

    /// Reads input `number`, widened to 24 bits.
    fn input(&self, number: u16) -> i32 {
        let at = usize::from(number);
        match number {
            0x00..=0x1F => self.memory_values[at],
            0x20..=0x2F => self.inputs[at - 0x20] << 4,
            0x30 | 0x31 => i32::from(self.external[at - 0x30]) << 8,
            _ => 0,
        }
    }

    /// Place of work value `number` in this sample.
    fn work_at(&self, number: u16) -> usize {
        (usize::from(number) + self.counter as usize) % STEPS
    }

    fn step<M: SoundMemory + ?Sized>(&mut self, step: usize, target: RingTarget, memory: &mut M) {
        let word = self.program[step];
        let bit = |at: usize, bit: u32| field(word[at], bit, 1) != 0;

        if bit(1, 6) {
            self.memory_values[usize::from(field(word[1], 1, 5))] = self.arriving[step % 4];
        }
        let input = self.input(field(word[1], 7, 6));
        let delayed = self.work[self.work_at(word[0] >> 9)];

        let shift = field(word[2], 4, 2);
        let result = match shift {
            0 => limited(self.sum),
            1 => limited(self.sum * 2),
            2 => signed(self.sum * 2, 24),
            _ => signed(self.sum, 24),
        };

        let x = if bit(1, 15) { input } else { delayed };
        let y = match field(word[1], 13, 2) {
            0 => self.fraction,
            1 => i32::from(self.coefficients[step] as i16 >> 3),
            2 => self.y >> 11,
            _ => (self.y >> 4) & 0xFFF,
        };
        let add = match (bit(2, 1), bit(2, 0)) {
            (true, _) => 0,
            (false, true) => self.sum,
            (false, false) => delayed,
        };
        let add = if bit(2, 2) { -add } else { add };
        // 24 bits times 13 bits fit after the shift.
        let product = (i64::from(x) * i64::from(y)) >> 12;
        self.sum = signed(i32::try_from(product).unwrap_or_default() + add, 26);

        if bit(2, 3) {
            self.y = input;
        }
        if bit(0, 8) {
            let at = self.work_at(field(word[0], 1, 7));
            self.work[at] = result;
        }
        if bit(2, 12) {
            self.outputs[usize::from(field(word[2], 8, 4))] = low(result >> 8) as i16;
        }
        if step % 2 != 0 {
            self.reach_memory(step, word, result, target, memory);
        }
        let exact = shift == 3;
        if bit(2, 6) {
            self.fraction = if exact { result & 0xFFF } else { result >> 11 };
        }
        if bit(2, 7) {
            self.address = if exact { result >> 12 } else { input >> 16 } & 0xFFF;
        }
    }

    /// The memory request of a step.
    fn reach_memory<M: SoundMemory + ?Sized>(
        &mut self,
        step: usize,
        word: [u16; 4],
        result: i32,
        target: RingTarget,
        memory: &mut M,
    ) {
        let [_, _, control, access] = word;
        let mut at = i32::from(self.offsets[usize::from(field(access, 9, 6))]);
        if access & 0x100 != 0 {
            at += self.address;
        }
        if access & 0x80 != 0 {
            at += 1;
        }
        let words = if control & 0x8000 != 0 {
            at as u32 & 0xFFFF
        } else {
            (at as u32).wrapping_add(self.counter) & (ring_length(target.ring) - 1)
        };
        let start = u32::from(target.ring & 0xFFF) << 11;
        let address = start.wrapping_add(words * 2);
        let first = match target.geometry {
            Some(geometry) => geometry.wrap(address) as usize,
            None => address as usize % memory.bytes().len().max(2),
        };
        let linear = access & 0x8000 != 0;
        let Some(&[a, b]) = memory.bytes().get(first..first + 2) else {
            return;
        };
        if control & 0x2000 != 0 {
            let value = u16::from_le_bytes([a, b]);
            self.arriving[(step + 2) % 4] = if linear {
                i32::from(value as i16) << 8
            } else {
                unpack(value)
            };
        }
        if control & 0x4000 != 0 {
            let value = if linear {
                low(result >> 8)
            } else {
                pack(result)
            };
            memory.store(first, &value.to_le_bytes());
        }
    }
}

/// The memory that the chip writes to: plain bytes, or a block that keeps
/// track of its changes for saved states.
pub trait SoundMemory {
    fn bytes(&self) -> &[u8];
    /// Stores `data` from byte `at` on. Data that does not fit is lost.
    fn store(&mut self, at: usize, data: &[u8]);
}

impl SoundMemory for [u8] {
    fn bytes(&self) -> &[u8] {
        self
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        if let Some(place) = self.get_mut(at..at + data.len()) {
            place.copy_from_slice(data);
        }
    }
}

impl SoundMemory for MemBlock {
    fn bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        let _ = self.write(at, data);
    }
}

/// Ring buffer register and optional explicit wave RAM geometry.
#[derive(Clone, Copy)]
struct RingTarget {
    ring: u16,
    geometry: Option<WaveRamGeometry>,
}

impl RingTarget {
    const fn new(ring: u16, geometry: Option<WaveRamGeometry>) -> Self {
        Self { ring, geometry }
    }
}

/// Words in the ring buffer.
fn ring_length(ring: u16) -> u32 {
    0x2000 << field(ring, 13, 2)
}
