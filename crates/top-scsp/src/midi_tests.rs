// SPDX-License-Identifier: MPL-2.0
//! SCSP-12. The console has no MIDI connector. Only the two ports,
//! transfer timing and interrupt lines are observable (rule 17).

use super::*;

fn pending(chip: &Scsp) -> [u16; 2] {
    [reg::SCIPD, reg::MCIPD].map(|port| chip.read(port).unwrap() & 0x0208)
}

fn advance(chip: &mut Scsp, samples: u32) {
    for _ in 0..samples {
        chip.run_sample();
    }
}

#[test]
fn idle_midi_has_two_empty_flags_no_input_and_no_initial_request() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::SCIEB, 0x0208);
    chip.write(reg::MCIEB, 0x0208);
    chip.write(reg::SCILV2, 0x88);
    for _ in 0..90 {
        chip.write(reg::MIDI_IN, 0xFFFF);
        chip.write_lanes(reg::MIDI_OUT, 0xFFFF, 0xFF00);
        assert_eq!(chip.read(reg::MIDI_IN), Some(0x0900));
        assert_eq!(chip.read(reg::MIDI_IN + 1), Some(0x0900));
        assert_eq!(chip.read(reg::MIDI_OUT), Some(0));
        assert_eq!(pending(&chip), [0, 0]);
        assert_eq!(chip.sound_interrupt(), 0);
        assert!(!chip.main_interrupt());
        chip.run_sample();
    }
    Scsp::validate(chip.state(), &Config).unwrap();
}

#[test]
fn four_midi_entries_leave_on_the_first_bit_of_each_frame() {
    // The first, eleventh, twenty-first and thirty-first bit edges
    // fall on these samples. A fifth simultaneous write cannot fit.
    for (writes, empty_at) in [(1, 2), (2, 16), (3, 30), (4, 44), (5, 44)] {
        let mut chip = Scsp::new(Config);
        for byte in 0..writes {
            chip.write(reg::MIDI_OUT, byte);
        }
        for sample in 0..empty_at {
            let full = writes >= 4 && sample < 2;
            let flags = if full { 0x1100 } else { 0x0100 };
            assert_eq!(chip.read(reg::MIDI_IN), Some(flags));
            assert_eq!(pending(&chip), [0, 0]);
            chip.run_sample();
        }
        assert_eq!(chip.read(reg::MIDI_IN), Some(0x0900));
        assert_eq!(pending(&chip), [0x200, 0x200]);
    }
}

#[test]
fn a_shift_in_progress_leaves_room_for_four_more_midi_bytes() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::MIDI_OUT, 0xFF);
    advance(&mut chip, 2);
    for _ in 0..4 {
        chip.write_lanes(reg::MIDI_OUT + 1, 0, 0xFF);
    }
    Scsp::validate(chip.state(), &Config).unwrap();
    let mut copy = Scsp::new(Config);
    copy.load_scalars(chip.state());
    chip.write(reg::MIDI_OUT, 1);
    assert_eq!(chip.state(), copy.state());
    for sample in 2..=58 {
        let flags = match sample {
            2..=15 => 0x1100,
            16..=57 => 0x0100,
            _ => 0x0900,
        };
        assert_eq!(chip.read(reg::MIDI_IN), Some(flags));
        assert_eq!(chip.run_sample(), copy.run_sample());
        assert_eq!(chip.state(), copy.state());
    }
}

#[test]
fn midi_empty_latches_independently_and_refill_cancels_both_requests() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::SCILV0, 0x80);
    chip.write(reg::SCILV2, 0x80);
    chip.write(reg::MIDI_OUT, 0x55);
    advance(&mut chip, 2);
    assert_eq!(pending(&chip), [0x200, 0x200]);
    assert_eq!(chip.sound_interrupt(), 0);
    assert!(!chip.main_interrupt());
    chip.write(reg::SCIEB, 0x200);
    chip.write(reg::MCIEB, 0x200);
    assert_eq!(chip.sound_interrupt(), 5);
    assert!(chip.main_interrupt());
    chip.write_lanes(reg::SCIRE, 0x200, 0xFF00);
    advance(&mut chip, 45);
    assert_eq!(pending(&chip), [0, 0x200]);
    chip.write_lanes(reg::MIDI_OUT, 0, 0xFF00);
    assert!(chip.main_interrupt());
    chip.write_lanes(reg::MIDI_OUT + 1, 0x55, 0xFF);
    assert_eq!(pending(&chip), [0, 0]);
    advance(&mut chip, 1);
    assert_eq!(pending(&chip), [0x200, 0x200]);
    chip.write(reg::MCIRE, 0x200);
    assert_eq!(pending(&chip), [0x200, 0]);
    advance(&mut chip, 45);
    chip.write(reg::MIDI_OUT, 0);
    advance(&mut chip, 2);
    assert_eq!(pending(&chip), [0x200, 0x200]);
    chip.write(reg::MIDI_OUT, 0);
    assert_eq!(pending(&chip), [0, 0]);
    assert_eq!(chip.read(reg::SCIPD), Some(interrupt::SAMPLE));
    assert_eq!(chip.read(reg::MCIPD), Some(interrupt::SAMPLE));
}

#[test]
fn idle_midi_keeps_its_bit_phase_across_sample_counter_wrap() {
    let mut chip = Scsp::new(Config);
    chip.state.time = u32::MAX;
    advance(&mut chip, 1);
    assert_eq!(chip.state().time, 0);
    chip.write(reg::MIDI_OUT, 0);
    advance(&mut chip, 1);
    assert_eq!(pending(&chip), [0x200, 0x200]);
}

#[test]
fn midi_dma_observes_status_and_a_zero_fill_still_queues_one_frame() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::DMEAH, 0x404);
    chip.write(reg::DGATE, 0x5004);
    chip.write(reg::DGATE, 0x3004);
    assert_eq!(&chip.sound_ram()[..4], [1, 0, 0, 0]);
    advance(&mut chip, 2);
    chip.write(reg::DGATE, 0x3004);
    assert_eq!(&chip.sound_ram()[..4], [9, 0, 0, 0]);
    assert_eq!(pending(&chip), [0x200, 0x200]);
    assert!(chip.write_sound_ram(0, &[0xFF; 4]));
    chip.write(reg::DGATE, 0x1004);
    assert_eq!(pending(&chip), [0, 0]);
    assert_eq!(chip.read(reg::MIDI_IN), Some(0x0100));
    assert_eq!(chip.read(reg::SCIPD), Some(0x410));
    assert_eq!(chip.read(reg::MCIPD), Some(0x410));
}

#[test]
fn midi_state_rejects_bad_counts_and_requests_the_port_cannot_make() {
    file::assert_locked_layout(Scsp::CHUNK, 6, file::layout::<ScspState>());
    for (port, value) in [
        (reg::MIDI_IN, 1),
        (reg::MIDI_OUT, 45 << 8),
        (reg::MIDI_OUT, 50),
        (reg::SCIPD, 8),
        (reg::MCIPD, 8),
    ] {
        let mut state = ScspState::power_on();
        *state.common_mut(port) = value;
        assert_eq!(
            Scsp::validate(&state, &Config),
            Err(StateError::InvalidScalar)
        );
    }
    for port in [reg::SCIPD, reg::MCIPD] {
        let mut state = ScspState::power_on();
        *state.common_mut(port) = 0x200;
        *state.common_mut(reg::MIDI_OUT) = 9;
        Scsp::validate(&state, &Config).unwrap();
        *state.common_mut(reg::MIDI_OUT) = 10;
        assert_eq!(
            Scsp::validate(&state, &Config),
            Err(StateError::InvalidScalar)
        );
    }
}
