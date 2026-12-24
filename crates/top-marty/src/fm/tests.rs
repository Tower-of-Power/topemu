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

    /// Wait for the end of the slot in progress.
    fn wait_for_slot(&mut self) {
        self.wait(SLOT - self.now % SLOT);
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
        // The flag shows at the end of the slot after the one with the write.
        for clocks in 0..SLOT_CLOCKS {
            bench.wait_for_slot();
            bench.wait(clocks * SOUND);
            bench.fm.write(port, 0);
            bench.wait(2 * SLOT - clocks * SOUND - 1);
            assert_eq!(bench.fm.read(STATUS) & BUSY, 0, "{clocks}");
            bench.wait(1);
            assert_eq!(bench.fm.read(STATUS) & BUSY, BUSY, "{clocks}");
            bench.wait(32 * SLOT - 1);
            assert_eq!(bench.fm.read(STATUS) & BUSY, BUSY, "{clocks}");
            bench.wait(1);
            assert_eq!(bench.fm.read(STATUS) & BUSY, 0, "{clocks}");
        }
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
fn a_cut_of_the_time_loses_no_level() {
    let mut whole = Bench::new();
    let mut cut = Bench::new();
    for bench in [&mut whole, &mut cut] {
        bench.play_level(0xff);
        bench.samples.clear();
    }
    for _ in 0..1_000 {
        cut.wait(1_234_567);
    }
    whole.wait(cut.now - whole.now);
    assert!(whole.samples.len() > 10);
    assert_eq!(cut.samples, whole.samples);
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
    // One tick before the end of a slot, with a part of a sample done.
    bench.wait(FM_SAMPLE / 2);
    bench.wait_for_slot();
    bench.wait(SLOT - 1);
    assert_ne!(bench.fm.state().sum, [0, 0]);
    bench.samples.clear();
    bench.fm.reset();
    let start = bench.now / SOUND * SOUND;
    assert_ne!(start % SLOT, 0);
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
    board.sum = [i16::from(good_chip.slot) * 255 + 1, 0];
    refuse(&good_chip, &board, now);
    // A counter that runs with no write.
    chip = good_chip;
    chip.host.busy_latch = false;
    chip.host.busy_count = 31;
    refuse(&chip, &good_board, now);
    // A sample that began before power-on.
    chip = *Fm::new().chip().state();
    chip.slot = 1;
    refuse(&chip, &FmState::default(), 0);
}

/// Go from event to event until `end`, and check that nothing changes in
/// between. Returns the number of events and the times of the changes.
fn follow_events(bench: &mut Bench, end: u64) -> (u32, Vec<u64>) {
    let (mut events, mut changes) = (0, Vec::new());
    let mut level = bench.fm.interrupt();
    while bench.now < end {
        let next = bench.fm.next_event();
        assert!(next.is_none_or(|next| next > bench.now));
        let next = next.unwrap_or(end);
        while bench.now + SOUND < next.min(end) {
            bench.wait(SOUND);
            assert_eq!(bench.fm.interrupt(), level, "at {}", bench.now);
        }
        bench.wait(next.min(end) - bench.now);
        if bench.fm.interrupt() != level {
            level = !level;
            changes.push(bench.now);
        }
        events += 1;
    }
    (events, changes)
}

#[test]
fn no_interrupt_comes_before_the_next_event() {
    // Timer A, timer B, and both.
    for control in [0x05, 0x0a, 0x0f] {
        let mut bench = Bench::new();
        bench.set(0x24, 0xe0);
        bench.set(0x25, 0x03);
        bench.set(0x26, 0xf8);
        bench.fm.write(0x04d8, 0x27);
        bench.wait(5 * MICROSECOND);
        for _ in 0..3 {
            // The clear of the flags is one of the changes.
            bench.fm.write(0x04da, control | 0x30);
            let end = bench.now + 150 * FM_SAMPLE;
            let (events, changes) = follow_events(&mut bench, end);
            assert!(bench.fm.interrupt());
            assert!(!changes.is_empty());
            assert!(events < 60, "{events} events");
            assert_eq!(bench.fm.next_event(), None);
        }
    }
}

#[test]
fn a_timer_without_its_flag_has_no_event() {
    let mut bench = Bench::new();
    assert_eq!(bench.fm.next_event(), None);
    // Both run, but no flag is enabled.
    bench.set(0x27, 0x03);
    assert_eq!(bench.fm.next_event(), None);
    // The flag of a timer that does not run.
    bench.set(0x27, 0x04);
    assert_eq!(bench.fm.next_event(), None);
    // The test bit counts in each slot, also for this one.
    bench.set(0x21, 0x04);
    let end = bench.now + 100 * FM_SAMPLE;
    assert_eq!(follow_events(&mut bench, end).1.len(), 1);
}
