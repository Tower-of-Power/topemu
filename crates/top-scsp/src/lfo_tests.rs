// SPDX-License-Identifier: MPL-2.0
//! SCSP-04 vectors from the R-08 derivation. The exact reset phase, live
//! reload and noise sign are single-source (Mednafen), pending U-4841.

use super::*;
use crate::{Config, DacSample, SLOT_STRIDE, Scsp, ScspState, reg};
use top_state::{StateError, Stateful, file};

const FAST: u16 = 31 << 10;

#[test]
fn all_lfo_frequencies_wrap_after_256_equal_intervals() {
    let periods = [
        1020, 892, 764, 636, 508, 444, 380, 316, 252, 220, 188, 156, 124, 108, 92, 76, 60, 52, 44,
        36, 28, 24, 20, 16, 12, 10, 8, 6, 4, 3, 2, 1,
    ];
    for (code, period) in (0_u16..).zip(periods) {
        let mut lfo = Lfo::POWER_ON;
        for phase in 1_u16..=256 {
            lfo.advance(code << 10);
            assert_eq!(lfo.phase, phase.to_le_bytes()[0]);
            assert_eq!(lfo.remaining, period, "LFOF {code}");
            for _ in 1..period {
                lfo.advance(code << 10);
            }
            assert_eq!(lfo.remaining, 1);
        }
        assert_eq!(lfo, Lfo::POWER_ON);
    }
}

#[test]
fn pitch_and_amplitude_have_distinct_waveform_endpoints() {
    // Phase, signed saw, signed square, signed triangle, then the three
    // unsigned waves. A noise byte of 81h has its low bit dropped.
    for (phase, pitch, amplitude) in [
        (0, [0, 126, 0], [0, 0, 0]),
        (1, [0, 126, 2], [0, 0, 2]),
        (63, [62, 126, 126], [62, 0, 126]),
        (64, [64, 126, 126], [64, 0, 128]),
        (127, [126, 126, 0], [126, 0, 254]),
        (128, [-128, -128, -2], [128, 254, 254]),
        (191, [-66, -128, -128], [190, 254, 128]),
        (192, [-64, -128, -128], [192, 254, 126]),
        (255, [-2, -128, -2], [254, 254, 0]),
    ] {
        let lfo = Lfo {
            phase,
            remaining: 1,
        };
        for (wave, expected) in (0_u16..).zip(pitch) {
            assert_eq!(lfo.pitch(wave << 8 | 0xE0, 0x81), expected);
        }
        for (wave, expected) in (0_u16..).zip(amplitude) {
            assert_eq!(lfo.amplitude(wave << 3 | 7, 0x81), expected);
        }
        assert_eq!(lfo.pitch(0x03E0, 0x81), -128);
        assert_eq!(lfo.amplitude(0x001F, 0x81), 128);
    }
}

#[test]
fn depths_disable_independently_and_round_negative_pitch_down() {
    let lfo = Lfo {
        phase: 191,
        remaining: 1,
    };
    for (depth, expected) in (0_u16..).zip([0, -2, -3, -5, -9, -17, -33, -66]) {
        assert_eq!(lfo.pitch(depth << 5 | 7, 0), expected);
    }
    for (depth, expected) in (0_u16..).zip([0, 2, 5, 11, 23, 47, 95, 190]) {
        assert_eq!(lfo.amplitude(0xE0 | depth, 0), expected);
    }
}

#[test]
fn reset_holds_phase_but_the_live_divider_finishes_its_old_interval() {
    let mut chip = Scsp::new(Config);
    chip.write(0x12, 28 << 10); // Four samples, no depth and no key.
    chip.run_sample();
    assert_eq!(chip.state().lfo[0].phase, 1);
    chip.write_lanes(0x12, FAST | 0x8000, 0xFF00);
    chip.run_sample();
    assert_eq!(chip.state().lfo[0].phase, 0);
    assert_eq!(chip.state().lfo[0].remaining, 3);
    chip.write_lanes(0x12, FAST, 0xFF00);
    chip.write_lanes(0x12, 0xE7, 0x00FF);
    assert_eq!(chip.read(0x12), Some(FAST | 0xE7));
    for phase in [0, 0, 1, 2] {
        chip.run_sample();
        assert_eq!(chip.state().lfo[0].phase, phase);
    }
    assert_eq!(chip.state().lfo[1].remaining, 1015);
}

/// Read a constant until the loop end, with only the envelope disabled.
fn voice(chip: &mut Scsp, number: u32, control: u16) {
    let base = number * SLOT_STRIDE;
    for address in (0..16).step_by(2) {
        assert!(chip.write_sound_ram(address, &[0x40, 0]));
    }
    chip.write(base + 6, 8);
    chip.write(base + 10, 0x8000);
    chip.write(base + 0x12, control);
    chip.write(base + 0x16, 0xE000);
    chip.write(base, 0x1820);
}

#[test]
fn square_pitch_precedes_the_edge_and_tremolo_reaches_the_same_dac_word() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 15);
    chip.write(0x12, FAST);
    for _ in 0..127 {
        chip.run_sample();
    }
    // Key-on does not restart the oscillator. Pitch still sees +126.
    // Amplitude sees 254 units of attenuation on that very sample.
    voice(&mut chip, 0, FAST | 0x01EF);
    assert_eq!(chip.run_sample(), DacSample::Bits16([1040; 2]));
    let position = |chip: &Scsp| {
        let slot = chip.state().playback[0];
        u32::from(slot.address) * 0x4000 + u32::from(slot.phase)
    };
    assert_eq!(position(&chip), 1150 * 16);
    chip.write(0x0C, 0x10); // TL adds another 64 units.
    assert_eq!(chip.run_sample(), DacSample::Bits16([520; 2]));
    assert_eq!(position(&chip), (1150 + 896) * 16);
    chip.write(0x0C, 0xFF);
    assert_eq!(chip.run_sample(), DacSample::Bits16([0; 2]));
    chip.write(0x0C, 0x01FF); // SDIR bypasses attenuation only.
    assert_eq!(chip.run_sample(), DacSample::Bits16([0x4000; 2]));
    assert_eq!(position(&chip), (1150 + 3 * 896) * 16);

    // LFORE reaches amplitude on this sample and pitch on the next.
    chip.write(0x0C, 0);
    chip.write(0x12, FAST | 0x81EF);
    assert_eq!(chip.run_sample(), DacSample::Bits16([16_256; 2]));
    assert_eq!(position(&chip), (1150 + 4 * 896) * 16);
    chip.run_sample();
    assert_eq!(position(&chip), (2 * 1150 + 4 * 896) * 16);
}

#[test]
fn pitch_rounds_the_displacement_before_octave_scaling() {
    let mut chip = Scsp::new(Config);
    chip.write(0x12, FAST);
    for _ in 0..254 {
        chip.run_sample();
    }
    voice(&mut chip, 0, FAST | 0xC0);
    chip.write(0x10, 0x7A1F); // OCT -1, FNS 543.
    // Saw -2 at depth 6 gives -1. The factor is 97, so the displacement
    // rounds down to -2 and the mantissa goes from 1567 to 1565.
    chip.run_sample();
    assert_eq!(chip.state().playback[0].phase, 1565 * 8);
}

#[test]
fn adjacent_slots_read_noise_on_opposite_sides_of_each_shift() {
    let mut chip = Scsp::new(Config);
    for slot in 9..=11 {
        voice(&mut chip, slot, 0x83FF); // Noise on both paths, LFORE held.
    }
    chip.run_sample();
    // Starting from 1, the new bit 16 reaches bit 7 after slot 9.
    for (slot, step, output) in [(9, 1024_u32, 4064), (10, 896, 8128), (11, 1088, 12_160)] {
        let state = chip.state().playback[slot];
        let position = u32::from(state.address) * 0x4000 + u32::from(state.phase);
        assert_eq!(position, step * 16);
        assert_eq!(state.output, output);
        assert_eq!(chip.state().lfo[slot].phase, 0);
    }
}

#[test]
fn a_saved_divider_replays_both_modulations_and_rejects_impossible_counts() {
    file::assert_locked_layout(Scsp::CHUNK, 2, file::layout::<crate::ScspV2>());
    file::assert_locked_layout(Scsp::CHUNK, 3, file::layout::<crate::ScspV3>());
    file::assert_locked_layout(Scsp::CHUNK, 4, file::layout::<crate::ScspV4>());
    file::assert_locked_layout(Scsp::CHUNK, Scsp::VERSION, file::layout::<ScspState>());
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 15);
    voice(&mut chip, 31, 0x72F7); // Triangle on both paths, period four.
    for _ in 0..58 {
        chip.run_sample();
    }
    chip.write(31 * SLOT_STRIDE + 0x12, FAST | 0x02F7);
    let mut saved = *chip.state();
    assert_eq!(saved.lfo[31].remaining, 3);
    Scsp::validate(&saved, chip.config()).unwrap();
    let mut copy = Scsp::new(Config);
    assert!(copy.write_sound_ram(0, chip.sound_ram()));
    copy.load_scalars(&saved);
    for _ in 0..300 {
        assert_eq!(chip.run_sample(), copy.run_sample());
    }
    assert_eq!(chip.state(), copy.state());
    for count in [0, 1021, u16::MAX] {
        saved.lfo[31].remaining = count;
        assert_eq!(
            Scsp::validate(&saved, chip.config()),
            Err(StateError::InvalidScalar)
        );
    }
}
