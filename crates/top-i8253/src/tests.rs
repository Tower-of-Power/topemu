// SPDX-License-Identifier: MPL-2.0

use super::*;

fn program(chip: &mut I8253, n: u8, mode: u8, access: u8, bcd: bool) {
    chip.write(3, (n << 6) | (access << 4) | (mode << 1) | u8::from(bcd));
}

fn write_word(chip: &mut I8253, n: u8, count: u16) {
    for byte in count.to_le_bytes() {
        chip.write(n, byte);
    }
}

fn read_word(chip: &mut I8253, n: u8) -> u16 {
    u16::from_le_bytes([chip.read(n), chip.read(n)])
}

fn setup(mode: u8, bcd: bool, count: u16) -> I8253 {
    let mut chip = I8253::new();
    program(&mut chip, 0, mode, 3, bcd);
    write_word(&mut chip, 0, count);
    chip.set_gate(0, true);
    chip
}

fn trace(chip: &mut I8253, expected: &[u8]) {
    for &level in expected {
        let _ = chip.clock(0, 1);
        assert_eq!(chip.output(0), level != 0);
    }
}

#[test]
fn six_waveforms_from_intels_timing_diagrams() {
    // Intel 8253 p. 6-217. Each column is one falling CLK edge.
    // Column 1 loads N after WR or the trigger, or at the shown reload
    // starting the high half-cycle for the periodic square wave.
    let rows: &[(u8, u16, &[u8])] = &[
        (0, 4, &[0, 0, 0, 0, 1, 1, 1]),
        (1, 4, &[0, 0, 0, 0, 1, 1, 1]),
        (2, 4, &[1, 1, 1, 0, 1, 1, 1, 0, 1]),
        (3, 4, &[1, 1, 0, 0, 1, 1, 0, 0, 1]),
        (3, 5, &[1, 1, 1, 0, 0, 1, 1, 1, 0, 0]),
        (6, 4, &[1, 1, 1, 0, 1, 1, 1, 0, 1]),
        (7, 5, &[1, 1, 1, 0, 0, 1, 1, 1, 0, 0]),
        (4, 4, &[1, 1, 1, 1, 0, 1, 1]),
        (5, 4, &[1, 1, 1, 1, 0, 1, 1]),
    ];
    for &(mode, count, levels) in rows {
        trace(&mut setup(mode, false, count), levels);
    }
}

#[test]
fn gate_diagrams_pause_restart_and_retrigger() {
    // Intel 8253 p. 6-217, second trace for modes 0, 1, 2, 4 and 5,
    // third trace for mode 3.
    let mut interrupt = setup(0, false, 5);
    trace(&mut interrupt, &[0, 0]);
    interrupt.set_gate(0, false);
    assert_eq!(interrupt.next_edge(0), None);
    trace(&mut interrupt, &[0, 0]);
    assert_eq!(read_word(&mut interrupt, 0), 4);
    interrupt.set_gate(0, true);
    trace(&mut interrupt, &[0, 0, 0, 1]);

    let mut strobe = setup(4, false, 4);
    trace(&mut strobe, &[1]);
    strobe.set_gate(0, false);
    trace(&mut strobe, &[1, 1]);
    assert_eq!(read_word(&mut strobe, 0), 4);
    strobe.set_gate(0, true);
    assert_eq!(strobe.next_edge(0), Some(5));
    trace(&mut strobe, &[1]);
    assert_eq!(read_word(&mut strobe, 0), 4);
    trace(&mut strobe, &[1, 1, 1, 0]);
    strobe.set_gate(0, false);
    trace(&mut strobe, &[1]);

    for (mode, active, terminal, before, after) in [
        (1, 0, 1, &[0, 0, 0][..], &[0, 0, 0, 0, 1][..]),
        (5, 1, 0, &[1, 1][..], &[1, 1, 1, 1, 0][..]),
    ] {
        let mut chip = setup(mode, false, 4);
        trace(&mut chip, before);
        chip.set_gate(0, false);
        assert_eq!(chip.output(0), active != 0);
        chip.set_gate(0, true);
        trace(&mut chip, after);
        assert_eq!(chip.output(0), terminal != 0);
    }

    for (mode, start, restarted) in [
        (2, &[1, 1, 0][..], &[1, 1, 0, 1][..]),
        (3, &[1, 1, 0][..], &[1, 1, 0, 0][..]),
    ] {
        let count = if mode == 2 { 3 } else { 4 };
        let mut chip = setup(mode, false, count);
        trace(&mut chip, start);
        chip.set_gate(0, false);
        assert!(chip.output(0));
        trace(&mut chip, &[1, 1, 1]);
        chip.set_gate(0, true);
        trace(&mut chip, restarted);
    }
}

#[test]
fn bulk_matches_single_pulses_for_state_and_edges() {
    for mode in 0..=7 {
        for bcd in [false, true] {
            for count in [0, 1, 2, 3, 4, 5, 0x11, 0x12] {
                for gate in [false, true] {
                    let mut initial = setup(mode, bcd, count);
                    let _ = initial.clock(0, 2);
                    initial.set_gate(0, gate);
                    for pulses in [0, 1, 2, 3, 7, 63, 512] {
                        let mut bulk = initial;
                        let mut single = initial;
                        let mut edges = bulk.clock(0, pulses);
                        for offset in 1..=pulses {
                            let old = single.output(0);
                            let mut one = single.clock(0, 1);
                            if old == single.output(0) {
                                assert_eq!(one.next(), None);
                            } else {
                                let level = single.output(0);
                                assert_eq!(one.next(), Some(Edge { offset: 1, level }));
                                assert_eq!(edges.next(), Some(Edge { offset, level }));
                            }
                            assert_eq!(one.next(), None);
                        }
                        assert_eq!(edges.next(), None);
                        assert_eq!(
                            bulk, single,
                            "mode={mode} bcd={bcd} count={count} gate={gate} pulses={pulses}"
                        );
                        let predicted = bulk.next_edge(0);
                        assert_eq!(
                            predicted,
                            bulk.clock(0, u64::MAX).next().map(|edge| edge.offset)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn zero_count_loads_full_range_and_wraps() {
    for (bcd, modulus, wrapped) in [(false, 65_536, 0xffff), (true, 10_000, 0x9999)] {
        let mut chip = setup(0, bcd, 0);
        assert_eq!(chip.next_edge(0), Some(modulus + 1));
        assert_eq!(chip.clock(0, 1).next(), None);
        assert_eq!(read_word(&mut chip, 0), 0);
        assert_eq!(chip.clock(0, modulus - 1).next(), None);
        assert_eq!(read_word(&mut chip, 0), 1);
        trace(&mut chip, &[1, 1]);
        assert_eq!(read_word(&mut chip, 0), wrapped);
        assert_eq!(chip.next_edge(0), None);
    }
}

#[test]
fn decimal_borrow_and_8253_odd_square_reload_reads() {
    let mut decimal = setup(0, true, 0x1200);
    let _ = decimal.clock(0, 2);
    assert_eq!(read_word(&mut decimal, 0), 0x1199);
    for bcd in [false, true] {
        let mut square = setup(3, bcd, 5);
        for (count, level) in [(5, 1), (4, 1), (2, 1), (5, 0), (2, 0), (5, 1)] {
            trace(&mut square, &[level]);
            assert_eq!(read_word(&mut square, 0), count);
        }
    }
}

#[test]
fn writes_during_counting_take_effect_at_the_mode_specific_boundary() {
    let mut interrupt = setup(0, false, 1);
    trace(&mut interrupt, &[0, 1]);
    interrupt.write(0, 3);
    assert!(!interrupt.output(0));
    trace(&mut interrupt, &[0, 0]);
    assert_eq!(read_word(&mut interrupt, 0), 0);
    interrupt.write(0, 0);
    trace(&mut interrupt, &[0, 0, 0, 1]);

    for mode in [1, 5] {
        let mut chip = setup(mode, false, 4);
        let _ = chip.clock(0, 2);
        write_word(&mut chip, 0, 2);
        assert_eq!(chip.next_edge(0), Some(3));
        let _ = chip.clock(0, 4);
        chip.set_gate(0, false);
        chip.set_gate(0, true);
        let _ = chip.clock(0, 1);
        assert_eq!(chip.next_edge(0), Some(2));
    }

    // Intel p. 6-217 mode 2 changes the divisor from 4 to 3 mid-period.
    let mut rate = setup(2, false, 4);
    trace(&mut rate, &[1, 1, 1, 0, 1]);
    write_word(&mut rate, 0, 3);
    trace(&mut rate, &[1, 1, 0, 1, 1, 0, 1]);

    let mut square = setup(3, false, 6);
    trace(&mut square, &[1, 1]);
    write_word(&mut square, 0, 4);
    trace(&mut square, &[1, 0, 0, 1, 1, 0]);

    let mut software = setup(4, false, 2);
    trace(&mut software, &[1, 1]);
    software.write(0, 3);
    trace(&mut software, &[0]);
    software.write(0, 0);
    trace(&mut software, &[1, 1, 1, 0, 1]);
}

#[test]
fn ports_load_each_byte_order_and_clock_independently() {
    let mut chip = I8253::new();
    for (n, access) in [(0, 1), (1, 2), (2, 3)] {
        program(&mut chip, n, 0, access, false);
        chip.set_gate(usize::from(n), true);
    }
    chip.write(4, 9);
    chip.write(1, 2);
    write_word(&mut chip, 2, 0x4123);
    let _ = chip.clock(0, 3);
    let _ = chip.clock(1, 1);
    let _ = chip.clock(2, 1);
    assert_eq!(chip.read(0), 7);
    assert_eq!(chip.read(1), 2);
    assert_eq!(read_word(&mut chip, 2), 0x4123);
    assert_eq!(chip.next_edge(1), Some(0x0200));
    assert_eq!(chip.read(3), 0xff);
    chip.write(3, 0xff);
    assert_eq!(chip.next_edge(1), Some(0x0200));
}

#[test]
fn latching_is_stable_and_peeking_does_not_consume_the_snapshot() {
    let mut chip = setup(0, false, 0x0100);
    let _ = chip.clock(0, 1);
    chip.write(3, 0x0f);
    let _ = chip.clock(0, 1);
    chip.write(3, 0);
    assert_eq!(chip.peek(0), 0);
    assert_eq!(chip.peek(0), 0);
    assert_eq!(chip.read(0), 0);
    assert_eq!(chip.peek(0), 1);
    assert_eq!(chip.read(0), 1);
    assert_eq!(read_word(&mut chip, 0), 0x00ff);

    write_word(&mut chip, 0, 0x0100);
    let _ = chip.clock(0, 1);
    assert_eq!(chip.read(0), 0);
    let _ = chip.clock(0, 1);
    assert_eq!(chip.read(0), 0);
    assert_eq!(read_word(&mut chip, 0), 0x00ff);

    program(&mut chip, 0, 0, 1, false);
    chip.write(0, 7);
    let _ = chip.clock(0, 1);
    chip.write(3, 0);
    let _ = chip.clock(0, 2);
    assert_eq!(chip.read(0), 7);
    assert_eq!(chip.read(0), 5);
}

#[test]
fn pending_load_and_trigger_are_independent_of_gate_level() {
    let mut interrupt = setup(0, false, 3);
    interrupt.set_gate(0, false);
    trace(&mut interrupt, &[0, 0]);
    assert_eq!(read_word(&mut interrupt, 0), 3);
    interrupt.set_gate(0, true);
    assert_eq!(interrupt.next_edge(0), Some(3));
    for (mode, levels) in [(1, [0, 0, 1, 1]), (5, [1, 1, 0, 1])] {
        let mut triggered = setup(mode, false, 2);
        triggered.set_gate(0, false);
        trace(&mut triggered, &levels);
    }
}

#[test]
fn power_on_and_unspecified_accesses_are_deterministic() {
    let mut chip = I8253::new();
    chip.write(0, 5);
    chip.set_gate(0, true);
    assert_eq!(chip.read(0), 0xff);
    assert!(!chip.output(0));
    assert_eq!(chip.next_edge(0), None);
    assert_eq!(chip.clock(3, u64::MAX).next(), None);

    let mut malformed = setup(0, true, 0x000a);
    let _ = malformed.clock(0, 1);
    assert_eq!(read_word(&mut malformed, 0), 0x0010);
    assert_eq!(malformed.next_edge(0), Some(10));

    let mut rate = setup(2, false, 1);
    trace(&mut rate, &[1, 0, 1, 0]);
    let mut square = setup(3, false, 1);
    assert_eq!(square.next_edge(0), None);
    assert_eq!(square.clock(0, u64::MAX).next(), None);
    assert!(square.output(0));
}

#[test]
fn huge_advances_keep_period_phase_and_stream_early_edges() {
    let mut chip = setup(3, false, 5);
    let mut edges = chip.clock(0, u64::MAX);
    assert_eq!(
        edges.next(),
        Some(Edge {
            offset: 4,
            level: false
        })
    );
    assert_eq!(
        edges.next(),
        Some(Edge {
            offset: 6,
            level: true
        })
    );
    assert_eq!(
        edges.next(),
        Some(Edge {
            offset: 9,
            level: false
        })
    );
    assert!(!chip.output(0));
    assert_eq!(chip.next_edge(0), Some(1));
    assert_eq!(read_word(&mut chip, 0), 2);
}

#[test]
fn one_shot_and_strobe_counters_wrap_without_repeating_the_pulse() {
    // Inferred from Intel 8254, Counter section.
    for (mode, bcd, max) in [(1, false, 0xffff), (4, true, 0x9999), (5, false, 0xffff)] {
        let mut chip = setup(mode, bcd, 2);
        let _ = chip.clock(0, 3);
        assert_eq!(read_word(&mut chip, 0), 0);
        trace(&mut chip, &[1]);
        assert_eq!(read_word(&mut chip, 0), max);
        assert_eq!(chip.next_edge(0), None);
    }

    let mut paused_strobe = setup(4, false, 2);
    trace(&mut paused_strobe, &[1, 1, 0]);
    paused_strobe.set_gate(0, false);
    trace(&mut paused_strobe, &[1, 1]);
    assert_eq!(read_word(&mut paused_strobe, 0), 0);
    paused_strobe.set_gate(0, true);
    trace(&mut paused_strobe, &[1]);
    assert_eq!(read_word(&mut paused_strobe, 0), 0xffff);
}

#[test]
fn interleaved_bus_operations_keep_separate_byte_positions() {
    let mut chip = setup(2, false, 0x1234);
    trace(&mut chip, &[1]);
    chip.write(0, 0x78);
    assert_eq!(chip.read(0), 0x34);
    chip.write(0, 0x56);
    assert_eq!(chip.read(0), 0x12);
    chip.set_gate(0, false);
    chip.set_gate(0, true);
    trace(&mut chip, &[1]);
    assert_eq!(read_word(&mut chip, 0), 0x5678);
}

#[test]
fn reprogramming_clears_the_live_count_and_latch_with_gate_low() {
    let mut chip = setup(0, false, 0x1234);
    trace(&mut chip, &[0, 0]);
    chip.set_gate(0, false);
    chip.write(3, 0);
    assert_eq!(chip.read(0), 0x33);
    assert_eq!(chip.peek(0), 0x12);
    program(&mut chip, 0, 4, 3, true);
    assert!(chip.output(0));
    assert_eq!(read_word(&mut chip, 0), 0);
    write_word(&mut chip, 0, 2);
    trace(&mut chip, &[1, 1, 1]);
    assert_eq!(read_word(&mut chip, 0), 2);
    assert_eq!(chip.next_edge(0), None);
    assert!(chip.valid());
}

#[test]
fn bulk_with_a_pending_rewrite_matches_single_pulses() {
    for mode in 0..=5 {
        for bcd in [false, true] {
            let mut initial = setup(mode, bcd, 7);
            trace(&mut initial, &[u8::from(mode != 0 && mode != 1); 2]);
            write_word(&mut initial, 0, 4);
            for pulses in [1, 3, 8, 321] {
                let mut bulk = initial;
                let mut single = initial;
                let mut edges = bulk.clock(0, pulses);
                for offset in 1..=pulses {
                    for edge in single.clock(0, 1) {
                        assert_eq!(
                            edges.next(),
                            Some(Edge {
                                offset,
                                level: edge.level
                            })
                        );
                    }
                }
                assert_eq!(edges.next(), None);
                assert_eq!(bulk, single, "mode={mode} bcd={bcd} pulses={pulses}");
            }
        }
    }
}

#[test]
fn state_validation_refuses_impossible_counts_and_bus_positions() {
    let mut state = setup(2, true, 4);
    let _ = state.clock(0, 1);
    assert!(state.valid());
    for corrupt in [
        Counter {
            reload: 0,
            ..state.counters[0]
        },
        Counter {
            count: 10_001,
            ..state.counters[0]
        },
        Counter {
            active_reload: 10_001,
            ..state.counters[0]
        },
        Counter {
            reload: 10_001,
            ..state.counters[0]
        },
    ] {
        let mut bad = state;
        bad.counters[0] = corrupt;
        assert!(!bad.valid());
        let _ = bad.clock(0, u64::MAX);
    }
    let mut unprogrammed = I8253::new();
    unprogrammed.counters[0].bus.latched = true;
    assert!(!unprogrammed.valid());

    let bus = &mut state.counters[0].bus;
    bus.access = Access::High;
    bus.read_high = true;
    assert!(!state.valid());
    state.counters[0].bus.read_high = false;
    state.counters[0].bus.write_high = true;
    assert!(!state.valid());
    state.counters[0].bus.write_high = false;
    state.counters[0].bus.latched = true;
    state.counters[0].bus.read_latch = 0x000a;
    assert!(!state.valid());
}

#[test]
fn state_round_trip_preserves_a_paused_count_and_in_flight_bus_accesses() {
    use top_state::{Pod, Put};

    struct Buffer<'a>(&'a mut [u8]);
    impl Put for Buffer<'_> {
        fn put(&mut self, bytes: &[u8]) {
            let (dst, rest) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
            dst.copy_from_slice(bytes);
            self.0 = rest;
        }
    }

    let mut chip = setup(4, true, 0x0153);
    let _ = chip.clock(0, 4);
    chip.write(3, 0);
    chip.write(0, 0x11);
    assert_eq!(chip.read(0), 0x50);
    chip.set_gate(0, false);
    chip.set_gate(0, true);

    let mut bytes = [0; I8253::FILE_LEN];
    chip.put_file(&mut Buffer(&mut bytes));
    let mut restored = I8253::new();
    restored
        .get_file(&mut bytes.as_slice())
        .expect("decode chip state");
    assert!(restored.valid());
    assert_eq!(restored, chip);
    assert_eq!(restored.peek(0), 1);
    assert_eq!(restored.next_edge(0), Some(151));
}

#[test]
fn long_mixed_run_preserves_state_invariants() {
    let mut chip = I8253::new();
    let mut sequence = 0x1234_5678_u32;
    for _ in 0..20_000 {
        sequence = sequence.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [options, selector, argument, operation] = sequence.to_le_bytes();
        let port = selector % 3;
        let channel = usize::from(port);
        match operation % 10 {
            0 => program(
                &mut chip,
                port,
                argument % 8,
                (options % 3) + 1,
                selector & 4 != 0,
            ),
            1 => chip.write(3, port << 6),
            2 => {
                let _ = chip.read(port);
            }
            3 => chip.write(port, argument),
            4 => chip.set_gate(channel, options & 4 != 0),
            5 => write_word(&mut chip, port, u16::from_le_bytes([options, selector])),
            6 => {
                let _ = chip.clock(channel, 1);
            }
            7 | 8 => {
                let _ = chip.clock(channel, u64::from(argument));
            }
            _ => {
                let _ = chip.clock(channel, u64::MAX - u64::from(argument));
            }
        }
        assert!(chip.valid(), "{chip:?}");
    }
}
