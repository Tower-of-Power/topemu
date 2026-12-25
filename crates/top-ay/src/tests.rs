// SPDX-License-Identifier: MPL-2.0

use top_state::{Pod, Put, StateError};

use super::{
    AY_DAC_TABLE, AyChip, AyOutput, AySnapshot, AyVariant, VARIANT_AY38910, VARIANT_SUNSOFT_5B,
    VARIANT_YM2149F_SEL_HIGH, VARIANT_YM2149F_SEL_LOW, YM_DAC_TABLE, channel_dac, reg_mask,
};

struct SliceWriter<'a>(&'a mut [u8]);

impl Put for SliceWriter<'_> {
    fn put(&mut self, data: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(data.len());
        head.copy_from_slice(data);
        self.0 = tail;
    }
}

const ALL_VARIANTS: [AyVariant; 4] = [
    AyVariant::Ay38910,
    AyVariant::Ym2149f { sel_low: false },
    AyVariant::Ym2149f { sel_low: true },
    AyVariant::Sunsoft5b,
];

fn expected_envelope_sequence(shape: u8, max: u8, steps: usize) -> [u8; 96] {
    let mut seq = [0u8; 96];
    let continue_flag = (shape & 0x08) != 0;
    let attack = (shape & 0x04) != 0;
    let alternate = (shape & 0x02) != 0;
    let hold = (shape & 0x01) != 0;

    let mut level = if attack { 0 } else { max };
    let mut rising = attack;
    let mut holding = false;

    for slot in &mut seq[..steps] {
        *slot = level;
        if holding {
            continue;
        }
        if rising {
            if level < max {
                level += 1;
                continue;
            }
        } else if level > 0 {
            level -= 1;
            continue;
        }
        if !continue_flag {
            level = 0;
            holding = true;
            continue;
        }
        if hold {
            if alternate {
                level = if rising { 0 } else { max };
            }
            holding = true;
        } else if alternate {
            rising = !rising;
        } else {
            level = if rising { 0 } else { max };
        }
    }
    seq
}

#[test]
fn cold_boot_defaults_for_all_variants() {
    let expected_tags = [
        VARIANT_AY38910,
        VARIANT_YM2149F_SEL_HIGH,
        VARIANT_YM2149F_SEL_LOW,
        VARIANT_SUNSOFT_5B,
    ];
    for (variant, expected_tag) in ALL_VARIANTS.into_iter().zip(expected_tags) {
        assert_eq!(variant.to_tag(), expected_tag);
        assert_eq!(AyVariant::from_tag(expected_tag), Ok(variant));

        let mut chip = AyChip::cold(variant);
        let snap = chip.snapshot();
        assert_eq!(snap, AySnapshot::cold(variant));
        assert_eq!(snap.validate(), Ok(()));
        assert_eq!(snap.selector, 0);
        assert_eq!(snap.regs, [0; 16]);
        assert_eq!(snap.clock_div_phase, 0);
        assert_eq!(snap.prescaler, 0);
        assert_eq!(snap.tone_elapsed, [0; 3]);
        assert_eq!(snap.tone_bits, 0);
        assert_eq!(snap.noise_elapsed, 0);
        assert_eq!(snap.lfsr, 1);
        assert_eq!(snap.env_elapsed, 0);
        assert_eq!(snap.env_level, 0);
        assert!(!snap.env_rising);
        assert!(snap.env_holding);
        assert_eq!(snap.held, [0; 3]);
        assert_eq!(chip.output(), AyOutput::from_channels([0, 0, 0]));

        // Envelope stays held at 0 until an R13 write.
        chip.write_register(0x07, 0x3f);
        chip.write_register(0x08, 0x10);
        chip.write_register(0x0b, 1);
        let out = chip.tick_clock(512);
        assert_eq!(chip.env_level(), 0);
        assert!(chip.env_holding());
        assert_eq!(out.a, 0);
    }
}

#[test]
fn register_masks_and_bus_readback_standalone_vs_5b() {
    let standalone_expected: [u8; 16] = [
        0xff, 0x0f, 0xff, 0x0f, 0xff, 0x0f, 0x1f, 0xff, 0x1f, 0x1f, 0x1f, 0xff, 0xff, 0x0f, 0xff,
        0xff,
    ];
    let five_b_expected: [u8; 16] = [
        0xff, 0x0f, 0xff, 0x0f, 0xff, 0x0f, 0x1f, 0x3f, 0x1f, 0x1f, 0x1f, 0xff, 0xff, 0x0f, 0x00,
        0x00,
    ];

    for variant in ALL_VARIANTS {
        let mut chip = AyChip::cold(variant);
        let expected = if variant.is_sunsoft_5b() {
            five_b_expected
        } else {
            standalone_expected
        };
        for reg in 0u8..16 {
            assert_eq!(reg_mask(variant, reg), expected[usize::from(reg)]);
            chip.write_select(reg);
            chip.write_data(0xff);
            assert_eq!(chip.peek_register(reg), Some(expected[usize::from(reg)]));
            if variant.is_sunsoft_5b() {
                assert_eq!(chip.read_data(), None);
            } else {
                assert_eq!(chip.read_data(), Some(expected[usize::from(reg)]));
            }
        }
        assert_eq!(chip.peek_register(16), None);
        assert_eq!(reg_mask(variant, 16), 0);

        // Nonzero upper nibble is retained in selector latch and gates writes & reads.
        let before = *chip.registers();
        for invalid_sel in [0x10u8, 0x20, 0x87, 0xfe, 0xff] {
            chip.write_select(invalid_sel);
            assert_eq!(chip.selector(), invalid_sel);
            chip.write_data(0x00);
            assert_eq!(*chip.registers(), before);
            assert_eq!(chip.read_data(), None);
        }

        // Selecting a valid register restores writes.
        chip.write_select(0x00);
        chip.write_data(0x42);
        assert_eq!(chip.peek_register(0x00), Some(0x42));
    }
}

#[test]
fn tone_period_zero_nonzero_and_shortening() {
    for variant in ALL_VARIANTS {
        let toggle_interval = if variant.divides_input_by_two() {
            16u64
        } else {
            8u64
        };

        // Period 0 behaves as period 1.
        let mut chip_p0 = AyChip::cold(variant);
        let mut chip_p1 = AyChip::cold(variant);
        chip_p0.write_register(0x00, 0);
        chip_p0.write_register(0x01, 0);
        chip_p1.write_register(0x00, 1);
        chip_p1.write_register(0x01, 0);
        for chip in [&mut chip_p0, &mut chip_p1] {
            // Enable tone A only, disable noise A, fixed max volume.
            chip.write_register(0x07, 0x3e);
            chip.write_register(0x08, 0x0f);
        }

        assert_eq!(chip_p0.tone_bits() & 1, 0);
        assert_eq!(chip_p0.output().a, 0);
        chip_p0.tick_clock(toggle_interval - 1);
        chip_p1.tick_clock(toggle_interval - 1);
        assert_eq!(chip_p0.tone_bits() & 1, 0);
        assert_eq!(chip_p1.tone_bits() & 1, 0);

        chip_p0.tick_clock(1);
        chip_p1.tick_clock(1);
        assert_eq!(chip_p0.tone_bits() & 1, 1);
        assert_eq!(chip_p1.tone_bits() & 1, 1);
        assert_eq!(chip_p0.output().a, 32_767);
        assert_eq!(chip_p1.output().a, 32_767);

        // Period 3 toggles at 3 * toggle_interval.
        let mut chip = AyChip::cold(variant);
        chip.write_register(0x02, 3);
        chip.write_register(0x07, 0x3f); // muted gate, generator must still run
        chip.tick_clock(3 * toggle_interval - 1);
        assert_eq!(chip.tone_bits() & 2, 0);
        chip.tick_clock(1);
        assert_eq!(chip.tone_bits() & 2, 2);

        // Shortening period from 10 to 2 after 5 elapsed ticks triggers on next qualifying clock.
        let mut short = AyChip::cold(variant);
        short.write_register(0x04, 10);
        short.tick_clock(5 * toggle_interval);
        assert_eq!(short.snapshot().tone_elapsed[2], 5);
        assert_eq!(short.tone_bits() & 4, 0);
        short.write_register(0x04, 2);
        assert_eq!(short.snapshot().validate(), Ok(()));
        short.tick_clock(toggle_interval);
        assert_eq!(short.tone_bits() & 4, 4);
        assert_eq!(short.snapshot().tone_elapsed[2], 0);
    }
}

#[test]
fn noise_lfsr_sequence_and_cadence() {
    for variant in ALL_VARIANTS {
        let noise_interval = if variant.divides_input_by_two() {
            32u64
        } else {
            16u64
        };

        let mut chip = AyChip::cold(variant);
        chip.write_register(0x06, 0); // Period 0 treated as 1.
        let mut expected_lfsr = 1u32;
        assert_eq!(chip.lfsr(), expected_lfsr);

        for _ in 0..32 {
            chip.tick_clock(noise_interval - 1);
            assert_eq!(chip.lfsr(), expected_lfsr);
            chip.tick_clock(1);
            let feedback = (expected_lfsr ^ (expected_lfsr >> 3)) & 1;
            expected_lfsr = (expected_lfsr >> 1) | (feedback << 16);
            assert_eq!(chip.lfsr(), expected_lfsr);
            assert_ne!(chip.lfsr(), 0);
        }

        // Nonzero period 5 advances at 5 * noise_interval.
        let mut chip_p5 = AyChip::cold(variant);
        chip_p5.write_register(0x06, 5);
        chip_p5.tick_clock(5 * noise_interval - 1);
        assert_eq!(chip_p5.lfsr(), 1);
        chip_p5.tick_clock(1);
        assert_eq!(chip_p5.lfsr(), 0x1_0000);
    }
}

#[test]
fn mixer_gates_and_dac_tables() {
    // Check AY vs YM/5B fixed-volume tables and YM/5B low envelope silence pair.
    for fixed in 0u8..16 {
        let ay_val = channel_dac(AyVariant::Ay38910, fixed, 0, true);
        let ym_val = channel_dac(AyVariant::Ym2149f { sel_low: false }, fixed, 0, true);
        let fb_val = channel_dac(AyVariant::Sunsoft5b, fixed, 0, true);
        assert_eq!(ay_val, AY_DAC_TABLE[usize::from(fixed)]);
        let expected_ym = if fixed == 0 {
            0
        } else {
            YM_DAC_TABLE[usize::from(fixed * 2 + 1)]
        };
        assert_eq!(ym_val, expected_ym);
        assert_eq!(fb_val, expected_ym);
        assert_eq!(ay_val, expected_ym);
        assert_eq!(channel_dac(AyVariant::Ay38910, fixed, 0, false), 0);
    }

    // Envelope levels 0 and 1 are both silent on YM2149F / Sunsoft 5B; level 2 is 219.
    assert_eq!(channel_dac(AyVariant::Sunsoft5b, 0x10, 0, true), 0);
    assert_eq!(channel_dac(AyVariant::Sunsoft5b, 0x10, 1, true), 0);
    assert_eq!(channel_dac(AyVariant::Sunsoft5b, 0x10, 2, true), 219);
    assert_eq!(channel_dac(AyVariant::Sunsoft5b, 0x10, 31, true), 32_767);
    assert_eq!(channel_dac(AyVariant::Ay38910, 0x10, 0, true), 0);
    assert_eq!(channel_dac(AyVariant::Ay38910, 0x10, 1, true), 260);

    // Gate truth table: (tone | tone_disable) & (noise | noise_disable).
    let mut chip = AyChip::cold(AyVariant::Sunsoft5b);
    chip.write_register(0x08, 0x0f);
    chip.write_register(0x09, 0x0f);
    chip.write_register(0x0a, 0x0f);
    // Cold state: tone_bits = 0, lfsr = 1 (noise_out = 1).
    // Ch A: tone enabled (0), noise disabled (1) -> gate closed -> 0.
    // Ch B: tone disabled (1), noise enabled (1) -> gate open -> 32_767.
    // Ch C: tone disabled (1), noise disabled (1) -> gate open -> 32_767.
    chip.write_register(0x07, 0b0010_1110);
    let out = chip.output();
    assert_eq!(out.a, 0);
    assert_eq!(out.b, 32_767);
    assert_eq!(out.c, 32_767);
    assert_eq!(out.mix, 65_534);

    // Advance noise once so lfsr = 0x1_0000 (noise_out = 0), tone A flipped twice (back to 0).
    chip.write_register(0x00, 1);
    chip.write_register(0x06, 1);
    let out2 = chip.tick_m2(32);
    assert_eq!(chip.lfsr() & 1, 0);
    assert_eq!(out2.a, 0);
    assert_eq!(out2.b, 0);
    assert_eq!(out2.c, 32_767);
    assert_eq!(out2.mix, 32_767);

    // All three channels open at full scale sum to 98_301.
    chip.write_register(0x07, 0x3f);
    let full = chip.output();
    assert_eq!(full.channels(), [32_767, 32_767, 32_767]);
    assert_eq!(full.mix, 98_301);
}

#[test]
fn envelope_all_16_shapes_ay38910() {
    for shape in 0u8..16 {
        let mut chip = AyChip::cold(AyVariant::Ay38910);
        chip.write_register(0x07, 0x3f);
        chip.write_register(0x08, 0x10);
        chip.write_register(0x0b, 1);
        chip.write_register(0x0c, 0);
        chip.write_register(0x0d, shape);

        let expected = expected_envelope_sequence(shape, 15, 48);
        for (step, &want_level) in expected[..48].iter().enumerate() {
            assert_eq!(
                chip.env_level(),
                want_level,
                "AY shape {shape:#x} step {step}"
            );
            assert_eq!(
                chip.output().a,
                AY_DAC_TABLE[usize::from(want_level)],
                "AY DAC shape {shape:#x} step {step}"
            );
            assert_eq!(chip.snapshot().validate(), Ok(()));
            chip.tick_clock(16);
        }
    }
}

#[test]
fn envelope_all_16_shapes_ym2149f_and_5b() {
    for (variant, step_clocks) in [
        (AyVariant::Ym2149f { sel_low: false }, 8u64),
        (AyVariant::Ym2149f { sel_low: true }, 16u64),
        (AyVariant::Sunsoft5b, 16u64),
    ] {
        for shape in 0u8..16 {
            let mut chip = AyChip::cold(variant);
            chip.write_register(0x07, 0x3f);
            chip.write_register(0x08, 0x10);
            chip.write_register(0x0b, 1);
            chip.write_register(0x0c, 0);
            chip.write_register(0x0d, shape);

            let expected = expected_envelope_sequence(shape, 31, 96);
            for (step, &want_level) in expected.iter().enumerate() {
                assert_eq!(
                    chip.env_level(),
                    want_level,
                    "YM/5B shape {shape:#x} step {step}"
                );
                assert_eq!(
                    chip.output().a,
                    YM_DAC_TABLE[usize::from(want_level)],
                    "YM/5B DAC shape {shape:#x} step {step}"
                );
                assert_eq!(chip.snapshot().validate(), Ok(()));
                chip.tick_m2(step_clocks);
            }
        }
    }
}

#[test]
fn envelope_period_zero_and_r13_rewrite_resets_elapsed_and_hold() {
    for (variant, p0_clocks, p1_clocks) in [
        (AyVariant::Ay38910, 8u64, 16u64),
        (AyVariant::Ym2149f { sel_low: false }, 4u64, 8u64),
        (AyVariant::Ym2149f { sel_low: true }, 8u64, 16u64),
        (AyVariant::Sunsoft5b, 16u64, 16u64),
    ] {
        // Period 0 interval check.
        let mut chip = AyChip::cold(variant);
        chip.write_register(0x0b, 0);
        chip.write_register(0x0c, 0);
        chip.write_register(0x0d, 0x0c); // Attack up repeating.
        assert_eq!(chip.env_level(), 0);
        chip.tick_clock(p0_clocks - 1);
        assert_eq!(chip.env_level(), 0);
        chip.tick_clock(1);
        assert_eq!(chip.env_level(), 1);

        // Period 1 interval check.
        let mut chip1 = AyChip::cold(variant);
        chip1.write_register(0x0b, 1);
        chip1.write_register(0x0c, 0);
        chip1.write_register(0x0d, 0x0c);
        chip1.tick_clock(p1_clocks - 1);
        assert_eq!(chip1.env_level(), 0);
        chip1.tick_clock(1);
        assert_eq!(chip1.env_level(), 1);

        // R13 rewrite ends hold and resets elapsed time.
        chip1.write_register(0x0d, 0x00); // Single decay then hold 0.
        chip1.tick_clock(p1_clocks * 40);
        assert!(chip1.env_holding());
        assert_eq!(chip1.env_level(), 0);
        chip1.write_register(0x0d, 0x00);
        assert!(!chip1.env_holding());
        assert_eq!(chip1.env_level(), variant.env_max());
        assert_eq!(chip1.snapshot().env_elapsed, 0);
    }
}

#[test]
fn sel_low_halves_ym2149f_and_matches_5b_cadence() {
    let mut ym_high = AyChip::cold(AyVariant::Ym2149f { sel_low: false });
    let mut ym_low = AyChip::cold(AyVariant::Ym2149f { sel_low: true });
    let mut five_b = AyChip::cold(AyVariant::Sunsoft5b);

    let program = [
        (0x00u8, 5u8),
        (0x02, 11),
        (0x04, 17),
        (0x06, 3),
        (0x07, 0x18),
        (0x08, 0x10),
        (0x09, 0x0d),
        (0x0a, 0x09),
        (0x0b, 2),
        (0x0d, 0x0e),
    ];
    for &(reg, val) in &program {
        ym_high.write_register(reg, val);
        ym_low.write_register(reg, val);
        five_b.write_register(reg, val);
    }

    for _ in 0..256 {
        let out_high = ym_high.tick_clock(1);
        let out_low = ym_low.tick_clock(2);
        let out_5b = five_b.tick_m2(2);
        assert_eq!(out_high, out_low);
        assert_eq!(out_low, out_5b);
    }
}

#[test]
fn reset_hardware_vs_console_soft_reset() {
    for variant in ALL_VARIANTS {
        let mut chip = AyChip::cold(variant);
        chip.write_register(0x00, 0x23);
        chip.write_register(0x07, 0x2a);
        chip.write_register(0x08, 0x0e);
        chip.write_register(0x0b, 4);
        chip.write_register(0x0d, 0x0e);
        chip.write_select(0x5a);
        chip.tick_clock(137);

        let before_snap = chip.snapshot();
        let before_digest = chip.digest();

        chip.on_console_soft_reset();
        if variant.is_sunsoft_5b() {
            assert_eq!(chip.snapshot(), before_snap);
            assert_eq!(chip.digest(), before_digest);
        } else {
            assert_eq!(chip.snapshot(), AySnapshot::cold(variant));
        }

        chip.reset_hardware();
        assert_eq!(chip.variant(), variant);
        assert_eq!(chip.snapshot(), AySnapshot::cold(variant));
    }
}

#[test]
fn snapshot_validation_and_atomic_rejection() {
    let mut chip = AyChip::cold(AyVariant::Sunsoft5b);
    chip.write_register(0x00, 0x34);
    chip.write_register(0x07, 0x12);
    chip.write_register(0x08, 0x10);
    chip.write_register(0x0b, 2);
    chip.write_register(0x0d, 0x0a);
    chip.write_select(0x95);
    chip.tick_m2(199);

    let good = chip.snapshot();
    let original_digest = chip.digest();
    assert_eq!(good.validate(), Ok(()));

    let mut bad_cases = [good; 19];
    bad_cases[0].variant = 5; // Unknown variant tag.
    bad_cases[1] = AySnapshot::cold(AyVariant::Ay38910); // Valid snapshot, wrong variant for restore.
    bad_cases[2].regs[1] = 0x10; // High tone register width violation.
    bad_cases[3].regs[6] = 0x20; // Noise period width violation.
    bad_cases[4].regs[7] = 0x40; // 5B GPIO direction bit violation.
    bad_cases[5].regs[8] = 0x20; // Volume register width violation.
    bad_cases[6].regs[13] = 0x10; // Envelope shape width violation.
    bad_cases[7].regs[14] = 0x01; // 5B absent GPIO A register.
    bad_cases[8].regs[15] = 0x01; // 5B absent GPIO B register.
    bad_cases[9].clock_div_phase = 2; // Out-of-range divide-by-2 phase.
    bad_cases[10].prescaler = 16; // Out-of-range prescaler residue.
    bad_cases[11].tone_elapsed[0] = 4_095; // Reaches architectural max period.
    bad_cases[12].tone_bits = 0x08; // Bit 3 unused.
    bad_cases[13].noise_elapsed = 31; // Reaches architectural max period.
    bad_cases[14].lfsr = 0; // Zero LFSR forbidden.
    bad_cases[15].lfsr = 0x2_0000; // Exceeds 17 bits.
    bad_cases[16].env_elapsed = 65_535; // Reaches 5B max envelope target.
    bad_cases[17].env_level = 32; // Exceeds 32-step range.
    bad_cases[18].held[0] ^= 1; // Held output inconsistent with registers/gates.

    for (idx, bad) in bad_cases.iter().enumerate() {
        if idx != 1 {
            assert_eq!(
                bad.validate(),
                Err(StateError::InvalidScalar),
                "bad case {idx} should fail validate"
            );
        }
        assert_eq!(
            chip.restore(bad),
            Err(StateError::InvalidScalar),
            "bad case {idx} should fail restore"
        );
        // Atomic guarantee: live chip state and digest are completely untouched.
        assert_eq!(chip.snapshot(), good, "case {idx} mutated chip");
        assert_eq!(chip.digest(), original_digest, "case {idx} changed digest");
    }

    // Check standalone-only validation bounds: clock_div_phase, env_level, envelope hold/dir.
    let mut ay_bad_div = AySnapshot::cold(AyVariant::Ay38910);
    ay_bad_div.clock_div_phase = 1;
    assert_eq!(ay_bad_div.validate(), Err(StateError::InvalidScalar));

    let mut ay_bad_env_lvl = AySnapshot::cold(AyVariant::Ay38910);
    ay_bad_env_lvl.regs[13] = 0x0c;
    ay_bad_env_lvl.env_holding = false;
    ay_bad_env_lvl.env_rising = true;
    ay_bad_env_lvl.env_level = 16;
    assert_eq!(ay_bad_env_lvl.validate(), Err(StateError::InvalidScalar));

    let mut ay_bad_hold = AySnapshot::cold(AyVariant::Ay38910);
    ay_bad_hold.regs[13] = 0x08; // Repeating sawtooth cannot hold.
    ay_bad_hold.env_holding = true;
    assert_eq!(ay_bad_hold.validate(), Err(StateError::InvalidScalar));

    let mut ay_bad_env_dir = AySnapshot::cold(AyVariant::Ay38910);
    ay_bad_env_dir.regs[13] = 0x08; // Non-alternating decay must have env_rising == false.
    ay_bad_env_dir.env_holding = false;
    ay_bad_env_dir.env_rising = true;
    assert_eq!(ay_bad_env_dir.validate(), Err(StateError::InvalidScalar));

    let mut ay_bad_held_level = AySnapshot::cold(AyVariant::Ay38910);
    ay_bad_held_level.regs[13] = 0x0b; // Single decay then hold max (15), not 0.
    ay_bad_held_level.env_holding = true;
    ay_bad_held_level.env_rising = false;
    ay_bad_held_level.env_level = 0;
    assert_eq!(ay_bad_held_level.validate(), Err(StateError::InvalidScalar));
}

#[test]
fn pod_wire_round_trip_and_split_restore_equivalence() {
    for variant in ALL_VARIANTS {
        let mut continuous = AyChip::cold(variant);
        let mut split = AyChip::cold(variant);

        let setup = [
            (0x00u8, 7u8),
            (0x01, 0),
            (0x02, 13),
            (0x03, 0),
            (0x04, 19),
            (0x05, 0),
            (0x06, 4),
            (0x07, 0x0a),
            (0x08, 0x10),
            (0x09, 0x0c),
            (0x0a, 0x10),
            (0x0b, 3),
            (0x0c, 0),
            (0x0d, 0x0a),
        ];
        for &(reg, val) in &setup {
            continuous.write_register(reg, val);
            split.write_register(reg, val);
        }
        // Latch an invalid upper-nibble selector to verify it survives snapshot round-trip.
        continuous.write_select(0xc3);
        split.write_select(0xc3);

        // Run first half to an odd cycle count (hits mid-div2 and mid-prescaler phases),
        // comparing single-cycle stepping against one bulk `tick_clock` call.
        let first_half = 313u64;
        let bulk_out = continuous.tick_clock(first_half);
        let mut single_out = split.output();
        for _ in 0..first_half {
            single_out = split.tick_clock(1);
        }
        assert_eq!(bulk_out, single_out);
        assert_eq!(continuous.digest(), split.digest());

        // Shorten channel C period right at the cut to verify elapsed > period round-trips cleanly.
        continuous.write_register(0x04, 2);
        split.write_register(0x04, 2);
        continuous.write_select(0xb7);
        split.write_select(0xb7);

        let snap = split.snapshot();
        assert_eq!(snap.validate(), Ok(()));

        // Raw Pod wire round-trip.
        let mut wire = [0u8; AySnapshot::WIRE_LEN];
        snap.put(&mut SliceWriter(&mut wire));
        let mut decoded = AySnapshot::cold(variant);
        let mut reader = wire.as_slice();
        assert_eq!(decoded.get(&mut reader), Ok(()));
        assert!(reader.is_empty());
        assert_eq!(decoded, snap);

        // File Pod wire round-trip.
        let mut file_wire = [0u8; AySnapshot::FILE_LEN];
        snap.put_file(&mut SliceWriter(&mut file_wire));
        let mut file_decoded = AySnapshot::cold(variant);
        let mut file_reader = file_wire.as_slice();
        assert_eq!(file_decoded.get_file(&mut file_reader), Ok(()));
        assert!(file_reader.is_empty());
        assert_eq!(file_decoded, snap);

        // Restore into a fresh chip and verify identical output stream and final digest.
        let mut restored = AyChip::cold(variant);
        assert_eq!(restored.restore(&decoded), Ok(()));
        assert_eq!(restored.digest(), continuous.digest());
        assert_eq!(AyChip::from_snapshot(&file_decoded), Ok(restored));

        for _ in 0..521 {
            let out_cont = continuous.tick_clock(1);
            let out_rest = restored.tick_clock(1);
            assert_eq!(out_cont, out_rest);
        }
        assert_eq!(continuous.snapshot(), restored.snapshot());
        assert_eq!(continuous.digest(), restored.digest());
    }
}

#[test]
fn ay38914_level_register_selects_fixed_level_or_shifted_envelope() {
    let level = |register, envelope| channel_dac(AyVariant::Ay38914, register, envelope, true);
    assert_eq!(level(0x0f, 3), AY_DAC_TABLE[15]);
    assert_eq!(level(0x3f, 12), AY_DAC_TABLE[12]);
    assert_eq!(level(0x2f, 12), AY_DAC_TABLE[6]);
    assert_eq!(level(0x1f, 12), AY_DAC_TABLE[3]);
    assert_eq!(channel_dac(AyVariant::Ay38914, 0x3f, 12, false), 0);
}

#[test]
fn ay38914_keeps_six_level_bits_and_its_own_tag() {
    let mut chip = AyChip::cold(AyVariant::Ay38914);
    chip.write_register(8, 0xff);
    assert_eq!(chip.read_data(), Some(0x3f));
    let snapshot = chip.snapshot();
    assert_eq!(snapshot.variant, super::VARIANT_AY38914);
    assert_eq!(AyChip::from_snapshot(&snapshot), Ok(chip));
    assert_eq!(
        snapshot.validate_for(AyVariant::Ay38910),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn ay38914_tone_period_zero_counts_4096() {
    let mut chip = AyChip::cold(AyVariant::Ay38914);
    chip.tick_clock(4096 * 8 - 1);
    assert_eq!(chip.tone_bits(), 0);
    assert_eq!(chip.snapshot().validate(), Ok(()));
    chip.tick_clock(1);
    assert_eq!(chip.tone_bits(), 0b111);
    let mut other = AyChip::cold(AyVariant::Ay38910);
    other.tick_clock(8);
    assert_eq!(other.tone_bits(), 0b111);
}

#[test]
fn input_ports_read_the_pins_and_output_ports_the_register() {
    let mut chip = AyChip::cold(AyVariant::Ay38914);
    chip.write_register(14, 0x11);
    chip.write_register(15, 0x22);
    chip.write_register(7, 0x80);
    chip.write_select(14);
    assert_eq!(chip.read_data_with_ports(0xa5, 0x5a), Some(0xa5));
    assert_eq!(chip.read_data_with_ports(0xa4, 0x5a), Some(0xa4));
    chip.write_select(15);
    assert_eq!(chip.read_data_with_ports(0xa5, 0x5a), Some(0x22));
    chip.write_select(7);
    assert_eq!(chip.read_data_with_ports(0xa5, 0x5a), Some(0x80));
    let mut mapper = AyChip::cold(AyVariant::Sunsoft5b);
    mapper.write_select(14);
    assert_eq!(mapper.read_data_with_ports(0xa5, 0x5a), None);
}

#[test]
fn inspection_getters_report_effective_periods_and_envelope_direction() {
    let mut intv = AyChip::cold(AyVariant::Ay38914);
    assert_eq!(intv.effective_tone_period(0), Some(4096));
    assert_eq!(intv.effective_tone_period(3), None);
    assert_eq!(intv.effective_noise_period(), 1);
    assert_eq!(intv.envelope_period(), 0);
    assert!(!intv.env_rising());

    intv.write_register(0, 0x34);
    intv.write_register(1, 0x12);
    intv.write_register(6, 0x0f);
    intv.write_register(11, 0x78);
    intv.write_register(12, 0x56);
    intv.write_register(13, 0x04);
    assert_eq!(intv.effective_tone_period(0), Some(0x0234));
    assert_eq!(intv.effective_noise_period(), 0x0f);
    assert_eq!(intv.envelope_period(), 0x5678);
    assert!(intv.env_rising());

    let plain = AyChip::cold(AyVariant::Ay38910);
    assert_eq!(plain.effective_tone_period(0), Some(1));
}
