// SPDX-License-Identifier: MPL-2.0
//! Checks worked by hand from the documents in lib.rs, with bit streams
//! written here.

extern crate std;

use std::vec::Vec;

use crate::{Fifo, FifoWrite, RomPosition, Sp0256, SpeechMemory, amplitude, coefficient};

/// A bit stream with an entry point at `$1000`, which can also run dry.
struct Tape {
    bytes: Vec<u8>,
    position: RomPosition,
    bits: usize,
    limit: usize,
}

impl SpeechMemory for Tape {
    fn load(&mut self, address: u16) {
        self.position.load(address);
    }
    fn bit(&mut self) -> Option<bool> {
        if self.bits >= self.limit {
            return None;
        }
        self.bits += 1;
        let index = usize::from(self.position.address - 0x1000);
        let byte = self.bytes.get(index).copied().unwrap_or(0);
        Some(self.position.take(byte))
    }
    fn save_return(&mut self) {
        self.position.save_return();
    }
    fn load_return(&mut self) {
        self.position.load_return();
    }
}

/// Packs fields, each sent least significant bit first.
#[derive(Default)]
struct Packer {
    bytes: Vec<u8>,
    used: usize,
}

impl Packer {
    fn put(mut self, value: u64, width: usize) -> Self {
        for bit in 0..width {
            if self.used % 8 == 0 {
                self.bytes.push(0);
            }
            if value >> bit & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
        self
    }
    /// An instruction: the immediate goes first.
    fn op(self, op: u64, immediate: u64) -> Self {
        self.put(immediate, 4).put(op, 4)
    }
    fn align(mut self) -> Self {
        self.used = self.bytes.len() * 8;
        self
    }
    fn tape(self) -> Tape {
        Tape {
            bytes: self.bytes,
            position: RomPosition::COLD,
            bits: 0,
            limit: usize::MAX,
        }
    }
}

/// Mode instruction: repeat bits 5:4, wide map, twelve poles.
fn mode(repeat_high: u64, wide: bool, twelve: bool) -> u64 {
    repeat_high | u64::from(wide) << 2 | u64::from(twelve) << 3
}

fn started() -> Sp0256 {
    let mut chip = Sp0256::COLD;
    assert!(chip.command(0));
    chip
}

#[test]
fn coefficient_table_matches_the_design_specification() {
    for (code, value) in [
        (0, 0),
        (1, -9),
        (2, -17),
        (31, -249),
        (32, -257),
        (37, -297),
        (38, -301),
        (64, -405),
        (69, -425),
        (70, -427),
        (97, -481),
        (98, -482),
        (127, -511),
    ] {
        assert_eq!(coefficient(code), value);
        assert_eq!(coefficient(code.wrapping_neg()), -value);
    }
    assert_eq!(coefficient(0x80), 0);
}

#[test]
fn amplitude_is_mantissa_times_a_power_of_two() {
    assert_eq!(amplitude(0x1f), 31);
    assert_eq!(amplitude(0x3f), 62);
    assert_eq!(amplitude(0xff), 3968);
}

#[test]
fn chained_pair_takes_the_57_bits_of_the_worked_example() {
    // Ops 6 and 5, narrow map, twelve poles: two instruction bytes, then
    // A, F1, F2, F3, F4, F5, F6.
    let mut tape = Packer::default()
        .op(1, mode(0, false, true))
        .op(6, 0)
        .op(5, 1)
        .put(0x2a, 6)
        .put(0x01, 5)
        .put(0x02, 5)
        .put(0x03, 5)
        .put(0x04, 6)
        .put(0x05, 6)
        .put(0x81, 8)
        .tape();
    let mut chip = started();
    chip.sample(&mut tape);
    assert_eq!(tape.bits, 8 + 57);
    let mut expected = [0u8; 16];
    expected[0] = 0x2a << 2;
    expected[3] = 1 << 3;
    expected[5] = 2 << 3;
    expected[7] = 3 << 3;
    expected[9] = 4 << 2;
    expected[11] = 5 << 2;
    expected[13] = 0x81;
    assert_eq!(chip.registers(), &expected);
}

/// Data bits of each instruction, by hand from the two bit maps.
#[test]
fn data_block_lengths() {
    let cases: [(u64, [usize; 4]); 12] = [
        // narrow ten, narrow twelve, wide ten, wide twelve
        (2, [37, 53, 43, 59]),
        (3, [61, 77, 79, 95]),
        (4, [71, 87, 89, 105]),
        (5, [21, 21, 24, 24]),
        (6, [18, 26, 21, 29]),
        (7, [14, 14, 14, 14]),
        (8, [112, 128, 112, 128]),
        (9, [42, 52, 52, 62]),
        (10, [29, 29, 32, 32]),
        (11, [24, 34, 28, 38]),
        (12, [31, 31, 34, 34]),
        (15, [0, 0, 0, 0]),
    ];
    for (op, lengths) in cases {
        for (index, length) in lengths.into_iter().enumerate() {
            let mut tape = Packer::default()
                .op(1, mode(0, index & 2 != 0, index & 1 != 0))
                .op(op, 1)
                .tape();
            started().sample(&mut tape);
            assert_eq!(tape.bits, 16 + length, "op {op}, mode {index}");
        }
    }
}

#[test]
fn additions_wrap_and_keep_low_bits() {
    let mut tape = Packer::default()
        .op(1, mode(0, false, false))
        .op(7, 1)
        .put(0x3f, 6)
        .put(1, 8)
        .op(9, 1)
        .put(0b0001, 4) // A + 4 wraps from $FC to 0
        .put(0b11111, 5) // P - 1
        .put(0b111, 3) // B1 - $10
        .put(0b011, 3) // F1 + $18
        .tape();
    let mut chip = started();
    chip.sample(&mut tape);
    assert_eq!(chip.registers()[..2], [0xfc, 1]);
    chip.sample(&mut tape);
    assert_eq!(chip.registers()[..4], [0, 0, 0xf0, 0x18]);
}

#[test]
fn repeat_counts_pitch_periods_and_uses_the_prefix_once() {
    // 16 + 1 periods of 2 samples, then 1 period of 3 samples.
    let mut tape = Packer::default()
        .op(1, mode(1, false, false))
        .op(7, 1)
        .put(0x07, 6)
        .put(2, 8)
        .op(7, 1)
        .put(0x07, 6)
        .put(3, 8)
        .op(0, 0)
        .tape();
    let mut chip = started();
    let mut samples = 0;
    while !chip.standby() {
        chip.sample(&mut tape);
        samples += 1;
    }
    // One more sample finds the return instruction.
    assert_eq!(samples, 17 * 2 + 3 + 1);
}

#[test]
fn impulse_starts_each_period_and_interpolation_follows_it() {
    // A = $E4 (4 << 7 = 512), P = 2, A falls by 4 and P grows by 1.
    let mut tape = Packer::default()
        .op(1, mode(0, false, true))
        .op(8, 2)
        .put(0xe4, 8)
        .put(2, 8)
        .put(0, 48)
        .put(0, 48)
        .put(0xfc, 8)
        .put(1, 8)
        .tape();
    let mut chip = started();
    let output: Vec<i8> = (0..5).map(|_| chip.sample(&mut tape)).collect();
    assert_eq!(output, [32, 0, 0, 0, 0]);
    assert_eq!(chip.registers()[..2], [0xe0, 3]);
}

#[test]
fn filter_stage_rings_with_its_first_coefficient() {
    // F1 = $80 - 37 steps up: code -37 gives +297/512, doubled by the stage.
    let mut tape = Packer::default()
        .op(8, 1)
        .put(0xe4, 8)
        .put(8, 8)
        .put(0, 8)
        .put(0x100 - 37, 8)
        .put(0, 40)
        .put(0, 40)
        .tape();
    let mut chip = started();
    let output: Vec<i8> = (0..3).map(|_| chip.sample(&mut tape)).collect();
    // 512, 512 * 297 / 256 = 594, 594 * 297 / 256 = 689.
    assert_eq!(output, [32, 37, 43]);
}

#[test]
fn subroutine_returns_to_the_next_whole_byte() {
    // $1000: set page 1, call $1008. $1003: load A = 4. $1008: load A = 8.
    let mut tape = Packer::default()
        .op(0, 0b1000)
        .op(13, 0)
        .put(0x10, 8) // address 7:0 = $08, sent high bit first
        .op(7, 1)
        .put(1, 6)
        .put(1, 8)
        .align()
        .put(0, 16)
        .op(7, 1)
        .put(2, 6)
        .put(1, 8)
        .op(0, 0)
        .tape();
    let mut chip = started();
    chip.sample(&mut tape);
    assert_eq!(chip.registers()[0], 8);
    chip.sample(&mut tape);
    assert_eq!(chip.registers()[0], 4);
}

#[test]
fn command_handshake() {
    let mut tape = Packer::default().op(15, 1).op(0, 0).tape();
    let mut chip = Sp0256::COLD;
    assert!(chip.standby() && chip.ready());
    assert_eq!(chip.sample(&mut tape), 0);
    assert!(chip.command(0));
    assert!(!chip.ready() && !chip.standby());
    assert!(!chip.command(1));
    for _ in 0..64 {
        assert_eq!(chip.sample(&mut tape), 0);
        assert!(chip.ready() && !chip.standby());
        assert_eq!(chip.validate(), Ok(()));
    }
    chip.sample(&mut tape);
    assert!(chip.standby());
}

#[test]
fn dry_memory_resumes_where_it_stopped() {
    let packed = || Packer::default().op(7, 1).put(0x15, 6).put(9, 8);
    let mut whole = started();
    whole.sample(&mut packed().tape());
    let mut tape = packed().tape();
    let mut chip = started();
    for limit in 0..22 {
        tape.limit = limit;
        assert_eq!(chip.sample(&mut tape), 0);
        assert_eq!(chip.validate(), Ok(()));
    }
    tape.limit = 22;
    chip.sample(&mut tape);
    assert_eq!(chip, whole);
}

#[test]
fn a_loop_of_branches_does_not_hang() {
    // Jump to $1000 for ever.
    let mut tape = Packer::default().op(14, 0).put(0, 8).tape();
    let mut chip = started();
    assert_eq!(chip.sample(&mut tape), 0);
    assert!(!chip.standby());
}

#[test]
fn fifo_inspection_keeps_the_partial_head_and_follows_wraparound() {
    let mut fifo = Fifo::EMPTY;
    for word in 0..64 {
        assert_eq!(fifo.write(word), FifoWrite::Stored);
    }
    // Drop word 0, send nine bits of word 1 and refill the vacated slot.
    for _ in 0..19 {
        assert!(fifo.bit().is_some());
    }
    assert_eq!(fifo.write(0x03ff), FifoWrite::Stored);
    assert!(fifo.full());
    let before = fifo;
    assert_eq!(fifo.sent(), 9);
    assert!(fifo.words().eq((1..64).chain([0x03ff])));
    assert_eq!(fifo, before);
    assert_eq!(fifo.bit(), Some(false));
    assert_eq!(fifo.sent(), 0);
    assert_eq!(fifo.words().next(), Some(2));
    assert_eq!(fifo.write(0x0400), FifoWrite::Reset);
    assert_eq!(fifo.words().next(), None);
    assert_eq!(fifo.sent(), 0);
}

#[test]
fn fifo_order_overflow_alignment_and_reset() {
    let mut fifo = Fifo::EMPTY;
    assert_eq!(fifo.bit(), None);
    assert_eq!(fifo.write(0x0201), FifoWrite::Stored);
    assert_eq!(fifo.write(0x0002), FifoWrite::Stored);
    let word: Vec<bool> = (0..10).map(|_| fifo.bit().unwrap()).collect();
    assert!(word[0] && word[9] && !word[1..9].contains(&true));
    assert_eq!(fifo.held(), 1);
    assert_eq!(fifo.bit(), Some(false));
    fifo.align();
    assert_eq!(fifo.held(), 0);
    fifo.align();
    assert_eq!(fifo.bit(), None);
    for index in 0..64 {
        assert!(!fifo.full());
        assert_eq!(fifo.write(index), FifoWrite::Stored);
    }
    assert!(fifo.full());
    assert_eq!(fifo.write(1), FifoWrite::Dropped);
    assert_eq!(fifo.validate(), Ok(()));
    assert_eq!(fifo.write(0x0400), FifoWrite::Reset);
    assert_eq!(fifo, Fifo::EMPTY);
}
