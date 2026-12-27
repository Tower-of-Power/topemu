// SPDX-License-Identifier: MPL-2.0
//! SCSP-13. Original programs for the signal paths in Sega's SCSP User's
//! Manual ST-077-R2-052594, figs. 4.5–4.7, 4.53 and 5.1. The manual gives
//! the memory map, widths and routing. Instruction bits, pipeline timing and
//! integer results follow R-08 and chip rules 6, 14 and 18 (single-source,
//! Mednafen, U-4843, U-4845 and U-4849). All inputs enter through chip ports.

use top_scsp::{Config, DacSample, Scsp, reg};

/// Four consecutive bus words, most significant program word first.
fn step(chip: &mut Scsp, index: u16, words: [u16; 4]) {
    let start = reg::MPRO + 8 * u32::from(index);
    for (address, value) in (start..).step_by(2).zip(words) {
        chip.write(address, value);
    }
}

fn temp_zero(chip: &mut Scsp, value: i32) {
    let [_, high, middle, low] = value.to_be_bytes();
    chip.write(reg::TEMP, u16::from(low));
    chip.write(reg::TEMP + 2, u16::from_be_bytes([high, middle]));
}

#[test]
fn every_mpro_step_records_the_preceding_sum_across_two_passes() {
    // Table 2.2, p. 11 and §5.2, p. 107. A rising coefficient ramp
    // runs twice, first at unity in multiplier units, then at twice
    // that gain. TWT records every partial sum. EWT retains the last 16.
    let mut chip = Scsp::new(Config);
    chip.write(reg::MEMS + 126, 16); // MEMS 31 = 4096
    chip.write(reg::MEMS + 2, 32); // MEMS 0 = 8192
    for index in 0..64_u16 {
        let coefficient = (index << 9).wrapping_sub(0x4000);
        chip.write(reg::COEF + 2 * u32::from(index), coefficient);
    }
    for index in 0..128 {
        let source = if index < 64 { 0xA7C0 } else { 0xA000 };
        let control = 0x1001 | (index % 16) << 8; // EWT, B = ACC
        step(
            &mut chip,
            index,
            [0x80 | index, source, control, (index % 64) << 9],
        );
    }

    // Sum of the first k terms of -2048, -1984, ..., +1984.
    let sum = |k: i32| 32 * k * (k - 65);
    let prefix = |n: i32| sum(n.min(64)) + 2 * sum((n - 64).max(0));
    for (pass, carry) in [(0, 0), (1, -6144)] {
        chip.run_sample();
        for index in 0..128_usize {
            // The TEMP pointer moves back one word between passes.
            let at = (index + 128 - pass) % 128;
            let expected = carry + prefix(i32::try_from(index).unwrap());
            assert_eq!(chip.state().temp[at], expected, "pass {pass}, step {index}");
            if index >= 112 {
                let effect = chip.state().efreg[index - 112];
                assert_eq!(i32::from(effect), expected.div_euclid(256));
            }
        }
        assert_eq!(chip.state().dsp.accumulator, carry - 6144);
    }
}

#[test]
fn both_saturation_rails_leave_the_guard_bits_available_for_cancellation() {
    // Fig. 5.1. Add two copies of -X, one count beyond half scale each.
    // Read that sum in all four SHIFT modes, then subtract it from -X.
    // Clipping the accumulator would prevent exact cancellation.
    for (input, shifted) in [
        (-0x40_0001, [0x7F_FFFF, 0x7F_FFFF, 4, -0x7F_FFFE]),
        (0x40_0001, [-0x80_0000, -0x80_0000, -4, 0x7F_FFFE]),
    ] {
        let mut chip = Scsp::new(Config);
        temp_zero(&mut chip, input);
        chip.write(reg::COEF, 0x8000); // -1
        step(&mut chip, 0, [0, 0x2000, 2, 0]);
        step(&mut chip, 1, [0, 0x2000, 1, 0]);
        step(&mut chip, 2, [0x81, 0, 0x1001, 0]);
        step(&mut chip, 3, [0x82, 0, 0x1111, 0]);
        step(&mut chip, 4, [0x83, 0, 0x1221, 0]);
        step(&mut chip, 5, [0x84, 0x2000, 0x1335, 0]); // NEGB, BSEL
        step(&mut chip, 6, [0x85, 0, 0x1400, 0]);
        chip.run_sample();
        assert_eq!(chip.state().temp[1..5], shifted);
        assert_eq!(chip.state().temp[5], input);
        for (index, value) in shifted.into_iter().chain([input]).enumerate() {
            assert_eq!(i32::from(chip.state().efreg[index]), value.div_euclid(256));
        }
    }
}

/// Write one 24-bit input in both formats and read an independently
/// supplied code in both formats. An inverse pair of conversion errors
/// cannot hide behind a round trip. All four addresses are table words.
fn conversions(input: i32, packed: u16, code: u16, expanded: i32) {
    let mut chip = Scsp::new(Config);
    temp_zero(&mut chip, input);
    chip.write(reg::MADRS + 2, 2);
    let bytes = code.to_be_bytes();
    assert!(chip.write_sound_ram(4, &bytes));
    assert!(chip.write_sound_ram(6, &bytes));
    // B = TEMP 0 on every step. Write at 0 and 1, read at 2 and 3.
    step(&mut chip, 1, [0, 0, 0xC000, 0]);
    step(&mut chip, 3, [0, 0, 0xC000, 0x101]);
    step(&mut chip, 5, [0, 0, 0xA000, 4]);
    step(&mut chip, 7, [0, 0x3F, 0xA000, 0x105]);
    step(&mut chip, 9, [0, 0x3E, 0, 0]);
    chip.run_sample();
    let ram = chip.sound_ram();
    assert_eq!(ram[..2], packed.to_be_bytes(), "PACK {input}");
    assert_eq!(ram[2..4], input.to_be_bytes()[1..3], "NOFL {input}");
    assert_eq!(chip.state().mems[31], expanded, "UNPACK {code:04X}");
    let linear = i32::from(i16::from_be_bytes(bytes)) * 256;
    assert_eq!(chip.state().mems[30], linear, "NOFL {code:04X}");
}

#[test]
fn delay_float_exponents_truncate_on_write_and_expand_both_signs_on_read() {
    // R-08, Delay memory. Walk the two sides of each power-of-two
    // boundary. A payload of 345h represents mantissas +2885 and -3259.
    for exponent in 0..12_u16 {
        let unit = 2048 >> exponent;
        let field = exponent << 11;
        conversions(2049 * unit - 1, field, field | 0x0345, 2885 * unit);
        conversions(2885 * unit, field | 0x0345, field, 2048 * unit);
        conversions(
            -2048 * unit - 1,
            field | 0x87FF,
            field | 0x8345,
            -3259 * unit,
        );
    }
    // The short range retains all low bits. Exponents D..F alias C
    // on input but cannot be emitted by PACK (U-4843).
    for exponent in 12..=15 {
        let field = exponent << 11;
        conversions(837, 0x6345, field | 0x0345, 837);
        conversions(-1211, 0xE345, field | 0x8345, -1211);
    }
    conversions(0x7F_FFFF, 0x07FF, 0x8000, -0x80_0000);
    conversions(-0x80_0000, 0x8000, 0x07FF, 0x7F_F800);
}

#[test]
fn the_last_table_read_arrives_two_steps_later_without_forwarding_to_ira() {
    // Fig. 5.1 and §5.2. Step 127 reads table word FFFFh + 1 in
    // linear mode. The same address must work after the counter moves.
    // The following pass samples the read bus at t+1, t+2 and t+3.
    let mut chip = Scsp::new(Config);
    chip.write(reg::RING, 1);
    chip.write(reg::MADRS + 2, 0xFFFF);
    chip.write(reg::COEF, 0x8000);
    step(&mut chip, 127, [0, 0, 0xA000, 0x105]);
    step(&mut chip, 0, [0, 0x20, 0, 0]);
    step(&mut chip, 1, [0, 0xA061, 2, 0]); // negate old MEMS 1, replace it
    step(&mut chip, 2, [0, 0xA062, 0x1002, 0]); // negate new MEMS 1
    step(&mut chip, 3, [0, 0, 0x1100, 0]);
    // The request is issued on one edge and serviced on the next.
    chip.run_sample();
    let mut previous = 0;
    for word in [-315_i16, 1234, -7] {
        assert!(chip.write_sound_ram(0x2000, &word.to_be_bytes()));
        chip.run_sample();
        assert_eq!(
            chip.state().mems[..3],
            [previous, word, word].map(|v| i32::from(v) * 256)
        );
        assert_eq!(chip.state().efreg[..2], [-previous, -word]);
        previous = word;
    }
}

#[test]
fn each_ring_size_delays_cd_right_by_one_sample_alongside_the_slot_send() {
    // Table 4.41, pp. 80, 84–88 and 107. A sign-inverting delay writes
    // at MADRS 31 + ADRS (1 - 1) relative to the descending pointer.
    // NXADR reads the preceding pass. RBP = 1 puts the ring at byte 2000h.
    for (control, last_byte_pair) in [
        (0x001, 0x5FFE_usize),
        (0x081, 0x9FFE),
        (0x101, 0x1_1FFE),
        (0x181, 0x2_1FFE),
    ] {
        let mut chip = Scsp::new(Config);
        chip.write(reg::RING, control);
        chip.write(reg::MADRS + 62, 1);
        chip.write(reg::MEMS + 70, 0xFF00); // high byte of MEMS 17 = -1
        chip.write(reg::COEF, 0x8000); // -1
        chip.write(reg::COEF + 2, 0x4000); // +1/2
        step(&mut chip, 0, [0, 0x0440, 0x0080, 0]); // ADRL
        step(&mut chip, 1, [0, 0, 0x2000, 0x017F]); // MRD, NOFL, ADREB, NXADR
        step(&mut chip, 3, [0, 0x003F, 0, 0]); // IWT to MEMS 31
        step(&mut chip, 4, [0, 0xA7C0, 2, 0]); // restore delayed right
        step(&mut chip, 5, [0, 0xABC0, 1, 0x0200]); // add half of MIXS 15
        step(&mut chip, 6, [0, 0, 0x1F00, 0]); // EFREG 15 to left
        step(&mut chip, 7, [0, 0xAC00, 2, 0]); // negate current left
        step(&mut chip, 8, [0, 0, 0x1000, 0]); // EFREG 0 to right
        step(&mut chip, 126, [0, 0xAC40, 2, 0]); // negate current right
        step(&mut chip, 127, [0, 0, 0x4000, 0x017E]); // MWT across boundary

        // Slot 0 sends only to MIXS 15. Add each dry CD word on its own side.
        for (at, word) in (0..).step_by(2).zip([200_i16, -300, 400, 0]) {
            assert!(chip.write_sound_ram(at, &word.to_be_bytes()));
        }
        chip.write(6, 4);
        chip.write(12, 0x0100);
        chip.write(0x14, 0x7F);
        chip.write(0, 0x1820);
        chip.write(0x016, 0xEF);
        chip.write(0x1F6, 0xFF);
        chip.write(0x216, 0xFF);
        chip.write(0x236, 0xEF);
        chip.write(reg::COMMON, 15);

        // Left = L + previous R + previous slot / 2. Right = R - L.
        // On underrun the delayed signal lasts one more period.
        for (pair, wet_left, output) in [
            ([1200, -40], 0, [1200, -1240]),
            ([-600, 500], 60, [-540, 1100]),
            ([32_000, -1000], 350, [32_350, i16::MIN]),
        ] {
            let actual = chip.run_sample_with_input(pair);
            assert_eq!(chip.state().exts, pair);
            assert_eq!(chip.state().efreg[15], wet_left);
            assert_eq!(actual, DacSample::Bits16(output), "RBL/RBP {control:03X}");
        }
        assert_eq!(chip.run_sample(), DacSample::Bits16([-800, 0]));
        let ram = chip.sound_ram();
        for (at, word) in [
            (0x2000, 40_i16),
            (last_byte_pair, -500),
            (last_byte_pair - 2, 1000),
        ] {
            assert_eq!(ram[at..at + 2], word.to_be_bytes(), "byte {at:X}");
        }
        assert_eq!(chip.run_sample(), DacSample::Bits16([0; 2]));
    }
}
