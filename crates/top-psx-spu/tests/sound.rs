// SPDX-License-Identifier: MPL-2.0
//! Behaviour of the sound chip against the numbered notes of the crate
//! header. All sample data is made here.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "samples are explicit bit patterns"
)]

use top_psx_spu::{MEMORY, SoundMemory, Spu, State};
use top_state::MemId;

const KEY_ON: u32 = 0x188;
const KEY_OFF: u32 = 0x18c;
const NOISE: u32 = 0x194;
const ENDED: u32 = 0x19c;
const WATCH: u32 = 0x1a4;
const TRANSFER: u32 = 0x1a6;
const DATA: u32 = 0x1a8;
const CONTROL: u32 = 0x1aa;
const STATUS: u32 = 0x1ae;
const LEVEL: u32 = 0x0c;
const REPEAT: u32 = 0x0e;

/// Where the tests put their samples, in halfwords.
const SAMPLES: usize = 0x1000;

struct Bench {
    spu: Spu,
    memory: SoundMemory,
}

impl Bench {
    fn new() -> Self {
        let mut bench = Self {
            spu: Spu::new(),
            memory: SoundMemory::new(MemId {
                path: [3, 0, 0, 0],
                key: 1,
            }),
        };
        bench.spu.write(CONTROL, 0xc000);
        bench.spu.write(0x180, 0x3fff);
        bench.spu.write(0x182, 0x3fff);
        bench
    }

    /// Voice 0 at full volume with the fastest attack, one sample per
    /// output sample.
    fn play(&mut self, first: u16, second: u16) {
        for (offset, value) in [
            (0, 0x3fff),
            (2, 0x3fff),
            (4, 0x1000),
            (8, first),
            (10, second),
        ] {
            self.spu.write(offset, value);
        }
        self.spu.write(6, (SAMPLES / 4) as u16);
        self.spu.write(KEY_ON, 1);
    }

    /// A run of sound memory.
    fn cells(&self, range: core::ops::Range<usize>) -> Vec<u16> {
        range.map(|at| self.memory.get(at)).collect()
    }

    /// Stores a block of equal samples.
    fn block(&mut self, number: usize, header: u16, nibble: u16) {
        let at = SAMPLES + number * 8;
        self.memory.set(at, header);
        for next in at + 1..at + 8 {
            self.memory.set(next, nibble * 0x1111);
        }
    }

    fn step(&mut self) -> [i16; 2] {
        self.spu.step(&mut self.memory, [0; 2], [0; 2])
    }

    fn run(&mut self, samples: u32) -> [i16; 2] {
        let mut last = [0; 2];
        for _ in 0..samples {
            last = self.step();
        }
        last
    }
}

/// Note 3: four samples of delay after the sample that takes the key on.
#[test]
fn key_on_waits_four_samples() {
    let mut bench = Bench::new();
    bench.block(0, 0x0200, 1);
    bench.play(0x00ff, 0);
    bench.run(5);
    assert_eq!(bench.spu.read(LEVEL), 0);
    bench.step();
    assert_eq!(bench.spu.read(LEVEL), 7 << 11);
}

/// Notes 4 and 5: a block that repeats itself holds a constant output.
#[test]
fn a_repeating_block_sounds_until_key_off() {
    let mut bench = Bench::new();
    bench.block(0, 0x0702, 4);
    // The slowest decay: a fast one takes one large step before sustain.
    bench.play(0x00ff, 0x1fc0);
    let [left, right] = bench.run(200);
    assert_eq!(left, right);
    // 0x4000 >> 2 is 0x1000. The interpolation table sums to 0x7f80 of
    // 0x8000 here, which leaves 0xff0. Each later product may drop one or two.
    assert!((0xfe6..=0xff0).contains(&left), "{left:#x}");
    assert_eq!(bench.spu.read(ENDED), 1);
    assert_eq!(bench.spu.read(REPEAT), (SAMPLES / 4) as u16);

    bench.spu.write(KEY_OFF, 1);
    assert_eq!(bench.run(100), [0; 2]);
    assert_eq!(bench.spu.read(LEVEL), 0);
}

/// Note 4: an end flag without a repeat flag cuts the envelope.
#[test]
fn an_end_without_repeat_cuts_the_voice() {
    let mut bench = Bench::new();
    bench.block(0, 0x0502, 4);
    bench.play(0x000f, 0x1fc0);
    bench.run(12);
    assert_ne!(bench.spu.read(LEVEL), 0);
    bench.run(60);
    assert_eq!(bench.spu.read(LEVEL), 0);
    assert_eq!(bench.spu.read(ENDED), 1);
}

/// Note 4: a repeat address that software writes wins over the block.
#[test]
fn software_can_hold_the_repeat_address() {
    let mut bench = Bench::new();
    bench.block(0, 0x0702, 4);
    bench.block(4, 0x0702, 0);
    bench.play(0x000f, 0x1fc0);
    bench.run(6);
    let other = ((SAMPLES + 32) / 4) as u16;
    bench.spu.write(REPEAT, other);
    assert_eq!(bench.run(200), [0; 2]);
    assert_eq!(bench.spu.read(REPEAT), other);
}

/// Note 7: seven steps of 2048 a sample at the fastest attack, then decay.
#[test]
fn attack_reaches_the_top_and_decays_to_sustain() {
    let mut bench = Bench::new();
    bench.block(0, 0x0702, 4);
    bench.play(0x0007, 0x1fc0);
    bench.run(5);
    let levels: Vec<u16> = (0..4)
        .map(|_| {
            bench.step();
            bench.spu.read(LEVEL)
        })
        .collect();
    // The fall is -8 << 11 times the level, divided by 0x8000.
    assert_eq!(levels, [0x3800, 0x7000, 0x7fff, 0x3fff]);
    assert_eq!(bench.run(50), bench.run(50));
}

/// Note 7: a rate of all ones stands still.
#[test]
fn a_rate_of_all_ones_does_not_move() {
    let mut bench = Bench::new();
    bench.block(0, 0x0702, 4);
    bench.play(0x7f0f, 0);
    bench.run(70_000);
    assert_eq!(bench.spu.read(LEVEL), 0);
}

/// A voice with its envelope at zero goes on decoding and moving: once it has
/// a level again, it sounds like one that had it all the time.
#[test]
fn a_silent_voice_keeps_its_place() {
    let bench = |level: u16| {
        let mut bench = Bench::new();
        for (number, header, nibble) in [(0, 0x0402, 4), (1, 0x0012, 9), (2, 0x0021, 3)] {
            bench.block(number, header, nibble);
        }
        bench.block(3, 0x0333, 0xe);
        // The attack stands still.
        bench.play(0x7f0f, 0);
        bench.spu.write(4, 0x0f37);
        bench.step();
        bench.spu.write(LEVEL, level);
        bench
    };
    let (mut silent, mut loud) = (bench(0), bench(0x4000));
    let mut heard = 0;
    for _ in 0..500 {
        assert_eq!(silent.step(), [0; 2]);
        heard += u32::from(loud.step() != [0; 2]);
    }
    assert!(heard > 400, "{heard}");
    silent.spu.write(LEVEL, 0x4000);
    assert_eq!(silent.spu, loud.spu);
    for _ in 0..100 {
        assert_eq!(silent.step(), loud.step());
    }
}

/// Note 8: a fixed volume takes effect at the next sample and a sweep
/// moves on from it.
#[test]
fn main_volume_sweeps_from_the_present_value() {
    let mut bench = Bench::new();
    bench.step();
    assert_eq!(bench.spu.read(0x1b8), 0x7ffe);
    // Linear, falling, shift 0, step 0.
    bench.spu.write(0x180, 0xa000);
    bench.step();
    assert_eq!(bench.spu.read(0x1b8), 0x7ffe - 0x4000);
    bench.run(3);
    assert_eq!(bench.spu.read(0x1b8), 0);
    // Linear, rising, negative phase.
    bench.spu.write(0x180, 0x9000);
    bench.run(8);
    assert_eq!(bench.spu.read(0x1b8), 0x8000);
}

/// Notes 1 and 2: the queue goes to memory at a sample in mode 1, and the
/// watched address raises the interrupt.
#[test]
fn queue_transfer_and_interrupt() {
    let mut bench = Bench::new();
    bench.spu.write(WATCH, 0x201);
    bench.spu.write(TRANSFER, 0x200);
    bench.spu.write(CONTROL, 0xc050);
    for value in 1..=4 {
        bench.spu.write(DATA, value);
    }
    assert_eq!(bench.memory.get(0x800), 0);
    assert!(!bench.spu.interrupt());
    bench.step();
    assert_eq!(bench.cells(0x800..0x805), [1, 2, 3, 4, 0]);
    assert!(bench.spu.interrupt());
    assert_eq!(bench.spu.read(STATUS) & 0x7f, 0x50);
    bench.spu.write(CONTROL, 0xc010);
    assert!(!bench.spu.interrupt());
}

/// Note 2: DMA in both directions.
#[test]
fn dma_words_go_both_ways() {
    let mut bench = Bench::new();
    bench.spu.write(CONTROL, 0xc020);
    assert!(!bench.spu.dma_request());
    bench.step();
    assert!(bench.spu.dma_request());
    assert_eq!(bench.spu.read(STATUS) & 0x3bf, 0x1a0);
    bench.spu.write(TRANSFER, 0xffff);
    for word in [0x2222_1111, 0x4444_3333, 0x6666_5555] {
        bench.spu.dma_write(word, &mut bench.memory);
    }
    assert_eq!(
        bench.cells(MEMORY - 4..MEMORY),
        [0x1111, 0x2222, 0x3333, 0x4444]
    );
    // The address wraps to the start of memory.
    assert_eq!(bench.cells(0..2), [0x5555, 0x6666]);
    bench.spu.write(TRANSFER, 0xffff);
    assert_eq!(bench.spu.dma_read(&bench.memory), 0x2222_1111);
}

/// Note 10: the digital input reaches the capture buffers unscaled.
#[test]
fn disc_input_is_captured_and_mixed() {
    let mut bench = Bench::new();
    bench.spu.write(CONTROL, 0x8001);
    bench.spu.write(0x1b0, 0x4000);
    bench.spu.write(0x1b2, 0x8000);
    bench.step();
    let output = bench.spu.step(&mut bench.memory, [0x1000, 0x1000], [0; 2]);
    // Muted voices do not mute the disc (note 14).
    assert_eq!(output, [0x7ff, -0x1000]);
    assert_eq!(bench.memory.get(1), 0x1000);
    assert_eq!(bench.memory.get(0x201), 0x1000);
    bench.run(0x100);
    assert_eq!(bench.spu.read(STATUS) & 0x800, 0);
    bench.spu.write(0x1ac, 4);
    assert_eq!(bench.spu.read(STATUS) & 0x800, 0x800);
}

/// Note 11: at the fastest rate the register shifts every sample. The
/// first bits follow from the parity rule and a zero register.
#[test]
fn noise_follows_the_parity_rule() {
    let mut bench = Bench::new();
    bench.spu.write(CONTROL, 0xff00);
    bench.spu.write(NOISE, 2);
    for (offset, value) in [
        (0x10, 0x3fff),
        (0x12, 0x3fff),
        (0x18, 0x00ff),
        (0x1a, 0x1fc0),
    ] {
        bench.spu.write(offset, value);
    }
    bench.spu.write(KEY_ON, 2);
    bench.run(20);
    let mut register = 0u16;
    for _ in 0..20 {
        let bits = [15, 12, 11, 10].map(|bit| (register >> bit) & 1);
        register = (register << 1) | ((bits.iter().sum::<u16>() + 1) % 2);
    }
    bench.step();
    // Voice 1 is captured after its envelope of 0x7fff.
    let expected = (i32::from(register as i16) * 0x7fff) >> 15;
    assert_eq!(bench.memory.get(0x400 + 20), expected as u16);
}

/// Note 11: the number of shifts in a period.
#[test]
fn noise_period_holds_four_to_seven_shifts() {
    for step in 0..4u16 {
        let mut bench = Bench::new();
        bench.spu.write(CONTROL, 0xc000 | (14 << 10) | (step << 8));
        let mut shifts = 0;
        for _ in 0..80 {
            let before = bench.spu.state().noise();
            bench.step();
            shifts += u16::from(bench.spu.state().noise() != before);
        }
        assert_eq!(shifts, 10 * (4 + step));
    }
}

/// Notes 12 and 13: an input sample comes back through one echo.
#[test]
fn reverb_returns_an_echo() {
    let mut bench = Bench::new();
    bench.spu.write(0x1a2, 0xf000);
    bench.spu.write(0x184, 0x7fff);
    bench.spu.write(0x186, 0x7fff);
    // The disc goes to the reverb unit, whose writes are on.
    bench.spu.write(CONTROL, 0x8085);
    // Input volumes, reflection, first echo at a distance of 0x100.
    for (offset, value) in [
        (0x1fc, 0x7fff),
        (0x1fe, 0x7fff),
        (0x1c4, 0x7fff),
        (0x1c6, 0x7fff),
    ] {
        bench.spu.write(offset, value);
    }
    for (offset, value) in [
        (0x1d4, 0x200),
        (0x1d6, 0x400),
        (0x1d8, 0x100),
        (0x1da, 0x300),
    ] {
        bench.spu.write(offset, value);
    }
    bench.spu.write(0x1b0, 0x7fff);
    bench.spu.write(0x1b2, 0x7fff);
    for _ in 0..80 {
        bench.spu.step(&mut bench.memory, [0x2000, 0x2000], [0; 2]);
    }
    assert_ne!(bench.cells(0x3_c800..0x3_c840), [0; 0x40]);
    // Stop the direct sound; the echo is 0x100 * 4 halfwords old.
    let mut heard = [false; 2];
    for _ in 0..0x900 {
        let output = bench.step();
        for (heard, sample) in heard.iter_mut().zip(output) {
            *heard |= sample > 0x400;
        }
    }
    assert_eq!(heard, [true; 2]);
}

/// Registers without a function and the unused end of the area.
#[test]
fn spare_registers_keep_their_value() {
    let mut bench = Bench::new();
    bench.spu.write(0x27e, 0x1234);
    bench.spu.write(0x280, 0x1234);
    assert_eq!(bench.spu.read(0x27e), 0x1234);
    assert_eq!(bench.spu.read(0x280), 0xffff);
}

/// The stored state continues exactly.
#[test]
fn state_round_trip() {
    let mut bench = Bench::new();
    bench.block(0, 0x0702, 4);
    bench.play(0x000f, 0x1fc0);
    bench.run(33);
    let mut other = Bench::new();
    for (at, value) in bench.memory.iter().enumerate() {
        other.memory.set(at, value);
    }
    other.spu.restore(bench.spu.state()).unwrap();
    assert_eq!(other.run(50), bench.run(50));
    assert_eq!(other.spu, bench.spu);
    assert_eq!(*Spu::new().state(), State::RESET);
}
