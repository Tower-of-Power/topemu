// SPDX-License-Identifier: MPL-2.0
//! SCSP-05. Manual figures 4.4 and 4.31, tables 4.15–4.17 and the
//! distinguishing probes from R-08 (U-4842).

use super::*;

fn carrier(chip: &mut Scsp, slot: u32, depth: u16, x: u16, y: u16) {
    let base = slot * SLOT_STRIDE;
    chip.write(base + 6, 4096);
    chip.write(base + 0x0C, 0x100); // SDIR
    chip.write(base + 0x0E, depth << 12 | x << 6 | y);
    chip.write(base, 0x1820);
}

fn word(chip: &mut Scsp, sample: u16, value: i16) {
    assert!(chip.write_sound_ram(2 * u32::from(sample), &value.to_be_bytes()));
}

#[test]
fn stack_words_use_absolute_cpu_addresses_and_independent_byte_lanes() {
    let mut chip = Scsp::new(Config);
    for address in [0x600, 0x63E, 0x640, 0x67E] {
        assert_eq!(chip.read(address), Some(0));
        chip.write(address, 0xFE12);
        chip.write_lanes(address + 1, 0x34, 0xFF);
        assert_eq!(chip.read(address), Some(0xFE34));
        chip.write_lanes(address, 0xAB00, 0xFF00);
        assert_eq!(chip.read(address), Some(0xAB34));
    }
    assert_eq!(chip.read(0x680), None);
    chip.write(0x0C, 0x200); // Inhibit automatic writes to slot 0 only.
    for _ in 0..3 {
        chip.run_sample();
    }
    for bank in [0x600, 0x640] {
        assert_eq!(chip.read(bank), Some(0xAB34));
        assert_eq!(chip.read(bank + 62), Some(0));
    }
}

#[test]
fn each_enabled_depth_doubles_the_displacement_in_samples() {
    for (depth, expected) in (0..=15).zip([
        0, 0, 0, 0, 0, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16_384,
    ]) {
        let mut chip = Scsp::new(Config);
        for n in 0..=9 {
            word(&mut chip, 1 << n, 32 << n);
        }
        chip.write(reg::SOUS, 1024);
        carrier(&mut chip, 0, depth, 0, 1);
        chip.run_sample();
        assert_eq!(chip.state().playback[0].output, expected, "MDL {depth}");
    }
}

#[test]
fn odd_sums_keep_their_sign_and_round_down_at_the_last_fraction_bit() {
    // Adding 7FFFh gives +1 for 8002h and -1 for 8000h.
    for (depth, x, expected) in [(15, 0x8002, 128), (15, 0x8000, -32), (5, 0x8000, -2)] {
        let mut chip = Scsp::new(Config);
        word(&mut chip, u16::MAX, -64);
        word(&mut chip, 1, 256);
        chip.write(reg::SOUS, x);
        chip.write(reg::SOUS + 2, 0x7FFF);
        carrier(&mut chip, 0, depth, 0, 1);
        chip.run_sample();
        assert_eq!(chip.state().playback[0].output, expected);
    }
}

#[test]
fn carry_wraps_before_the_sample_address_and_leaves_phase_unchanged() {
    let mut chip = Scsp::new(Config);
    word(&mut chip, 1024, 123);
    word(&mut chip, 0xFC00, -456);
    carrier(&mut chip, 0, 14, 0, 1);
    chip.write(0x10, 0x7800); // Half a sample per period.
    chip.run_sample();
    chip.write(0x640, 4094); // 1023.5 + 0.5 wraps to -1024.
    chip.run_sample();
    let slot = chip.state().playback[0];
    assert_eq!(slot.output, -456);
    assert_eq!((slot.address, slot.phase), (1, 0));
}

#[test]
fn only_the_second_fetch_carries_from_the_following_slot() {
    for (pitch, expected) in [(0, 20), (0x7800, 40)] {
        let mut chip = Scsp::new(Config);
        word(&mut chip, 2, 40);
        word(&mut chip, 3, 80);
        carrier(&mut chip, 0, 15, 0, 1);
        carrier(&mut chip, 1, 0, 0, 0);
        chip.write(SLOT_STRIDE + 0x10, pitch);
        chip.run_sample();
        chip.write(0x640, 1);
        chip.run_sample();
        assert_eq!(chip.state().playback[0].output, expected);
    }
}

#[test]
fn slot_31_sees_the_advanced_reverse_fraction_of_slot_zero() {
    let mut chip = Scsp::new(Config);
    carrier(&mut chip, 0, 0, 0, 0);
    chip.write(0, 0x1840);
    chip.write(0x10, 0x7800);
    carrier(&mut chip, 31, 15, 1, 2);
    chip.write(0x640, 1);
    word(&mut chip, 1, 60);
    word(&mut chip, 2, 100);
    chip.run_sample();
    // In reverse, the advanced fraction is 31/64. Before the advance
    // it was 63/64. Only the latter would carry the half-sample offset.
    assert!(chip.state().playback[0].backward);
    assert_eq!(chip.state().playback[31].output, 30);
}

#[test]
fn fm_precedes_the_short_wave_mask_and_pcm8_byte_addressing() {
    let mut chip = Scsp::new(Config);
    carrier(&mut chip, 0, 15, 0, 0);
    chip.write(0, 0x1830);
    chip.write(2, 1);
    chip.write(6, 128);
    chip.write(0x10, 0x8000);
    chip.write(reg::SOUS, 129);
    assert!(chip.write_sound_ram(2, &[0x81]));
    chip.run_sample();
    assert_eq!(chip.state().playback[0].output, -32_512);
}

#[test]
fn a_muted_modulator_first_reaches_the_fifth_carrier_after_attenuation() {
    let mut chip = Scsp::new(Config);
    word(&mut chip, 0x1000, 260);
    word(&mut chip, 1, 700);
    chip.write(2, 0x2000);
    chip.write(6, 16);
    chip.write(0x0A, 0x8000);
    chip.write(0x0C, 0x10); // TL halves the word, yielding 128 after scaling.
    chip.write(0, 0x0800);
    carrier(&mut chip, 4, 8, 60, 60);
    carrier(&mut chip, 5, 8, 59, 59);
    chip.write(5 * SLOT_STRIDE + 0x16, 0xE000);
    chip.write(reg::COMMON, 15);
    assert_eq!(chip.run_sample(), DacSample::Bits16([700; 2]));
    assert_eq!(chip.read(reg::SOUS), Some(128));
    assert_eq!(chip.state().playback[4].output, 0);
    assert_eq!(chip.state().playback[5].output, 700);
}

#[test]
fn self_feedback_combines_both_generations_of_the_same_slot() {
    let mut chip = Scsp::new(Config);
    carrier(&mut chip, 0, 15, 32, 0);
    for (index, value) in [(0, 2), (2, 4), (5, 6), (8, 8)] {
        word(&mut chip, index, value);
    }
    for expected in [2, 4, 6, 8] {
        chip.run_sample();
        assert_eq!(chip.state().playback[0].output, expected);
    }
}
