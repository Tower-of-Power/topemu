// SPDX-License-Identifier: MPL-2.0
//! Shared chip-level vectors for the 5200 and 7800 integrations.

use top_pokey::{Pokey, PokeyState, PotInput};
use top_state::{Pod, Put, Stateful};

fn clock(pokey: &mut Pokey, cycles: u64) {
    for _ in 0..2 * cycles {
        pokey.clock_half(|_| (false, false));
    }
}

fn acknowledge(pokey: &mut Pokey, enable: u8) {
    pokey.write(14, 0);
    pokey.write(14, enable);
}

#[test]
fn cold_decode_and_irqen() {
    let mut pokey = Pokey::new();
    assert_eq!(
        core::array::from_fn::<_, 16, _>(|i| pokey.read(u8::try_from(i).unwrap())),
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 0, 247, 127]
    );
    pokey.write(0x1a, 0);
    assert_eq!(pokey.read(0x2f), 0xff);
    pokey.write(0x1e, 8);
    assert!(pokey.irq_asserted());
    pokey.write(14, 0);
    assert!(!pokey.irq_asserted());
    assert_eq!(pokey.read(14), 0xf7);
}

#[test]
fn prescaler_phases_and_random_init_ramp() {
    for (audctl, first_irq) in [(0, 25), (1, 84)] {
        let mut pokey = Pokey::new();
        pokey.write(8, audctl | 0x80);
        pokey.write(14, 1);
        pokey.write(15, 1);
        for expected in [0xff, 0xff, 0x7f, 0x3f, 0x1f] {
            assert_eq!(pokey.read(10), expected);
            clock(&mut pokey, 1);
        }
        clock(&mut pokey, first_irq - 6);
        assert!(!pokey.irq_asserted());
        clock(&mut pokey, 1);
        assert!(pokey.irq_asserted());

        pokey.write(15, 0);
        for delay in 1_u32..=9 {
            clock(&mut pokey, 1);
            let forced = !(255_u8 >> (delay - 1).min(7));
            if delay < 9 {
                assert_eq!(pokey.read(10) & forced, forced);
            } else {
                assert_eq!(pokey.read(10), 0xff);
            }
        }
        pokey.write(15, 1);
        assert_eq!(pokey.read(10), 0xff);
        clock(&mut pokey, 2);
        assert_eq!(pokey.read(10), 0x7f);
    }
}

#[test]
fn fast_reload_deadline_and_irq_acknowledgement() {
    let mut pokey = Pokey::new();
    pokey.write(8, 0x40);
    pokey.write(9, 0);
    pokey.write(14, 1);
    clock(&mut pokey, 6);
    pokey.write(0, 3); // Admitted for the pulse at T+8.
    clock(&mut pokey, 1);
    pokey.write(0, 0); // At the deadline, too late for that reload.
    assert!(!pokey.irq_asserted());
    clock(&mut pokey, 1);
    assert_eq!(pokey.read(14), 0xf6);
    assert_eq!(pokey.read(14), 0xf6);
    acknowledge(&mut pokey, 1);
    clock(&mut pokey, 6);
    assert!(!pokey.irq_asserted());
    clock(&mut pokey, 1);
    assert!(pokey.irq_asserted());
    acknowledge(&mut pokey, 0);
    clock(&mut pokey, 4);
    pokey.write(14, 1);
    assert!(!pokey.irq_asserted());
}

#[test]
fn linked_timer_low_pulses_and_high_period() {
    let mut pokey = Pokey::new();
    pokey.write(8, 0x50);
    pokey.write(0, 0x40);
    pokey.write(2, 1);
    pokey.write(9, 0);
    pokey.write(14, 3);
    let mut edges = Vec::new();
    for time in 1..=658 {
        clock(&mut pokey, 1);
        let pending = !pokey.read(14) & 3;
        if pending != 0 {
            edges.push((time, pending));
            acknowledge(&mut pokey, 3);
        }
    }
    assert_eq!(
        edges,
        [(72, 1), (328, 1), (331, 2), (399, 1), (655, 1), (658, 2)]
    );
}

#[test]
fn overlapping_stimer_keeps_a_reload_past_its_deadline() {
    let mut pokey = Pokey::new();
    pokey.write(8, 0x40);
    pokey.write(9, 0);
    clock(&mut pokey, 3);
    pokey.write(0, 5);
    pokey.write(9, 0);
    pokey.write(14, 1);
    // The T+7 reload cancels the borrow that would finish at T+8.
    clock(&mut pokey, 12);
    assert!(!pokey.irq_asserted());
    clock(&mut pokey, 1);
    assert!(pokey.irq_asserted());
}

fn high_pass_fixture() -> Pokey {
    let mut pokey = Pokey::new();
    pokey.write(1, 0xaf);
    pokey.write(4, 2);
    pokey.write(8, 0x64);
    pokey.write(9, 0);
    pokey
}

#[test]
fn half_clock_filter_edges_and_dac_transfer() {
    let mut pokey = high_pass_fixture();
    clock(&mut pokey, 9);
    assert_eq!(pokey.audio().stems, [0; 4]);
    clock(&mut pokey, 1);
    assert_eq!(pokey.half_clock(), 20);
    assert_eq!(pokey.audio().stems, [15, 0, 0, 0]);
    assert_eq!(pokey.audio().mixed, -16_131);
    pokey.clock_half(|_| (false, false));
    assert_eq!(pokey.half_clock(), 21);
    assert_eq!(pokey.audio().stems, [0; 4]);

    for address in [1, 3, 5, 7] {
        pokey.write(address, 0x1f);
    }
    assert_eq!(pokey.audio().mixed, -31_696);
    pokey.write(1, 0x12);
    pokey.write(3, 0x10);
    pokey.write(5, 0x10);
    pokey.write(7, 0x10);
    assert_eq!(pokey.audio().mixed, -2171);
    pokey.write(1, 0x11);
    pokey.write(3, 0x11);
    assert_eq!(pokey.audio().mixed, -2004);
}

#[test]
fn waveform_edge_uses_same_timestamp_audio_control() {
    let mut pokey = high_pass_fixture();
    clock(&mut pokey, 10);
    assert_eq!(pokey.audio().stems[0], 15);
    pokey.write(1, 0x8f); // Noise sample is one in INIT.
    assert_eq!(pokey.audio().stems[0], 0);
    pokey.clock_half(|_| (false, false));
    assert_eq!(pokey.audio().stems[0], 0);
}

#[test]
fn keyboard_duplicate_codes_modifiers_and_break() {
    for debounce in [0, 1] {
        let mut pokey = Pokey::new();
        pokey.write(15, 2 | debounce);
        pokey.write(14, 0xc0);
        let mut accepted = Vec::new();
        let mut previous = pokey.read(9);
        let mut break_at = None;
        for half in 1..=(81 + 114 * 64) * 2 {
            pokey.clock_half(|code| (matches!(code, 4 | 5 | 0x24 | 0x25), true));
            let code = pokey.read(9);
            if code != previous {
                accepted.push((half, code));
                previous = code;
            }
            if pokey.read(14) & 0x80 == 0 && break_at.is_none() {
                break_at = Some(half);
            }
        }
        assert_eq!(break_at, Some(2 * (81 + 114 * 0x30)));
        assert_eq!(pokey.read(15) & 8, 0); // Shift sampled independently.
        if debounce == 0 {
            assert_eq!(
                accepted,
                [(2 * (81 + 114 * 5), 0x85), (2 * (81 + 114 * 0x25), 0xe5)]
            );
            assert_eq!(pokey.read(15) & 0x40, 0); // Second accepted key overwrote first.
        } else {
            assert!(accepted.is_empty());
        }
        acknowledge(&mut pokey, 0x80);
        pokey.write(15, 0);
        assert_eq!(pokey.read(15) & 4, 4);
        pokey.write(15, 2 | debounce);
        for _ in 0..(81 + 114 * 64) * 2 {
            pokey.clock_half(|_| (false, true));
        }
        assert!(!pokey.irq_asserted());
    }
}

#[test]
fn pot_terminals_transient_reads_and_restart() {
    let mut slow = Pokey::new();
    slow.write(15, 1);
    slow.write(11, 0);
    let final_tap = 81 + 227 * 114;
    clock(&mut slow, final_tap - 1);
    assert_eq!(slow.read(0), 0xe0);
    clock(&mut slow, 1);
    assert_eq!(slow.read(0), 0xe4);
    assert_eq!(slow.read(8), 0xff);
    clock(&mut slow, 1);
    assert_eq!(slow.read(8), 0);
    assert!(slow.pot_discharge());

    let mut fast = Pokey::new();
    fast.write(15, 4);
    fast.write(11, 0);
    clock(&mut fast, 3);
    let mut inputs = [PotInput::Open; 8];
    inputs[0] = PotInput::Level(true);
    fast.set_pot_inputs(inputs);
    assert_eq!(fast.read(1), 0); // The active latch uses count AND count+1.
    clock(&mut fast, 1);
    assert_eq!(fast.read(0), 1); // Completed latches preserve odd bits.
    let pots = fast.pot_state();
    assert!(pots[0].above_threshold);
    assert!(!pots[0].tracking);
    assert_eq!(pots[0].latch, 1);
    assert!(pots[1].tracking);
    clock(&mut fast, 226);
    assert_eq!(fast.read(8), 0xfe);
    clock(&mut fast, 1);
    assert_eq!(fast.read(1), 229);
    assert_eq!(fast.read(8), 0);
    assert!(!fast.pot_discharge());
    fast.write(11, 0);
    assert_eq!(fast.read(0), 1);
    assert_eq!(fast.read(8), 0xfe);
    inputs[0] = PotInput::Grounded;
    fast.set_pot_inputs(inputs);
    assert_eq!(fast.read(8), 0xff);
}

#[test]
fn external_serial_overwrite_framing_and_completion() {
    let mut pokey = Pokey::new();
    pokey.write(10, 0);
    pokey.write(15, 1);
    pokey.write(14, 0x38);
    assert!(pokey.irq_asserted()); // Idle TX-complete level.
    pokey.write(13, 0x12);
    pokey.write(13, 0xa5);
    assert_eq!(pokey.read(14) & 0x38, 0x30);
    let mut sent = Vec::new();
    for (cell, sid) in [
        false, false, true, true, false, true, false, true, false, false,
    ]
    .into_iter()
    .enumerate()
    {
        pokey.set_serial_inputs(sid, true);
        sent.push(pokey.serial_output());
        pokey.set_serial_inputs(sid, false);
        if cell == 0 {
            assert_eq!(pokey.read(14) & 0x18, 8);
            assert_eq!(pokey.read(15) & 2, 0);
        }
    }
    assert_eq!(
        sent,
        [
            false, true, false, true, false, false, true, false, true, true
        ]
    );
    assert_eq!(pokey.read(13), 0x56);
    assert_eq!(pokey.read(15) & 0x82, 2);
    pokey.set_serial_inputs(true, true);
    assert_eq!(pokey.read(14) & 0x38, 0);
    pokey.write(10, 0);
    assert_eq!(pokey.read(15) & 0xe0, 0xe0);
    assert_eq!(pokey.read(14) & 0x38, 0);
}

#[test]
fn asynchronous_serial_releases_timer_pair_for_nineteen_pulses() {
    let mut pokey = Pokey::new();
    pokey.write(15, 0x11);
    pokey.write(8, 0x28);
    pokey.write(14, 0x24);
    clock(&mut pokey, 30);
    assert_eq!(pokey.read(14) & 0x24, 0x24);
    pokey.set_serial_inputs(false, false);
    clock(&mut pokey, 6);
    assert_eq!(pokey.read(15) & 2, 2);
    clock(&mut pokey, 1);
    assert_eq!(pokey.read(15) & 2, 0);
    assert_eq!(pokey.read(14) & 4, 0);
    for sid in [true, false, true, false, true, false, true, false, true] {
        pokey.set_serial_inputs(sid, false);
        clock(&mut pokey, 14);
    }
    assert_eq!(pokey.read(13), 0x55);
    assert_eq!(pokey.read(15) & 2, 2);
    assert_eq!(pokey.read(14) & 0x24, 0);
    acknowledge(&mut pokey, 0x24);
    clock(&mut pokey, 30);
    assert!(!pokey.irq_asserted());
}

#[test]
fn two_tone_resync_delays_fast_timer_one() {
    let mut pokey = Pokey::new();
    pokey.write(15, 1);
    pokey.write(13, 0);
    for _ in 0..10 {
        pokey.set_serial_inputs(true, true);
        pokey.set_serial_inputs(true, false);
    }
    assert!(pokey.serial_output()); // Shifter is in its stop cell.
    pokey.write(15, 9);
    pokey.write(8, 0x40);
    pokey.write(9, 0);
    pokey.write(14, 1);
    let mut edges = Vec::new();
    for cycle in 1..=22 {
        clock(&mut pokey, 1);
        if pokey.irq_asserted() {
            edges.push(cycle);
            acknowledge(&mut pokey, 1);
        }
    }
    assert_eq!(edges, [8, 14, 20]);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn file_scalars_resume_before_and_after_a_half_clock_edge() {
    let mut uninterrupted = high_pass_fixture();
    uninterrupted.write(11, 0);
    uninterrupted.set_pot_inputs([PotInput::from_position(65536); 8]);
    uninterrupted.write(15, 5);
    uninterrupted.write(13, 0x65);
    uninterrupted.set_serial_inputs(true, true);
    clock(&mut uninterrupted, 10);
    assert_eq!(uninterrupted.audio().stems[0], 15);
    let mut previous = PokeyState::default();
    uninterrupted.save_scalars(&mut previous);

    for halves in [0, 1] {
        let mut original = Pokey::new();
        original.load_scalars(&previous);
        assert_eq!(original.half_clock(), 20);
        for _ in 0..halves {
            original.clock_half(|_| (false, false));
        }

        let mut state = PokeyState::default();
        original.save_scalars(&mut state);
        let mut encoded = Bytes::default();
        state.put_file(&mut encoded);
        let mut decoded = PokeyState::default();
        let mut input = encoded.0.as_slice();
        decoded.get_file(&mut input).unwrap();
        assert!(input.is_empty());
        Pokey::validate(&decoded, &()).unwrap();
        assert_eq!(state, decoded);

        let mut restored = Pokey::new();
        restored.load_scalars(&decoded);
        for cycle in 0..460 {
            assert_eq!(original.half_clock(), restored.half_clock());
            assert_eq!(original.audio(), restored.audio());
            assert_eq!(original.irq_asserted(), restored.irq_asserted());
            assert_eq!(original.serial_output(), restored.serial_output());
            for offset in 0..16 {
                assert_eq!(original.read(offset), restored.read(offset));
            }
            for chip in [&mut original, &mut restored] {
                chip.set_serial_inputs(true, cycle % 4 < 2);
                chip.clock_half(|_| (false, false));
            }
        }
        original.save_scalars(&mut state);
        restored.save_scalars(&mut decoded);
        assert_eq!(state, decoded);
    }
}
