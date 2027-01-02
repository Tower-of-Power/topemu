// SPDX-License-Identifier: MPL-2.0
//! Generated vectors for the model in the crate header. Every sample is made
//! here. The expectations pin provisional choices, U-6520 and U-6521 included.

extern crate std;

use std::vec;
use std::vec::Vec;

use top_state::{Pod, Put, file};

use super::*;
use crate::wave::Stage;

mod fm;

const MEMORY: usize = 1 << 22;

struct Memory(Vec<u8>);

impl Memory {
    fn new() -> Self {
        Self(vec![0; MEMORY])
    }

    /// Put bytes from `address` on, wrapping at 4 MiB.
    fn place(&mut self, address: usize, data: &[u8]) {
        for (offset, &byte) in data.iter().enumerate() {
            self.0[(address + offset) % MEMORY] = byte;
        }
    }
}

impl WaveBus for Memory {
    fn read(&mut self, address: u32) -> u8 {
        self.0[usize::try_from(address).unwrap()]
    }
    fn write(&mut self, address: u32, data: u8) {
        self.0[usize::try_from(address).unwrap()] = data;
    }
}

struct Buffer(Vec<u8>);

impl Put for Buffer {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

/// A chip and its memory, moved by hand.
struct Bench {
    chip: Ymf278b,
    memory: Memory,
}

impl Bench {
    /// Right after reset, in compatibility mode.
    fn reset() -> Self {
        Self {
            chip: Ymf278b::new(),
            memory: Memory::new(),
        }
    }

    /// With the wavetable part enabled and its first status read done.
    fn new() -> Self {
        let mut bench = Self::reset();
        bench.fm(0x105, 3);
        bench.status();
        bench
    }

    fn out(&mut self, port: u8, data: u8) {
        self.chip.write(port, data, &mut self.memory);
    }

    fn input(&mut self, port: u8) -> u8 {
        self.chip.read(port, &mut self.memory)
    }

    fn status(&mut self) -> u8 {
        self.input(0)
    }

    fn fm(&mut self, register: u16, data: u8) {
        let [bank, low] = register.to_be_bytes();
        self.out(2 * bank, low);
        self.out(1, data);
    }

    fn wave(&mut self, register: u8, data: u8) {
        self.out(4, register);
        self.out(5, data);
    }

    /// Run with every frame dropped.
    fn run(&mut self, time: u64) {
        self.chip.run_until(time, &mut self.memory, |_| {});
    }

    fn frames(&mut self, count: usize) -> Vec<Frame> {
        let mut frames = Vec::new();
        for _ in 0..count {
            let time = self.chip.next_frame();
            self.chip
                .run_until(time, &mut self.memory, |frame| frames.push(frame));
        }
        assert_eq!(frames.len(), count);
        frames
    }

    /// Left samples of the primary pair.
    fn left(&mut self, count: usize) -> Vec<i16> {
        self.frames(count).iter().map(|f| f.do2[0]).collect()
    }

    /// Directory entry 1 and its data: instant attack, no decay, no modulation.
    fn sound(&mut self, format: u8, start: u32, count: u16, repeat: u16, data: &[u8]) {
        let mut header = [0; 12];
        header[..4].copy_from_slice(&start.to_be_bytes());
        header.rotate_left(1);
        header[0] |= format << 6;
        header[3..5].copy_from_slice(&repeat.to_be_bytes());
        header[5..7].copy_from_slice(&count.wrapping_neg().to_be_bytes());
        header[8] = 0xf0;
        header[10] = 0xff;
        self.memory.place(12, &header);
        self.memory.place(usize::try_from(start).unwrap(), data);
    }

    /// Key slot 0 on entry 1, one sample per frame in `octave` 1.
    fn play(&mut self, octave: u8, key: u8) {
        self.wave(0x38, octave << 4);
        self.wave(0x50, 1);
        self.wave(0x08, 1);
        self.wave(0x68, 0x80 | key);
    }

    /// Key the first slots on entry 1 in phase, one sample per frame. Four of
    /// them give back a sample as it is stored.
    fn unison(&mut self, slots: u8, key: u8) {
        for slot in 0..slots {
            self.wave(0x38 + slot, 0x10);
            self.wave(0x50 + slot, 1);
            self.wave(0x08 + slot, 1);
            self.wave(0x68 + slot, 0x80 | key);
        }
    }

    fn slot(&self) -> wave::Slot {
        self.chip.state.wave.slots[0]
    }

    fn saved(&self) -> State {
        let mut state = State::reset(0);
        self.chip.save_scalars(&mut state);
        state
    }
}

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(Ymf278b::CHUNK, Ymf278b::VERSION, file::layout::<State>());
}

// Ports, status and timers.

#[test]
fn first_status_read_after_new2_announces_the_wave_part_once() {
    let mut bench = Bench::reset();
    assert_eq!(bench.status(), 0);
    bench.fm(0x105, 3);
    assert_eq!(bench.chip.peek_status(), 0x03);
    assert_eq!(bench.chip.peek_status(), 0x03, "a peek has no effect");
    assert_eq!(bench.status(), 0x03);
    assert_eq!(bench.input(2), 0x01);
    bench.run(55);
    assert_eq!(bench.status(), 0x01);
    bench.run(56);
    assert_eq!(bench.status(), 0);
    bench.fm(0x105, 1);
    bench.fm(0x105, 3);
    bench.run(200);
    assert_eq!(bench.status(), 0, "only once per reset");

    bench.chip.reset();
    assert_eq!(bench.chip.now(), 200);
    assert_eq!(bench.chip.next_frame(), FRAME_CLOCKS);
    bench.fm(0x105, 2);
    assert_eq!(bench.status() & 2, 2);
}

#[test]
fn the_announcement_waits_for_its_read_after_new2_falls() {
    let mut bench = Bench::reset();
    bench.fm(0x105, 3);
    bench.fm(0x105, 1);
    assert_eq!(
        bench.status(),
        0x02,
        "BUSY is hidden, the one-time bit is not"
    );
    assert_eq!(bench.status(), 0);
    bench.fm(0x105, 3);
    bench.run(200);
    assert_eq!(bench.status(), 0);
}

#[test]
fn busy_and_load_times_follow_the_kind_of_access() {
    let mut bench = Bench::new();
    let ends_after = |bench: &mut Bench, clocks: u64, access: &dyn Fn(&mut Bench)| {
        let start = bench.chip.now() + 1_000;
        bench.run(start);
        access(bench);
        bench.run(start + clocks - 1);
        assert_eq!(bench.status() & 1, 1, "{clocks}");
        bench.run(start + clocks);
        assert_eq!(bench.status() & 1, 0, "{clocks}");
    };
    ends_after(&mut bench, 56, &|b| b.out(0, 0x20));
    ends_after(&mut bench, 56, &|b| b.out(3, 0));
    ends_after(&mut bench, 88, &|b| b.out(4, 0x50));
    ends_after(&mut bench, 88, &|b| b.out(5, 0));
    ends_after(&mut bench, 28, &|b| b.wave(3, 0));
    ends_after(&mut bench, 38, &|b| {
        b.input(5);
    });

    let start = bench.chip.now();
    bench.wave(0x1f, 0);
    bench.run(start + 9_999);
    assert_eq!(bench.status(), 2);
    bench.run(start + 10_000);
    assert_eq!(bench.status(), 0);
}

#[test]
fn modes_gate_the_high_bank_and_the_wave_ports() {
    let mut bench = Bench::reset();
    bench.fm(0x120, 0x5a);
    assert_eq!(bench.chip.fm_register(0x20), Some(0x5a));
    assert_eq!(bench.chip.fm_register(0x120), Some(0));
    bench.wave(0x50, 0x33);
    assert_eq!(bench.chip.state.wave_address, 0);
    assert_eq!(bench.chip.wave_register(0x50), 0);
    assert_eq!(bench.chip.peek_status(), 0, "BUSY hides until NEW2");

    bench.fm(0x105, 3);
    bench.fm(0x120, 0xa5);
    assert_eq!(bench.input(1), 0xa5);
    assert_eq!(bench.input(3), 0xa5);
    bench.wave(0x50, 0x33);
    assert_eq!(bench.input(5), 0x33);
    bench.out(0, 0x20);
    assert_eq!(bench.input(5), 0x33, "the latches are separate");
    assert_eq!(bench.input(1), 0x5a);
    bench.fm(0x105, 0);
    assert_eq!(bench.input(5), 0x33, "reads work in every mode");
    for port in [4, 6, 7] {
        assert_eq!(bench.input(port), 0xff);
    }
    assert_eq!(bench.chip.fm_register(0x200), None);
}

#[test]
fn timer_a_interrupts_on_its_edge_with_output_dropped() {
    let mut bench = Bench::reset();
    bench.fm(2, 0xff);
    bench.fm(4, 1);
    assert_eq!(bench.chip.next_irq(), Some(2_736));
    bench.run(2_735);
    assert!(!bench.chip.irq());
    assert_eq!(bench.status(), 0);
    bench.run(2_736);
    assert!(bench.chip.irq());
    assert_eq!(bench.status(), 0xc0);
    assert_eq!(bench.chip.next_irq(), None);
    // Clearing ignores the other bits, so the timer goes on.
    bench.fm(4, 0x80);
    assert!(!bench.chip.irq());
    assert_eq!(bench.chip.fm_register(4), Some(1));
    assert_eq!(bench.chip.next_irq(), Some(5_472));
    // Starting a running timer does not move its edge.
    bench.run(3_000);
    bench.fm(4, 1);
    assert_eq!(bench.chip.next_irq(), Some(5_472));
    bench.fm(4, 0);
    assert_eq!(bench.chip.next_irq(), None);
    bench.run(100_000);
    assert_eq!(bench.status(), 0);
}

#[test]
fn next_event_names_every_change_seen_from_outside() {
    let mut bench = Bench::new();
    bench.run(100);
    assert_eq!(bench.chip.next_event(), 768);
    bench.wave(0x08, 1);
    bench.fm(2, 0xff);
    bench.fm(4, 0x41);
    // BUSY, the frames, LD and a masked timer, which raises no interrupt.
    let mut changes = Vec::new();
    while bench.chip.now() < 11_000 {
        let time = bench.chip.next_event();
        let before = bench.status();
        bench.run(time - 1);
        assert_eq!(bench.status(), before);
        bench.run(time);
        if bench.status() == before {
            assert_eq!(time % FRAME_CLOCKS, 0);
        } else {
            changes.push((time, bench.status()));
        }
    }
    assert_eq!(changes, [(156, 0x02), (2_836, 0x42), (10_100, 0x40)]);
    assert_eq!(bench.chip.next_irq(), None);
}

#[test]
fn a_reload_uses_the_register_value_at_the_overflow() {
    let mut bench = Bench::reset();
    bench.fm(2, 0xff);
    bench.fm(4, 1);
    bench.fm(2, 0xfe);
    assert_eq!(bench.chip.next_irq(), Some(2_736));
    bench.run(2_736);
    bench.fm(4, 0x80);
    assert_eq!(bench.chip.next_irq(), Some(2_736 + 5_472));
    // One long run leaves the same phase as stops at every edge.
    bench.run(2_736 + 7 * 5_472 + 1);
    bench.fm(4, 0x80);
    assert_eq!(bench.chip.next_irq(), Some(2_736 + 8 * 5_472));
}

#[test]
fn timer_b_starts_on_its_free_running_divider() {
    for (start, first) in [(0, 10_944), (683, 683 + 10_944), (5 * 684 + 3, 10_947)] {
        let mut bench = Bench::reset();
        bench.run(start);
        bench.fm(3, 0xff);
        bench.fm(4, 2);
        assert_eq!(bench.chip.next_irq(), Some(first));
        bench.run(first);
        assert_eq!(bench.status(), 0xa0);
        bench.fm(4, 0x80);
        assert_eq!(bench.chip.next_irq(), Some(first + 10_944));
    }
}

#[test]
fn masks_hide_simultaneous_overflows_one_by_one() {
    let mut bench = Bench::reset();
    bench.fm(2, 0xfc);
    bench.fm(3, 0xff);
    bench.fm(4, 3);
    bench.run(10_944);
    assert_eq!(bench.status(), 0xe0);
    bench.fm(4, 0x43);
    assert_eq!(bench.status(), 0xa0);
    bench.fm(4, 0x63);
    assert_eq!(bench.status(), 0);
    assert_eq!(bench.chip.next_irq(), None);
    bench.run(2 * 10_944);
    assert_eq!(bench.status(), 0x60, "masked timers still set their flags");
    assert!(!bench.chip.irq());
    bench.fm(4, 3);
    assert_eq!(bench.status(), 0xe0);
}

#[test]
fn a_save_before_the_edge_restores_the_interrupt() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 4, 1, &[1, 2, 3, 4]);
    bench.play(1, 0);
    bench.fm(2, 0xff);
    bench.fm(4, 1);
    bench.run(2_735);
    let state = bench.saved();
    for tagged in [false, true] {
        let mut buffer = Buffer(Vec::new());
        let mut copy = State::reset(0);
        if tagged {
            state.put_file(&mut buffer);
        } else {
            state.put(&mut buffer);
        }
        let mut input = buffer.0.as_slice();
        if tagged {
            copy.get_file(&mut input).unwrap();
        } else {
            copy.get(&mut input).unwrap();
        }
        assert!(input.is_empty());
        assert_eq!(copy, state);
        Ymf278b::validate(&copy, &()).unwrap();

        let mut other = Bench::reset();
        other.memory.0.clone_from(&bench.memory.0);
        other.chip.load_scalars(&copy);
        assert_eq!(other.chip.next_irq(), Some(2_736));
        assert!(!other.chip.irq());
        other.run(2_736);
        assert!(other.chip.irq());
        let mut original = Bench::reset();
        original.memory.0.clone_from(&bench.memory.0);
        original.chip.load_scalars(&state);
        original.run(2_736);
        assert_eq!(other.frames(20), original.frames(20));
        assert_eq!(other.saved(), original.saved());
    }
}

#[test]
fn impossible_states_are_refused() {
    let good = Bench::new().saved();
    assert!(good.valid());
    let changes: [fn(&mut State); 9] = [
        |s| s.timers[1] = s.now,
        |s| s.flags = 0x80,
        |s| s.fm_address = 512,
        |s| s.wave.address = 1 << 22,
        |s| s.wave.slots[23].envelope = 0x281,
        |s| s.synthesis.noise = 0,
        |s| s.synthesis.output[3] = i32::MAX,
        |s| s.synthesis.operators[35].wave = 8,
        |s| s.synthesis.operators[0].level = 0,
    ];
    for change in changes {
        let mut bad = good;
        change(&mut bad);
        assert_eq!(Ymf278b::validate(&bad, &()), Err(StateError::InvalidScalar));
    }
}

// Wavetable part.

/// Seven samples with the low bits each format can hold.
fn ramp(format: u8) -> ([i16; 7], Vec<u8>) {
    let mask = [-0x100_i16, -0x10, -1][usize::from(format)];
    let samples = [0x0123, 0x1234, -0x2345, 0x3456, -0x4567, 0x5678, -0x7000].map(|s| s & mask);
    let words = samples.map(i16::to_be_bytes);
    let data = match format {
        0 => words.map(|word| word[0]).to_vec(),
        1 => words
            .chunks(2)
            .flat_map(|pair| {
                let second = pair.get(1).copied().unwrap_or_default();
                [pair[0][0], pair[0][1] >> 4 | second[1], second[0]]
            })
            .collect(),
        _ => words.concat(),
    };
    (samples, data)
}

#[test]
fn every_format_plays_odd_samples_and_loops() {
    for format in 0..3 {
        let (samples, data) = ramp(format);
        let mut bench = Bench::new();
        bench.sound(format, 0x2001, 7, 3, &data);
        bench.unison(4, 0);
        let expected: Vec<i16> = samples.iter().chain(&samples[3..]).copied().collect();
        assert_eq!(bench.left(11), expected, "format {format}");
    }
    let mut bench = Bench::new();
    bench.sound(3, 0x2001, 7, 3, &[0x40; 16]);
    bench.play(1, 0);
    assert_eq!(bench.left(11), [0; 11], "the reserved format is silent");
}

#[test]
fn samples_cross_every_megabyte_and_wrap_at_four() {
    for boundary in [0x10_0000, 0x20_0000, 0x30_0000, 0x40_0000] {
        for format in 0..3 {
            let (samples, data) = ramp(format);
            let mut bench = Bench::new();
            bench.sound(format, boundary - 3, 7, 0, &data);
            bench.unison(4, 0);
            assert_eq!(bench.left(7), samples, "{boundary:x} {format}");
        }
    }
}

#[test]
fn half_steps_interpolate_through_the_loop() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 3, 1, &[0x10, 0x20, 0x40]);
    bench.play(0, 0);
    assert_eq!(
        bench.left(8),
        [0x400, 0x600, 0x800, 0xc00, 0x1000, 0xc00, 0x800, 0xc00]
    );
}

#[test]
fn a_fast_step_keeps_its_overshoot() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 6, 1, &[0, 1, 2, 3, 4, 5]);
    // Four samples per frame.
    bench.play(3, 0);
    assert_eq!(bench.left(5), [0, 4, 3, 2, 1].map(|v: i16| v << 6));
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 6, 1, &[9, 1, 2, 3, 4, 5]);
    bench.play(8, 0);
    assert_eq!(bench.left(5), [0x240; 5], "octave -8 stands still");
}

#[test]
fn directory_bank_applies_from_entry_384() {
    let mut bench = Bench::new();
    let entries = [(383 * 12, 1), (384 * 12, 2), (0x8_0000, 3), (7 << 19, 4)];
    for (address, mark) in entries {
        bench.memory.place(address + 8, &[mark]);
    }
    for (bank, number, mark) in [
        (0_u8, 383_u16, 1),
        (1, 383, 1),
        (0, 384, 2),
        (1, 384, 3),
        (7, 384, 4),
    ] {
        let [high, low] = number.to_be_bytes();
        bench.wave(2, bank << 2);
        bench.wave(0x20, high);
        bench.wave(0x08, low);
        assert_eq!(bench.chip.wave_register(0x98), mark, "{bank} {number}");
    }
}

#[test]
fn registers_read_back_with_the_loaded_defaults() {
    let mut bench = Bench::new();
    for register in 0x20..0xf8 {
        bench.wave(register, register ^ 0x15);
    }
    for register in 0x20..0xf8 {
        bench.out(4, register);
        assert_eq!(bench.input(5), register ^ 0x15);
    }
    bench.wave(2, 0xfe);
    bench.out(4, 2);
    assert_eq!(bench.input(5), 0x3e);
    bench.wave(3, 0xff);
    bench.out(4, 3);
    assert_eq!(bench.input(5), 0x3f);
    assert_eq!(bench.chip.wave_register(0xf8), 0x1b);
    bench.wave(2, 0);
    bench
        .memory
        .place(12, &[0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5]);
    bench.wave(0x20 + 23, 0);
    bench.wave(0x1f, 1);
    for (group, value) in (0..5).zip(1..) {
        assert_eq!(bench.chip.wave_register(0x80 + 24 * group + 23), value);
    }
}

#[test]
fn memory_port_moves_only_while_open() {
    let mut bench = Bench::new();
    bench.memory.place(0x3f_fffe, &[0x11, 0x22, 0x33]);
    bench.wave(3, 0x3f);
    bench.wave(4, 0xff);
    bench.wave(5, 0xfe);
    bench.wave(6, 0x99);
    assert_eq!(bench.input(5), 0xff);
    bench.wave(2, 1);
    bench.out(4, 6);
    assert_eq!([(); 3].map(|()| bench.input(5)), [0x11, 0x22, 0x33]);
    bench.wave(6, 0x44);
    assert_eq!(bench.memory.0[1], 0x44);
    // Only the low byte loads the counter.
    bench.wave(3, 0);
    bench.wave(4, 0);
    assert_eq!(bench.chip.state.wave.address, 2);
    bench.wave(5, 7);
    assert_eq!(bench.chip.state.wave.address, 7);
}

#[test]
fn open_memory_feeds_the_port_byte_to_playing_slots() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 4, 0, &[1, 2, 3, 4]);
    bench.memory.place(0x3000, &[0x50]);
    bench.play(1, 0);
    assert_eq!(bench.left(1), [0x40]);
    bench.wave(3, 0);
    bench.wave(4, 0x30);
    bench.wave(5, 0);
    bench.wave(2, 1);
    assert_eq!(bench.left(2), [0x1400; 2]);
    bench.wave(2, 0);
    assert_eq!(bench.left(1), [0x100], "the position kept moving");
}

#[test]
fn key_edges_restart_the_sample_and_release_fades() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 4, 3, &[1, 2, 3, 4]);
    bench.play(1, 0);
    assert_eq!(bench.left(2), [0x40, 0x80]);
    bench.wave(0x68, 0x80);
    assert_eq!(bench.left(1), [0xc0], "no edge, no restart");
    bench.wave(0x68, 0);
    bench.wave(0x68, 0x80);
    assert_eq!(bench.left(2), [0x40, 0x80]);
    bench.wave(0x08, 1);
    assert_eq!(bench.left(1), [0x40], "a load restarts a held key");
    bench.wave(0x68, 0);
    assert_eq!(bench.slot().stage, Stage::Release);
    // Code 15 is rate 63: four steps of 3/32 dB per frame.
    bench.left(159);
    assert_eq!(
        (bench.slot().envelope, bench.slot().stage),
        (636, Stage::Release)
    );
    bench.left(1);
    assert_eq!(
        (bench.slot().envelope, bench.slot().stage),
        (640, Stage::Off)
    );
    assert_eq!(bench.left(1), [0]);
}

#[test]
fn attack_closes_the_gap_then_decay_stops_at_the_sustain_level() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 1, 0, &[0x40]);
    bench.play(1, 0);
    bench.wave(0x68, 0);
    // Rate 40 for the attack, 52 for the decay, still from 6 dB on.
    bench.wave(0x98, 0xad);
    bench.wave(0xb0, 0x20);
    bench.wave(0x68, 0x80);
    assert_eq!(bench.slot().envelope, 640);
    let mut last = 640;
    while bench.slot().stage == Stage::Attack {
        bench.left(1);
        assert!(bench.slot().envelope <= last);
        last = bench.slot().envelope;
        assert!(bench.chip.now() < 2_000 * FRAME_CLOCKS);
    }
    assert_eq!((last, bench.slot().stage), (0, Stage::Decay));
    bench.left(63);
    assert_eq!(
        (bench.slot().envelope, bench.slot().stage),
        (63, Stage::Decay)
    );
    bench.left(1);
    assert_eq!(
        (bench.slot().envelope, bench.slot().stage),
        (64, Stage::Sustain)
    );
    assert_eq!(bench.left(500)[499], 0x800, "6 dB is half");
}

#[test]
fn damping_and_reverb_use_fixed_rates() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 1, 0, &[0x40]);
    bench.play(1, 0x40);
    // Rate 48 moves on every odd frame.
    bench.left(255);
    assert_eq!(bench.slot().envelope, 128);
    bench.left(127);
    assert_eq!(bench.slot().envelope, 636);
    bench.left(1);
    assert_eq!(bench.slot().stage, Stage::Off);

    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 1, 0, &[0x40]);
    bench.play(1, 0);
    bench.wave(0x38, 0x18);
    bench.wave(0xb0, 0x0f);
    bench.left(48);
    assert_eq!(bench.slot().envelope, 192);
    bench.left(256);
    assert_eq!(bench.slot().envelope, 193);
}

#[test]
fn modulation_turns_and_keeps_its_phase_across_speeds() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 1, 0, &[0x40]);
    bench.play(1, 0x20);
    bench.wave(0x80, 0x3f);
    bench.wave(0xe0, 7);
    bench.left(10);
    bench.wave(0x68, 0x80);
    let first = bench.chip.state.frames();
    assert_eq!(bench.slot().phase(first), 0, "released from hold");
    bench.left(100);
    assert_eq!(bench.slot().phase(first + 100), 4_200);
    bench.wave(0x80, 0x0f);
    assert_eq!(bench.slot().phase(first + 100), 4_200);
    bench.left(10);
    assert_eq!(bench.slot().phase(first + 110), 4_320);

    let slot = bench.slot();
    let pitch = |step: u32| slot.step(step << 12) / 64;
    assert_eq!(
        [0, 15, 16, 31, 32, 47, 48, 63].map(pitch),
        [1024, 1084, 1084, 1024, 1024, 964, 964, 1024]
    );
    let loss = |step: u32| slot.tremolo(step << 10);
    assert_eq!([0, 1, 127, 128, 255].map(loss), [0, 1, 127, 127, 0]);
}

#[test]
fn level_moves_twice_as_fast_toward_louder() {
    let mut bench = Bench::new();
    bench.wave(0x50, 3 << 1);
    let mut levels = Vec::new();
    for _ in 0..3 {
        bench.left(26);
        levels.push(bench.slot().level);
        bench.left(1);
        levels.push(bench.slot().level);
    }
    assert_eq!(levels, [0, 1, 1, 2, 2, 3]);
    bench.wave(0x50, 0);
    bench.left(18);
    assert_eq!(bench.slot().level, 1);
    bench.left(17);
    assert_eq!(bench.slot().level, 1);
    bench.left(1);
    assert_eq!(bench.slot().level, 0);
    bench.wave(0x50, 0xff);
    assert_eq!(bench.slot().level, 0xff);
}

#[test]
fn pan_mixer_and_pin_selection_are_independent() {
    let mut bench = Bench::new();
    bench.sound(0, 0x2000, 1, 0, &[0x40]);
    bench.play(1, 0);
    let mut outputs = |key: u8, mixer: u8| {
        bench.wave(0x68, 0x80 | key);
        bench.wave(0xf9, mixer);
        bench.frames(1)[0]
    };
    let full = 0x1000;
    for (key, left, right) in [
        (0, full, full),
        (2, full / 2, full),
        (7, 0, full),
        (8, 0, 0),
        (9, full, 0),
        (15, full, full / 4 * 3),
    ] {
        let primary = outputs(key, 0);
        assert_eq!(primary.do2, [left, right], "pan {key}");
        assert_eq!((primary.do0, primary.do1), ([0; 2], [0; 2]));
        let secondary = outputs(key | 0x10, 0);
        assert_eq!(secondary.do1, [left, right], "pan {key}");
        assert_eq!((secondary.do0, secondary.do2), ([0; 2], [0; 2]));
    }
    assert_eq!(outputs(0, 0o42).do2, [full / 2, full / 4]);
    assert_eq!(outputs(0, 0o07).do2, [0, full]);
    assert_eq!(outputs(0x10, 0o77).do1, [full, full]);
}

#[test]
fn four_full_slots_fill_a_pin_and_more_saturate() {
    for (slots, expected) in [
        (1, [0x1fff, -0x2000]),
        (4, [0x7ffe, -0x7fff]),
        (5, [i16::MAX, i16::MIN]),
        (24, [i16::MAX, i16::MIN]),
    ] {
        let frames = |key| {
            let mut bench = Bench::new();
            bench.sound(2, 0x2000, 2, 0, &[0x7f, 0xfe, 0x80, 0x01]);
            bench.unison(slots, key);
            bench.frames(2)
        };
        let primary: Vec<_> = frames(0).iter().map(|f| f.do2).collect();
        assert_eq!(primary, expected.map(|v| [v; 2]), "{slots} on DO2");
        let secondary: Vec<_> = frames(0x10).iter().map(|f| f.do1).collect();
        assert_eq!(secondary, expected.map(|v| [v; 2]), "{slots} on DO1");
    }
}

#[test]
fn uneven_cuts_give_the_same_frames_and_state() {
    let setup = || {
        let mut bench = Bench::new();
        bench.sound(2, 0x2000, 7, 2, &ramp(2).1);
        bench.play(0, 0);
        bench.wave(0x20, 0x54);
        bench.wave(0x80, 0x3c);
        bench.wave(0xe0, 5);
        bench.wave(0xb0, 0x09);
        bench.wave(0x50, 0x20);
        bench.fm(2, 0xf1);
        bench.fm(4, 1);
        fm::busy(&mut bench);
        bench
    };
    let end = 3_000 * FRAME_CLOCKS + 5;
    let mut whole = setup();
    let mut expected = Vec::new();
    whole
        .chip
        .run_until(end, &mut whole.memory, |frame| expected.push(frame));
    assert_eq!(expected.len(), 3_000);

    let mut cut = setup();
    let mut frames = Vec::new();
    let mut time = 0;
    for step in [1, 767, 768, 5, 2_735, 684, 10_000, 31].iter().cycle() {
        time = (time + step).min(end);
        cut.chip
            .run_until(time, &mut cut.memory, |frame| frames.push(frame));
        if time == end {
            break;
        }
    }
    assert_eq!(frames, expected);
    assert_eq!(cut.saved(), whole.saved());

    let mut dropped = setup();
    dropped.run(end);
    assert_eq!(dropped.saved(), whole.saved());
}
