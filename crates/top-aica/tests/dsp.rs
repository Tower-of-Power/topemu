// SPDX-License-Identifier: MPL-2.0
//! Small DSP programs. What each field does is from §8.1.1.8 of the system
//! architecture document.
use top_aica::SOUND_RAM_LEN;
use top_aica::dsp::{Dsp, pack, unpack};
use top_aica::mixer::{RETURNS, add_returns};

/// X takes the input, Y the coefficient, and nothing is added.
const INPUT_TIMES: [u16; 4] = [0, (1 << 15) | (1 << 13), 1 << 1, 0];
/// Half, as a coefficient.
const HALF: u16 = 0x4000;
/// Minus one, as a coefficient.
const MINUS_ONE: u16 = 0x8000;
const WRITE_OUTPUT: u16 = 1 << 12;
const MEMORY_READ: u16 = 1 << 13;
const MEMORY_WRITE: u16 = 1 << 14;
const TABLE: u16 = 1 << 15;
const LINEAR: u16 = 1 << 15;

struct Bench {
    dsp: Dsp,
    memory: Vec<u8>,
}

impl Bench {
    fn new() -> Self {
        Self {
            dsp: Dsp::RESET,
            memory: vec![0; SOUND_RAM_LEN as usize],
        }
    }
    fn step(&mut self, step: u32, words: [u16; 4]) {
        for (offset, word) in (0x3400 + step * 16..).step_by(4).zip(words) {
            self.dsp.write(offset, word);
        }
    }
    /// Input `number` times `coefficient`.
    fn times(&mut self, step: u32, number: u16, coefficient: u16) {
        let mut words = INPUT_TIMES;
        words[1] |= number << 7;
        self.step(step, words);
        self.dsp.write(0x3000 + step * 4, coefficient);
    }
    /// A 24-bit value from the sound memory.
    fn set_memory_value(&mut self, number: u32, value: i32) {
        let [low, middle, high, _] = value.to_le_bytes();
        self.dsp.write(0x4400 + number * 8, u16::from(low));
        let upper = u16::from_le_bytes([middle, high]);
        self.dsp.write(0x4404 + number * 8, upper);
    }
    /// One output sample with `input` in input 0. Gives output 0.
    fn sample(&mut self, input: i32) -> i16 {
        let mut inputs = [0; 16];
        inputs[0] = input << 4;
        self.dsp
            .sample(&inputs, [0x700, 0], 0, &mut self.memory[..]);
        self.dsp.outputs()[0]
    }
}

#[test]
fn an_input_reaches_an_output_through_the_multiplier() {
    let mut bench = Bench::new();
    bench.times(0, 0x20, HALF);
    bench.step(1, [0, 0, WRITE_OUTPUT, 0]);
    assert_eq!(bench.sample(0x1234), 0x091A);
    assert_eq!(bench.sample(-0x1234), -0x091A);
    // External input 0.
    bench.times(0, 0x30, HALF);
    assert_eq!(bench.sample(0), 0x380);
}

#[test]
fn the_shifter_doubles_and_limits() {
    // Minus the largest input, times 1 or 2, with or without the limit.
    let want = [-0x7FFF, i16::MIN, 0x0002, -0x7FFF];
    for (shift, want) in (0..).zip(want) {
        let mut bench = Bench::new();
        bench.times(0, 0x20, MINUS_ONE);
        bench.step(1, [0, 0, WRITE_OUTPUT | (shift << 4), 0]);
        assert_eq!(bench.sample(0x7FFF), want, "shift {shift}");
    }
}

#[test]
fn a_step_can_add_or_subtract_the_sum() {
    let mut bench = Bench::new();
    for (control, want) in [(1, 0x1800), (5, 0)] {
        bench.times(0, 0x20, HALF);
        // The same product, plus or minus the sum.
        bench.step(1, [0, INPUT_TIMES[1] | (0x20 << 7), control, 0]);
        bench.dsp.write(0x3004, HALF);
        bench.step(2, [0, 0, WRITE_OUTPUT, 0]);
        assert_eq!(bench.sample(0x1800), want);
    }
}

#[test]
fn work_values_move_up_by_one_each_sample() {
    let mut bench = Bench::new();
    // Work value 9 to the output, then the input to work value 7.
    bench.step(0, [9 << 9, 1 << 13, 1 << 1, 0]);
    bench.dsp.write(0x3000, HALF);
    bench.step(1, [0, 0, WRITE_OUTPUT, 0]);
    bench.times(2, 0x20, HALF);
    bench.step(3, [(1 << 8) | (7 << 1), 0, 0, 0]);
    let heard = [0x4000, 0, 0, 0].map(|input| bench.sample(input));
    assert_eq!(heard, [0, 0, 0x1000, 0]);
}

#[test]
fn the_ring_buffer_delays() {
    for (mode, tolerance) in [(LINEAR, 0), (0, 2)] {
        let mut bench = Bench::new();
        // Zero, packed. A clear word is not zero in that form.
        if mode == 0 {
            bench.memory = [0x00, 0x60].repeat(SOUND_RAM_LEN as usize / 2);
        }
        // Offset 0 is written and offset 3 is read.
        bench.dsp.write(0x3204, 3);
        bench.times(0, 0x20, HALF);
        bench.step(1, [0, 0, MEMORY_WRITE, mode]);
        bench.step(3, [0, 0, MEMORY_READ, mode | (1 << 9)]);
        // Two steps later the value can be stored, as memory value 4.
        bench.step(5, [0, (1 << 6) | (4 << 1), 0, 0]);
        bench.times(6, 4, HALF);
        bench.step(7, [0, 0, WRITE_OUTPUT | (1 << 4), 0]);
        let heard = [0x1230, 0, 0, 0, 0].map(|input| bench.sample(input));
        assert_eq!([heard[0], heard[1], heard[2], heard[4]], [0; 4]);
        assert!((heard[3] - 0x918).abs() <= tolerance, "{heard:x?}");
    }
}

#[test]
fn the_latches_split_a_value_for_interpolation() {
    let program = |shift: u16| {
        let mut bench = Bench::new();
        // -(-0x123800) goes to both latches.
        bench.set_memory_value(0, -0x12_3800);
        bench.times(0, 0, MINUS_ONE);
        // The input of this step is memory value 2.
        bench.step(1, [0, 2 << 7, (1 << 7) | (1 << 6) | (shift << 4), 0]);
        bench.set_memory_value(1, 0x10_0000);
        bench.set_memory_value(2, 0x45_0000);
        // Memory value 1 times the fraction.
        bench.step(2, [0, (1 << 15) | (1 << 7), 1 << 1, 0]);
        // Read the table at the latched address and the one after it.
        let access = LINEAR | (1 << 8);
        bench.step(3, [0, 0, WRITE_OUTPUT | MEMORY_READ | TABLE, access]);
        bench.step(
            5,
            [
                0,
                (1 << 6) | (5 << 1),
                MEMORY_READ | TABLE,
                access | (1 << 7),
            ],
        );
        bench.step(7, [0, (1 << 6) | (6 << 1), 0, 0]);
        for (at, byte) in (0_u8..).zip([0x45, 0x46, 0x23, 0x24]) {
            let word = usize::from(byte) + if at < 2 { 0 } else { 0x100 };
            bench.memory[word * 2 + 1] = byte;
        }
        let fraction = bench.sample(0);
        let read = |number: u32| bench.dsp.read(0x4404 + number * 8).unwrap();
        (fraction, read(5), read(6))
    };
    // Shift 3: address 0x123, fraction 0x800 of 0x1000.
    assert_eq!(program(3), (0x800, 0x2300, 0x2400));
    // Otherwise the top byte of the input, and the top 13 bits.
    assert_eq!(program(0), (0x247, 0x4500, 0x4600));
}

#[test]
fn packed_words_keep_twelve_bits() {
    assert_eq!((pack(0x40_0000), pack(-0x80_0000)), (0, 0x8000));
    assert_eq!((pack(0), unpack(0x6000)), (0x6000, 0));
    assert_eq!((unpack(0), unpack(0x8000)), (0x40_0000, -0x80_0000));
    for value in (-0x80_0000..0x80_0000).step_by(1021).chain(-3000..3000) {
        let error = value - unpack(pack(value));
        // One part in 2^11 is lost, towards minus infinity.
        assert!((0..=value.abs() >> 10).contains(&error), "{value}: {error}");
    }
}

#[test]
fn the_registers_are_where_the_map_says() {
    let mut dsp = Dsp::RESET;
    for (offset, value) in [
        (0x31FC, 0xABC8),
        (0x32FC, 0x1234),
        (0x3BFC, 0x5678),
        (0x43F8, 0x009A),
        (0x43FC, 0xBCDE),
        (0x44FC, 0x8001),
        (0x45BC, 0x8002),
    ] {
        dsp.write(offset, value);
        assert_eq!(dsp.read(offset), Some(value), "{offset:x}");
    }
    dsp.write(0x4504, 1);
    dsp.write(0x45C0, 1);
    assert_eq!((dsp.read(0x4504), dsp.read(0x45C0)), (Some(0), Some(0)));
    assert_eq!((dsp.read(0x45C8), dsp.read(0x2FFC)), (None, None));
}

#[test]
fn the_outputs_come_back_to_both_sides() {
    let mut outputs = [0; 16];
    outputs[3] = 0x4000;
    let mut regs = [0; RETURNS];
    // Full level, the left side silent.
    regs[3] = 0x0F0F;
    // The disc drive: left to the left, right to the right.
    regs[16] = 0x0F1F;
    regs[17] = 0x0F0F;
    let mix = |regs: &[u16; RETURNS], mono| {
        let mut direct = [1, 2];
        add_returns(&mut direct, &outputs, [0x100, -0x200], regs, mono);
        direct
    };
    assert_eq!(mix(&regs, false), [0x101, 0x3E02]);
    assert_eq!(mix(&regs, true), [0x3F01, 0x3F02]);
    assert_eq!(mix(&[0; RETURNS], false), [1, 2]);
}
