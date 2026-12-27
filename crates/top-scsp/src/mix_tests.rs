// SPDX-License-Identifier: MPL-2.0
//! SCSP routing from \[1] tables 4.27–4.31. Exact levels, clipping order and
//! the two low bits of a wide word check the reference model (U-4845).
//! CD latch timing and readback follow Mednafen (single-source, U-4849).

use super::*;
use DacSample::{Bits16, Bits18};

/// Loop a short signed waveform at one word per sample, bypassing TL and
/// the envelope. Each slot has a separate 32-byte area in sound RAM.
fn play(chip: &mut Scsp, slot: u32, wave: &[i16], sends: u16) {
    let base = slot * SLOT_STRIDE;
    for (at, word) in (base..).step_by(2).zip(wave) {
        assert!(chip.write_sound_ram(at, &word.to_be_bytes()));
    }
    chip.write(base + 2, u16::try_from(base).unwrap());
    chip.write(base + 6, u16::try_from(wave.len()).unwrap());
    chip.write(base + 0x0C, 0x0100);
    chip.write(base + 0x16, sends);
    chip.write(base, 0x1820);
}

#[test]
fn both_paths_apply_every_send_level_and_pan_position() {
    // Independent ratios in units of 1/64 for level and 1/256 for pan.
    let levels = [0, 1, 2, 4, 8, 16, 32, 64];
    let pans = [256, 192, 128, 96, 64, 48, 32, 24, 16, 12, 8, 6, 4, 3, 2, 0];
    for sample in [-32_767, -1, 3, 32_767] {
        let mut chip = Scsp::new(Config);
        chip.write(reg::COMMON, 15);
        play(&mut chip, 0, &[sample], 0);
        chip.state.efreg[0] = sample;
        for (code, level) in (0_u16..).zip(levels) {
            let scaled = |pan| {
                let product: i32 = i32::from(sample) * level * pan;
                i16::try_from(product.div_euclid(64 * 256)).unwrap()
            };
            for (position, pan) in (0_u16..).zip(pans) {
                let near = scaled(256);
                let far = scaled(pan);
                for (side, expected) in [(0, [far, near]), (16, [near, far])] {
                    let send = code << 5 | side | position;
                    for word in [send << 8, send] {
                        chip.write(0x16, word);
                        assert_eq!(chip.run_sample(), Bits16(expected), "{word:04X} {sample}");
                    }
                }
            }
        }
    }
}

#[test]
fn effect_controls_route_sixteen_returns_then_two_external_inputs() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 15);
    for (value, word) in (1_i16..).zip(&mut chip.state.efreg) {
        *word = value;
    }
    for slot in 0..32_u32 {
        let address = SLOT_STRIDE * slot + 0x16;
        let left = match slot {
            0..=15 => i16::try_from(slot + 1).unwrap(),
            16 => -17,
            17 => -18,
            _ => 0,
        };
        chip.write(address, 0x00FF);
        let output = chip.run_sample_with_input([-17, -18]);
        assert_eq!(output, Bits16([left, 0]), "slot {slot}");
        chip.write(address, 0);
    }
}

#[test]
fn cd_audio_latches_signed_stereo_even_when_the_external_sends_are_muted() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 15);
    chip.write(0x216, 0xFF00); // Only the slot's direct send.
    chip.write(0x236, 0xEF00);
    let pair = [i16::MIN, i16::MAX];
    assert_eq!(chip.run_sample_with_input(pair), Bits16([0; 2]));
    chip.write(reg::EXTS, 0);
    chip.write_lanes(reg::EXTS + 3, 0, 0xFF);
    assert_eq!(chip.read(reg::EXTS), Some(0x8000));
    assert_eq!(chip.read(reg::EXTS + 2), Some(0x7FFF));

    chip.write(0x216, 0xFF);
    chip.write(0x236, 0xEF);
    assert_eq!(chip.run_sample_with_input(pair), Bits16(pair));
    chip.write(0x216, 0xEF);
    chip.write(0x236, 0xFF);
    assert_eq!(chip.run_sample_with_input([17, -9]), Bits16([-9, 17]));
    // At half level with 3 dB off the left, EX0 contributes [6, 8].
    // At quarter level with 6 dB off the right, EX1 adds [-3, -2].
    chip.write(0x216, 0xC1);
    chip.write(0x236, 0xB2);
    assert_eq!(chip.run_sample_with_input([17, -9]), Bits16([3, 6]));
    assert_eq!(chip.state().exts, [17, -9]);
    assert_eq!(chip.run_sample(), Bits16([0; 2]));
    assert_eq!(chip.state().exts, [0; 2]);
    assert_eq!(chip.state().time, 5);
}

#[test]
fn cd_and_slot_outputs_share_headroom_until_master_volume() {
    let mut chip = Scsp::new(Config);
    // Slots 16 and 17 can still play PCM through their upper send bytes.
    play(&mut chip, 16, &[24_000], 0xFFFF);
    play(&mut chip, 17, &[-24_000], 0xEFEF);
    let pair = [24_000, -24_000];
    chip.write(reg::COMMON, 13);
    assert_eq!(chip.run_sample_with_input(pair), Bits16(pair));
    chip.write(reg::COMMON, 15);
    assert_eq!(
        chip.run_sample_with_input(pair),
        Bits16([i16::MAX, i16::MIN])
    );
    assert_eq!(chip.run_sample_with_input([0; 2]), Bits16(pair));
    assert_eq!(chip.run_sample(), Bits16(pair));
}

#[test]
fn direct_and_return_samples_round_down_separately_before_the_sum() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 15);
    // Direct to the left, return to the right, both at half level.
    for slot in [0, 1] {
        play(&mut chip, slot, &[3], 0xDFCF);
    }
    chip.state.efreg[..2].fill(-3);
    assert_eq!(chip.run_sample(), Bits16([2, -4]));
}

#[test]
fn master_volume_scales_both_sides_from_mute_to_unity() {
    let mut chip = Scsp::new(Config);
    play(&mut chip, 0, &[-16_384], 0xFF00);
    play(&mut chip, 31, &[16_384], 0xEF00);
    let output = [
        0, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096, 6144, 8192, 12_288, 16_384,
    ];
    for (level, word) in (0_u16..).zip(output) {
        chip.write(reg::COMMON, level);
        assert_eq!(chip.run_sample(), Bits16([-word, word]), "MVOL {level}");
    }
}

#[test]
fn master_volume_precedes_clipping_and_wide_words_keep_the_sign() {
    let mut chip = Scsp::new(Config);
    for slot in [0, 1] {
        play(&mut chip, slot, &[24_000], 0xFFEF);
    }
    chip.state.efreg[..2].fill(-24_000);
    chip.write(reg::COMMON, 13);
    assert_eq!(chip.run_sample(), Bits16([24_000, -24_000]));
    chip.write_lanes(reg::COMMON, 15, 0x00FF);
    assert_eq!(chip.run_sample(), Bits16([i16::MAX, i16::MIN]));
    chip.write_lanes(reg::COMMON, 0x0100, 0xFF00);
    assert_eq!(chip.run_sample(), Bits18([131_068, -131_072]));
    chip.write_lanes(reg::COMMON, 0, 0x00FF);
    assert_eq!(chip.run_sample(), Bits18([0, 0]));
}

#[test]
fn all_fifty_inputs_can_cancel_before_the_master_gain() {
    let mut chip = Scsp::new(Config);
    for slot in 0..32 {
        // 25 positive and 7 negative direct sends at full volume.
        let word = if slot < 25 { i16::MAX } else { i16::MIN };
        play(&mut chip, slot, &[word], 0xE0E0);
    }
    // Another 18 negative returns. Each pair leaves -1 in the sum.
    chip.state.efreg.fill(i16::MIN);
    chip.write(reg::COMMON, 15);
    assert_eq!(chip.run_sample_with_input([i16::MIN; 2]), Bits16([-25; 2]));
    chip.write(reg::COMMON, 14);
    assert_eq!(chip.run_sample_with_input([i16::MIN; 2]), Bits16([-19; 2]));
}

#[test]
fn muted_periods_still_advance_playback_and_timers() {
    let mut chip = Scsp::new(Config);
    play(&mut chip, 0, &[12, -34], 0xE000);
    chip.write(reg::TIMER_A, 0x00FF);
    assert_eq!(chip.run_sample(), Bits16([0, 0]));
    assert_ne!(chip.state().common_at(reg::SCIPD) & interrupt::TIMER_A, 0);
    chip.write(reg::COMMON, 15);
    assert_eq!(chip.run_sample(), Bits16([-34, -34]));
}

#[test]
fn a_saved_loop_replays_the_same_stereo_words_and_chip_state() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::COMMON, 0x010F);
    play(&mut chip, 31, &[1000, -100, 0], 0xEF00);
    chip.state.efreg[15] = -300;
    chip.write(15 * SLOT_STRIDE + 0x16, 0xFF);
    chip.write(16 * SLOT_STRIDE + 0x16, 0xFF);
    chip.write(17 * SLOT_STRIDE + 0x16, 0xEF);
    assert_eq!(chip.run_sample_with_input([500, 250]), Bits18([800, 5000]));

    let mut saved = ScspState::power_on();
    chip.save_scalars(&mut saved);
    let mut other = Scsp::new(Config);
    Scsp::validate(&saved, other.config()).unwrap();
    assert!(other.write_sound_ram(0, chip.sound_ram()));
    other.load_scalars(&saved);
    assert_eq!(other.state().exts, [500, 250]);
    for (input, expected) in [
        ([500, 250], [800, 600]),
        ([0, 0], [-1200, 0]),
        ([-500, -250], [-3200, 3000]),
    ] {
        let sample = chip.run_sample_with_input(input);
        assert_eq!(sample, Bits18(expected));
        assert_eq!(other.run_sample_with_input(input), sample);
    }
    assert_eq!(chip.run_sample(), Bits18([-1200, -400]));
    assert_eq!(other.run_sample(), Bits18([-1200, -400]));
    assert_eq!(other.state(), chip.state());
}
