// SPDX-License-Identifier: MPL-2.0
//! SCSP-07. Synthetic MPRO words from rule 6 and the R-08 derivations.
//! Step timing, collisions and exact arithmetic are single-source
//! (Mednafen), pending the hardware probes in U-4843 and U-4849.

use super::*;

fn instruction(chip: &mut Scsp, step: u32, words: [u16; 4]) {
    let at = reg::MPRO + 8 * step;
    for (offset, word) in (at..).step_by(2).zip(words) {
        chip.write(offset, word);
    }
}

fn temp(chip: &mut Scsp, index: u32, high: u16, low: u16) {
    chip.write(reg::TEMP + 4 * index, low);
    chip.write(reg::TEMP + 4 * index + 2, high);
}

#[test]
fn work_memory_ports_preserve_the_other_half_and_ignore_unused_bits() {
    let mut chip = Scsp::new(Config);
    for (base, last, mask) in [
        (reg::TEMP, 127, 0xFF),
        (reg::MEMS, 31, 0xFF),
        (reg::MIXS, 15, 0x0F),
    ] {
        for at in [base, base + 4 * last] {
            chip.write(at, 0xFFFF);
            chip.write(at + 2, 0xABCD);
            assert_eq!(chip.read(at), Some(mask));
            chip.write_lanes(at, 0, 0xFF00);
            chip.write_lanes(at + 3, 0x42, 0xFF);
            assert_eq!(chip.read(at + 2), Some(0xAB42));
            assert_eq!(chip.read(at + 1), Some(mask));
            chip.write_lanes(at + 1, 0xEF, 0xFF);
            chip.write_lanes(at + 2, 0x8100, 0xFF00);
            assert_eq!(chip.read(at), Some(0xEF & mask));
            assert_eq!(chip.read(at + 2), Some(0x8142));
        }
    }
    assert_eq!(chip.state().temp[127], -0x7E_BD11);
    assert_eq!(chip.state().mems[31], -0x7E_BD11);
    assert_eq!(chip.state().mixs[15], -0x7_EBD1);
    chip.write(reg::COEF + 126, 0xFFFF);
    assert_eq!(chip.read(reg::COEF + 126), Some(0xFFF8));
    chip.write(reg::EFREG + 30, 0xFFFF);
    chip.write_lanes(reg::EFREG + 30, 0x8000, 0xFF00);
    assert_eq!(chip.state().efreg[15], -32_513);
    chip.run_sample_with_input([0, -2]);
    chip.write(reg::EXTS + 2, 0);
    assert_eq!(chip.read(reg::EXTS + 2), Some(0xFFFE));
}

#[test]
fn external_words_reach_the_dsp_and_dry_sends_in_the_same_period() {
    let mut chip = Scsp::new(Config);
    // Invert EX0 at the start and EX1 at the end of the pass. The
    // following steps return them through EFREG 0 and 1 respectively.
    chip.write(reg::COEF, 0x8000);
    instruction(&mut chip, 0, [0, 0xAC00, 2, 0]);
    instruction(&mut chip, 1, [0, 0, 0x1000, 0]);
    instruction(&mut chip, 126, [0, 0xAC40, 2, 0]);
    instruction(&mut chip, 127, [0, 0, 0x1100, 0]);
    chip.write(0x016, 0xFF);
    chip.write(0x036, 0xEF);
    // Even with MVOL and both dry sends off, the DSP gets full scale.
    // Negating -32768 saturates in the DSP shifter.
    let muted = chip.run_sample_with_input([i16::MIN, i16::MAX]);
    assert_eq!(muted, DacSample::Bits16([0; 2]));
    assert_eq!(chip.state().efreg[..2], [i16::MAX, -i16::MAX]);
    chip.write(reg::COMMON, 15);
    let wet = chip.run_sample_with_input([43, -257]);
    assert_eq!(wet, DacSample::Bits16([-43, 257]));

    // The dry pair cancels its inverse even across a discontinuity.
    chip.write(0x216, 0xFF);
    chip.write(0x236, 0xEF);
    for pair in [[-5000, 0], [0, 313], [101, -5]] {
        assert_eq!(chip.run_sample_with_input(pair), DacSample::Bits16([0; 2]));
        assert_eq!(chip.state().efreg[..2], [-pair[0], -pair[1]]);
        assert_eq!(chip.state().mixs, [0; 16]);
    }
    assert_eq!(chip.run_sample(), DacSample::Bits16([0; 2]));
    assert_eq!(chip.state().efreg[..2], [0; 2]);
    assert_eq!(chip.state().exts, [0; 2]);
}

#[test]
fn the_dsp_mixes_current_cd_audio_with_the_previous_slot_send() {
    let mut chip = Scsp::new(Config);
    // Alternate 100 and -200 on MIXS 0. Only EFREG 0 reaches the DAC.
    assert!(chip.write_sound_ram(0, &[0, 100, 0xFF, 0x38]));
    chip.write(6, 2);
    chip.write(0x0C, 0x100);
    chip.write(0x14, 7);
    chip.write(0x16, 0xE0);
    chip.write(0, 0x1820);
    chip.write(reg::COMMON, 15);
    // Accumulate both operands with gain -1 and return the sum.
    chip.write(reg::COEF, 0x8000);
    instruction(&mut chip, 0, [0, 0xA800, 2, 0]);
    instruction(&mut chip, 1, [0, 0xAC00, 1, 0]);
    instruction(&mut chip, 2, [0, 0, 0x1000, 0]);
    let first = chip.run_sample_with_input([11, 0]);
    let second = chip.run_sample_with_input([22, 0]);
    assert_eq!(first, DacSample::Bits16([-11; 2]));
    assert_eq!(second, DacSample::Bits16([-122; 2]));
    assert_eq!(chip.run_sample(), DacSample::Bits16([200; 2]));
}

#[test]
fn every_send_level_feeds_the_next_pass_before_the_stereo_return() {
    // ISEL 15 feeds EFREG 3 with inverted polarity and full gain.
    // Successive samples distinguish rounding of a negative send from
    // rounding at EFREG. No direct send is enabled.
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &(-257_i16).to_be_bytes()));
    chip.write(6, 1);
    chip.write(0x0C, 0x100);
    chip.write(0, 0x1820);
    chip.write(reg::COMMON, 15);
    chip.write(3 * SLOT_STRIDE + 0x16, 0xFF);
    chip.write(reg::COEF + 126, 0x8000);
    instruction(&mut chip, 0, [0, 0xABC0, 2, 0x7E00]);
    instruction(&mut chip, 1, [0, 0, 0x1300, 0]);
    let mut previous = 0;
    for (level, mix) in (0..=7).zip([0, -65, -129, -257, -514, -1028, -2056, -4112]) {
        chip.write(0x14, 0x78 | level);
        assert_eq!(chip.run_sample(), DacSample::Bits16([previous, 0]));
        assert_eq!(chip.state().mixs[15], mix);
        previous = i16::try_from(-mix / 16).unwrap();
    }
    chip.write(0x14, 0);
    assert_eq!(chip.run_sample(), DacSample::Bits16([257, 0]));
    assert_eq!(chip.state().mixs, [0; 16]);
}

#[test]
fn sends_sum_after_slot_attenuation_and_wrap_at_twenty_bits() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[0x7F, 0xFF]));
    for base in [0, SLOT_STRIDE, 31 * SLOT_STRIDE] {
        chip.write(base + 6, 1);
        chip.write(base + 0x0C, 0x100);
        chip.write(base + 0x14, 7);
        chip.write(base, 0x1820);
    }
    chip.write(31 * SLOT_STRIDE + 0x0A, 0x8000);
    chip.write(31 * SLOT_STRIDE + 0x0C, 16);
    chip.write(31 * SLOT_STRIDE + 0x14, 15);
    chip.run_sample();
    assert_eq!(chip.state().mixs[0], -32);
    assert_eq!(chip.state().mixs[1], 16 * 16_255);
}

#[test]
fn shift_modes_read_the_previous_accumulator_and_keep_both_guard_bits() {
    for (high, expected) in [
        (0x4000, [0x40_0000, 0x7F_FFFF, -0x80_0000, 0x40_0000]),
        (0xBFFF, [-0x40_0100, -0x80_0000, 0x7F_FE00, -0x40_0100]),
    ] {
        let mut chip = Scsp::new(Config);
        temp(&mut chip, 0, high, 0);
        // Keep adding TEMP[0] to zero and observe the preceding sum.
        for mode in 0..4_u16 {
            instruction(
                &mut chip,
                u32::from(mode) + 1,
                [0x81 + mode, 0, mode << 4, 0],
            );
        }
        chip.run_sample();
        assert_eq!(chip.state().temp[1..5], expected);
    }
    let mut chip = Scsp::new(Config);
    temp(&mut chip, 0, 0x8000, 0);
    chip.write(reg::COEF, 0x8000);
    // Four products of +2^23 overflow the 26-bit accumulator to -2^25.
    // ZERO wins over negated B on the first step.
    for step in 0..4 {
        let control = if step == 0 { 7 } else { 1 };
        instruction(&mut chip, step, [0, 0x2000, control, 0]);
    }
    instruction(&mut chip, 4, [0x81, 0, 4, 0]);
    instruction(&mut chip, 5, [0x82, 0, 0, 0]);
    chip.run_sample();
    assert_eq!(chip.state().temp[1..3], [-0x80_0000, 0x7F_FFFF]);
}

#[test]
fn signed_products_round_down_and_fraction_writes_take_effect_one_step_later() {
    let mut chip = Scsp::new(Config);
    temp(&mut chip, 0, 0xFFFF, 0xFF);
    temp(&mut chip, 1, 16, 0); // 4096 exposes the multiplier directly.
    chip.write(reg::COEF, 8);
    instruction(&mut chip, 0, [0, 0x2000, 2, 0]); // -1 / 4096
    instruction(&mut chip, 1, [0x0182, 0, 0x72, 0]); // FRCL low 12 bits
    instruction(&mut chip, 2, [0x0183, 0, 2, 0]);
    instruction(&mut chip, 3, [0x0084, 0, 0, 0]);
    instruction(&mut chip, 4, [0x0100, 0, 0x42, 0]); // FRCL signed high 13
    instruction(&mut chip, 5, [0x0100, 0, 2, 0]);
    instruction(&mut chip, 6, [0x0085, 0, 0, 0]);
    chip.run_sample();
    assert_eq!(chip.state().temp[2..6], [-1, 0, 4095, -1]);
}

#[test]
fn saved_y_slices_and_unassigned_inputs_hold_the_previous_operand() {
    let mut chip = Scsp::new(Config);
    instruction(&mut chip, 0, [0, 0x0C00, 8, 0]); // YRL from EXTS 0
    instruction(&mut chip, 1, [0, 0xCC40, 10, 0]); // X = EXTS 1, old Y high
    instruction(&mut chip, 2, [0x81, 0xEFC0, 2, 0]); // IRA 3Fh, saved low
    instruction(&mut chip, 3, [0x82, 0, 0, 0]);
    chip.run_sample_with_input([i16::MIN, 16]);
    assert_eq!(chip.state().temp[1..3], [-4096, 256]);
}

#[test]
fn temp_reads_precede_writes_and_both_offsets_follow_the_counter() {
    let mut chip = Scsp::new(Config);
    temp(&mut chip, 0, 10, 0);
    temp(&mut chip, 127, 20, 0);
    instruction(&mut chip, 0, [0x80, 0, 0, 0]);
    instruction(&mut chip, 1, [0x81, 0, 0, 0]);
    chip.run_sample();
    assert_eq!((chip.read(0xC02), chip.read(0xC06)), (Some(0), Some(10)));
    chip.run_sample();
    assert_eq!((chip.read(0xDFE), chip.read(0xC02)), (Some(0), Some(20)));
}

#[test]
fn delay_words_round_trip_in_both_formats_through_sound_ram() {
    // Sign, exponent transitions, truncation and the two linear endpoints.
    for (linear, high, low, packed, expanded) in [
        (0, 0, 0, 0x6000, 0),
        (0, 0xFFFF, 0xFF, 0xE7FF, -1),
        (0, 0x8000, 0, 0x8000, -0x80_0000),
        (0, 0x7FFF, 0xFF, 0x07FF, 0x7F_F800),
        (0, 0x0007, 0xFF, 0x67FF, 2047),
        (0, 0x0008, 0, 0x5800, 2048),
        (0, 0xFFF7, 0xFF, 0xDFFF, -2049),
        (0x100, 0x8000, 0xFF, 0x8000, -0x80_0000),
        (0x100, 0x7FFF, 0xFF, 0x7FFF, 0x7F_FF00),
    ] {
        let mut chip = Scsp::new(Config);
        temp(&mut chip, 0, high, low);
        chip.write(reg::MADRS + 62, 1);
        instruction(&mut chip, 1, [0, 0, 0x4000, linear | 0x7C]);
        instruction(&mut chip, 3, [0, 0, 0x2000, linear | 0x7C]);
        instruction(&mut chip, 5, [0, 0x3F, 0, 0]);
        chip.run_sample();
        assert_eq!(&chip.sound_ram()[2..4], &u16::to_be_bytes(packed));
        assert_eq!(chip.state().mems[31], expanded);
    }
}

#[test]
fn read_latency_is_two_steps_and_input_selection_precedes_mems_writeback() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[0xFF, 0xFE]));
    chip.write(reg::MEMS + 2, 1);
    chip.write(reg::COEF, 0x8000);
    instruction(&mut chip, 1, [0, 0, 0x2000, 0x100]);
    instruction(&mut chip, 2, [0, 0x21, 0, 0]);
    instruction(&mut chip, 3, [0, 0xA020, 2, 0]); // Read old MEMS 0 and replace it.
    instruction(&mut chip, 4, [0x81, 0xA022, 2, 0]); // Reuse the read result.
    instruction(&mut chip, 5, [0x82, 0, 0, 0]);
    chip.run_sample();
    assert_eq!(chip.state().mems[..3], [-512, 0, -512]);
    assert_eq!(chip.state().temp[1..3], [-256, 512]);
}

#[test]
fn the_delay_port_arbitrates_a_conflict_with_one_shared_address_latch() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[0x12, 0x34, 0, 0]));
    temp(&mut chip, 0, 0x5678, 0);
    instruction(&mut chip, 1, [0, 0, 0x6000, 0x100]);
    instruction(&mut chip, 2, [0, 0, 0, 1]); // NXADR while the read wins
    instruction(&mut chip, 3, [0, 0x20, 0, 0]);
    chip.run_sample();
    assert_eq!(chip.state().mems[0], 0x12_3400);
    assert_eq!(&chip.sound_ram()[..4], &[0x12, 0x34, 0x56, 0x78]);
}

#[test]
fn each_ring_size_wraps_independently_of_the_table_and_base() {
    for length in 0..4 {
        let mut chip = Scsp::new(Config);
        chip.write(reg::RING, length << 7 | 1);
        chip.write(reg::MADRS, 0xFFFF);
        instruction(&mut chip, 127, [0, 0, 0x2000, 0]);
        chip.run_sample();
        let mask = (8192_u32 << length) - 1;
        assert_eq!(u32::from(chip.state().dsp.counter), mask);
        assert_eq!(chip.state().dsp.ram_word, 4096 + mask);
        chip.run_sample();
        assert_eq!(chip.state().dsp.ram_word, 4096 + mask - 1);
        instruction(&mut chip, 127, [0, 0, 0xA000, 1]); // TABLE, NXADR
        chip.run_sample();
        assert_eq!(chip.state().dsp.ram_word, 4096);
        chip.write(reg::RING, 127);
        chip.write(reg::MADRS, 4098);
        instruction(&mut chip, 127, [0, 0, 0xA000, 0]);
        chip.run_sample();
        assert_eq!(chip.state().dsp.ram_word, 2);
    }
}

#[test]
fn address_latch_uses_the_old_offset_then_signed_input_or_shifted_output() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::MADRS, 10);
    chip.write(reg::MEMS + 2, 0xFE00); // high byte -2
    temp(&mut chip, 0, 0xFFD0, 0); // high twelve bits -3
    instruction(&mut chip, 1, [0, 0, 0x4080, 0x102]); // store at 10, latch -2
    instruction(&mut chip, 3, [0, 0, 0x40B0, 0x102]); // store at 8, latch -3
    instruction(&mut chip, 5, [0, 0, 0x4000, 0x102]); // store at 7
    chip.run_sample();
    assert_eq!(
        &chip.sound_ram()[14..22],
        &[0xFF, 0xD0, 0xFF, 0xD0, 0, 0, 0xFF, 0xD0]
    );
}

#[test]
fn the_last_fitted_word_does_not_alias_the_upper_half() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::RING, 63);
    chip.write(reg::MADRS, 4095);
    assert!(chip.write_sound_ram(0, &[0x40, 0x20]));
    temp(&mut chip, 0, 0x1234, 0);
    instruction(&mut chip, 1, [0, 0, 0xC000, 0x100]);
    instruction(&mut chip, 3, [0, 0, 0xC000, 0x101]);
    instruction(&mut chip, 5, [0, 0, 0xA000, 0x101]);
    instruction(&mut chip, 7, [0, 0x20, 0, 0]);
    chip.run_sample();
    assert_eq!(&chip.sound_ram()[SOUND_RAM_BYTES - 2..], &[0x12, 0x34]);
    assert_eq!(&chip.sound_ram()[..2], &[0x40, 0x20]);
    assert_eq!(chip.state().mems[0], 0);
}

#[test]
fn the_last_write_and_accumulator_survive_the_sample_boundary() {
    let mut chip = Scsp::new(Config);
    temp(&mut chip, 0, 0xFFAB, 1);
    temp(&mut chip, 1, 0x1234, 0);
    instruction(&mut chip, 0, [0, 0, 0x1F00, 0]);
    instruction(&mut chip, 127, [0x0100, 0, 0x4000, 0x100]);
    chip.run_sample();
    assert_eq!(&chip.sound_ram()[..2], &[0; 2]);
    let saved = *chip.state();
    Scsp::validate(&saved, chip.config()).unwrap();
    let mut replay = Scsp::new(Config);
    replay.load_scalars(&saved);
    for console in [&mut chip, &mut replay] {
        console.run_sample();
        assert_eq!(console.read(reg::EFREG + 30), Some(0x1234));
        assert_eq!(&console.sound_ram()[..2], &[0xFF, 0xAB]);
    }
    assert_eq!(chip.state(), replay.state());
}

#[test]
fn saved_pipeline_and_work_memories_reject_out_of_range_values() {
    let mut state = ScspState::power_on();
    let invalid = |state: &ScspState| {
        assert_eq!(
            Scsp::validate(state, &Config),
            Err(StateError::InvalidScalar)
        );
    };
    state.dsp.accumulator = 1 << 25;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.dsp.address = -2049;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.dsp.fraction = 4096;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.dsp.input = -0x80_0001;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.dsp.saved_y = 0x80_0000;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.dsp.read_value = -0x80_0001;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    // An idle port clears its address. Either pending operation can
    // retain the last word of the 19-bit address space.
    state.dsp.ram_word = 0x7_FFFF;
    invalid(&state);
    state.dsp.read_linear = Some(false);
    Scsp::validate(&state, &Config).unwrap();
    state.dsp.read_linear = None;
    state.dsp.write_word = Some(0);
    Scsp::validate(&state, &Config).unwrap();
    state.dsp.ram_word = 0x8_0000;
    invalid(&state);
    state.dsp = Dsp::POWER_ON;
    state.temp[127] = -0x80_0001;
    invalid(&state);
    state.temp[127] = 0x7F_FFFF;
    state.mems[31] = 0x80_0000;
    invalid(&state);
    state.mems[31] = -0x80_0000;
    state.mixs[15] = -0x8_0001;
    invalid(&state);
}
