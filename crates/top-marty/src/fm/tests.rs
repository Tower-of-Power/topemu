// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::clock::{FM_SAMPLE, MICROSECOND};

const STATUS: u16 = 0x04d8;
const LATCHED: [u16; 3] = [0x04da, 0x04dc, 0x04de];
const SLOT: u64 = SLOT_CLOCKS * SOUND;
const BUSY: u8 = 0x80;

/// The chip and the time of the program that drives it.
struct Bench {
    fm: Fm,
    now: u64,
    samples: Vec<(u64, [i16; 2])>,
}

impl Bench {
    fn new() -> Self {
        Self {
            fm: Fm::new(),
            now: 0,
            samples: Vec::new(),
        }
    }

    fn wait(&mut self, ticks: u64) {
        self.now += ticks;
        let samples = &mut self.samples;
        self.fm
            .advance(self.now, |time, sample| samples.push((time, sample)));
    }

    /// Write a register of the first bank, with the waits a program needs.
    fn set(&mut self, register: u8, value: u8) {
        self.fm.write(0x04d8, register);
        self.wait(5 * MICROSECOND);
        self.fm.write(0x04da, value);
        self.wait(50 * MICROSECOND);
    }

    /// Start timer A with a count of 24 samples and wait until it ends.
    fn end_timer_a(&mut self) {
        self.set(0x24, 0xfa);
        self.set(0x25, 0);
        self.set(0x27, 0x05);
        self.wait(2_000 * MICROSECOND);
    }

    /// Constant level from the converter of the sixth channel.
    fn play_level(&mut self, level: u8) {
        self.fm.write(0x04dc, 0xb6);
        self.wait(5 * MICROSECOND);
        self.fm.write(0x04de, 0x80);
        self.wait(50 * MICROSECOND);
        self.set(0x2a, level);
        self.set(0x2b, 0x80);
    }
}

#[test]
fn only_the_first_port_updates_the_latch() {
    let mut bench = Bench::new();
    bench.end_timer_a();
    for port in LATCHED {
        assert_eq!(bench.fm.read(port), 0, "{port:04x}");
    }
    assert_eq!(bench.fm.read(STATUS), 1);
    bench.set(0x27, 0x30);
    for port in LATCHED {
        assert_eq!(bench.fm.read(port), 1, "{port:04x}");
    }
    assert_eq!(bench.fm.read(STATUS), 0);
    for port in LATCHED {
        assert_eq!(bench.fm.read(port), 0, "{port:04x}");
    }
}

#[test]
fn the_latch_holds_for_half_a_minute() {
    let mut bench = Bench::new();
    bench.end_timer_a();
    assert_eq!(bench.fm.read(STATUS), 1);
    // The hold time counts slots: put the state near its end.
    let mut chip = *bench.fm.chip().state();
    assert_eq!(
        u64::from(chip.host.retention) * SLOT,
        30_000_000 * MICROSECOND
    );
    chip.host.retention = 10;
    let board = *bench.fm.state();
    bench.fm.restore(&chip, &board, bench.now).unwrap();
    bench.wait(9 * SLOT);
    assert_eq!(bench.fm.read(0x04da), 1);
    bench.wait(SLOT);
    assert_eq!(bench.fm.read(0x04da), 0);
}

#[test]
fn a_peek_leaves_the_latch() {
    let mut bench = Bench::new();
    bench.end_timer_a();
    assert_eq!(bench.fm.peek(STATUS), 1);
    assert_eq!(bench.fm.peek(0x04da), 0);
    assert_eq!(bench.fm.read(0x04da), 0);
    assert_eq!(bench.fm.read(STATUS), 1);
    assert_eq!(bench.fm.peek(0x04da), 1);
}

#[test]
fn busy_follows_a_data_write_only() {
    let mut bench = Bench::new();
    bench.fm.write(0x04d8, 0x22);
    for _ in 0..40 {
        bench.wait(MICROSECOND);
        assert_eq!(bench.fm.read(STATUS) & BUSY, 0);
    }
    for port in [0x04da, 0x04de] {
        bench.fm.write(port, 0);
        let start = bench.now;
        // The flag needs two slots to show.
        bench.wait(2 * SLOT);
        assert_eq!(bench.fm.read(STATUS) & BUSY, BUSY);
        while bench.fm.read(STATUS) & BUSY != 0 {
            bench.wait(SOUND);
        }
        let time = (bench.now - start) / MICROSECOND;
        assert!((20..=32).contains(&time), "{time}");
        bench.wait(50 * MICROSECOND);
    }
}

#[test]
fn a_sample_lasts_144_clocks() {
    let mut bench = Bench::new();
    bench.wait(FM_SAMPLE - 1);
    assert!(bench.samples.is_empty());
    bench.wait(1);
    assert_eq!(bench.samples, [(FM_SAMPLE, [0, 0])]);
    // Any other cut of the time gives the same samples.
    for _ in 0..1_000 {
        bench.wait(1_234_567);
    }
    let times: Vec<u64> = bench.samples.iter().map(|sample| sample.0).collect();
    let expected: Vec<u64> = (1..=bench.now / FM_SAMPLE).map(|n| n * FM_SAMPLE).collect();
    assert_eq!(times, expected);
}

#[test]
fn a_sample_is_the_sum_of_its_slots() {
    let mut bench = Bench::new();
    bench.play_level(0xff);
    bench.samples.clear();
    bench.wait(10 * FM_SAMPLE);
    // One channel drives three slots of its four, on the left only.
    for (_, sample) in &bench.samples[1..] {
        assert_eq!(*sample, [3 * 0xfe, 0]);
    }
}

#[test]
fn timer_a_counts_in_samples() {
    let mut bench = Bench::new();
    bench.set(0x24, 0xfa);
    bench.set(0x25, 0);
    bench.set(0x27, 0x05);
    let mut ends = Vec::new();
    while ends.len() < 3 {
        while !bench.fm.interrupt() {
            bench.wait(SOUND);
        }
        ends.push(bench.now);
        bench.set(0x27, 0x15);
    }
    // A count of 1000 leaves 24 samples.
    assert_eq!(ends[1] - ends[0], 24 * FM_SAMPLE);
    assert_eq!(ends[2] - ends[1], 24 * FM_SAMPLE);
}

#[test]
fn odd_ports_are_open() {
    let mut fm = Fm::new();
    for port in [0x04d9, 0x04db, 0x04dd, 0x04df] {
        assert_eq!(fm.read(port), 0xff);
        assert_eq!(fm.peek(port), 0xff);
        fm.write(port, 0x55);
    }
    assert_eq!(fm.chip().state(), Fm::new().chip().state());
}

#[test]
fn a_reset_starts_a_new_sample() {
    let mut bench = Bench::new();
    bench.play_level(0xff);
    bench.wait(FM_SAMPLE / 2);
    bench.samples.clear();
    bench.fm.reset();
    let start = bench.now / SOUND * SOUND;
    bench.wait(2 * FM_SAMPLE);
    let expected = [1, 2].map(|n| (start + n * FM_SAMPLE, [0, 0]));
    assert_eq!(bench.samples, expected);
}

#[test]
fn a_restored_chip_goes_on_the_same() {
    let mut bench = Bench::new();
    bench.play_level(0xff);
    // In the middle of a sample and of a slot.
    bench.wait(FM_SAMPLE / 2 + 2 * SOUND + 7);
    let mut copy = Bench::new();
    copy.now = bench.now;
    copy.fm
        .restore(bench.fm.chip().state(), bench.fm.state(), bench.now)
        .unwrap();
    bench.samples.clear();
    bench.wait(5 * FM_SAMPLE);
    copy.wait(5 * FM_SAMPLE);
    assert_eq!(copy.samples, bench.samples);
    assert_eq!(copy.fm.chip().state(), bench.fm.chip().state());
    assert_eq!(copy.fm.state(), bench.fm.state());
}

#[test]
fn an_impossible_state_is_refused() {
    let mut bench = Bench::new();
    bench.play_level(0xff);
    let good_chip = *bench.fm.chip().state();
    let good_board = *bench.fm.state();
    let now = bench.now;
    let mut refuse = |chip: &Opn2State, board: &FmState, now: u64| {
        assert_eq!(
            bench.fm.restore(chip, board, now),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(bench.fm.chip().state(), &good_chip);
        assert_eq!(bench.fm.state(), &good_board);
    };
    refuse(&good_chip, &good_board, now + SOUND);
    let mut chip = good_chip;
    chip.slot = 24;
    refuse(&chip, &good_board, now);
    chip = good_chip;
    chip.remainder = 1;
    refuse(&chip, &good_board, now);
    let mut board = good_board;
    board.sum = [i16::MIN, 0];
    refuse(&good_chip, &board, now);
}
