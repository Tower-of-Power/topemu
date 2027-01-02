// SPDX-License-Identifier: MPL-2.0
#![cfg(test)]

#[path = "numeric_vectors.rs"]
mod numeric_vectors;

extern crate std;

use crate::{Config, CsmTrigger, EnvelopeStage, Opn2, Opn2State, SLOT_TICKS, SlotOffsets};
use std::vec::Vec;
use top_state::{Pod, Put, StateError, Stateful};

fn slots(chip: &mut Opn2, count: u32) {
    chip.advance(u64::from(SLOT_TICKS) * u64::from(count), |_| ());
}

fn write(chip: &mut Opn2, bank: u8, address: u8, data: u8) {
    chip.write(bank * 2, address);
    slots(chip, 1);
    chip.write(bank * 2 + 1, data);
    slots(chip, 24);
}

#[test]
fn slot_clock_and_reset_are_split_invariant() {
    let mut whole = Opn2::new(Config::YM2612);
    let mut split = Opn2::new(Config::YM2612);
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    whole.advance(24 * u64::from(SLOT_TICKS), |pins| expected.push(pins));
    for _ in 0..24 {
        split.advance(u64::from(SLOT_TICKS - 1), |_| {
            panic!("premature pin sample")
        });
        split.advance(1, |pins| actual.push(pins));
    }
    assert_eq!(expected, actual);
    assert_eq!(whole.state(), split.state());
    assert_eq!(whole.state.slot, 0);
    whole.reset();
    assert_eq!(*whole.state(), Opn2State::RESET);
}

#[test]
fn register_rotation_bank_and_pitch_latches() {
    let mut chip = Opn2::new(Config::YM3438);
    for bank in 0_u8..2 {
        for row in [0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90] {
            for offset in 0..16 {
                write(&mut chip, bank, row + offset, 0xff);
            }
        }
    }
    for op in chip.state.operators {
        assert_eq!(
            [
                op.dt_mul, op.tl, op.ks_ar, op.am_dr, op.sr, op.sl_rr, op.ssg
            ],
            [0x7f, 0x7f, 0xdf, 0x9f, 0x1f, 0xff, 0xf]
        );
    }
    let before = chip.state.operators;
    for hole in [3, 7, 11, 15] {
        write(&mut chip, 1, 0x30 + hole, 0);
    }
    assert!(
        before
            .iter()
            .zip(chip.state.operators)
            .all(|(a, b)| a.dt_mul == b.dt_mul)
    );
    write(&mut chip, 1, 0xa6, 0xff);
    assert_eq!(chip.state.channels[5].pitch, 0);
    write(&mut chip, 0, 0xa0, 0x56);
    assert_eq!(chip.state.channels[0].pitch, 0x3f56);
    write(&mut chip, 1, 0xae, 0x22);
    write(&mut chip, 0, 0xa8, 0xf1);
    assert_eq!(chip.state.channels[0].special_pitch, 0x22f1);

    chip.reset();
    chip.write(0, 0x40);
    slots(&mut chip, 1);
    chip.write(3, 0x7f);
    slots(&mut chip, 11);
    assert_eq!(chip.state.operators[0].tl, 0);
    slots(&mut chip, 1);
    assert_eq!(chip.state.operators[0].tl, 0x7f);
    assert_eq!(chip.state.operators[3].tl, 0);
}

#[test]
fn busy_wrap_and_open_status() {
    for config in [Config::YM2612, Config::YM3438] {
        let mut chip = Opn2::new(config);
        chip.write(0, 0);
        slots(&mut chip, 1);
        assert_eq!(chip.read(0), 0);
        chip.write(1, 0);
        slots(&mut chip, 1);
        assert_eq!(chip.read(0), 0);
        slots(&mut chip, 31);
        assert_eq!(chip.read(0), 0x80);
        chip.write(3, 0);
        slots(&mut chip, 33);
        assert_eq!(chip.read(0), 0x80);
        slots(&mut chip, 1);
        for port in 1..=3 {
            assert_eq!(
                chip.read(port),
                if config.all_status_ports { 0 } else { 0x80 }
            );
        }
        assert_eq!(chip.read(0), 0);
    }
}

#[test]
fn timer_reload_flag_clear_and_discrete_csm() {
    for config in [
        Config::YM2612,
        Config {
            csm_trigger: CsmTrigger::LoadAndOverflow,
            ..Config::YM2612
        },
        Config::YM3438,
    ] {
        let mut chip = Opn2::new(config);
        write(&mut chip, 0, 0x24, 0xff);
        write(&mut chip, 0, 0x25, 3);
        // Address at slot 0, data at slot 1, timer sample at slot 2.
        slots(&mut chip, 22);
        chip.write(0, 0x27);
        slots(&mut chip, 1);
        chip.write(1, 0x85);
        slots(&mut chip, 2);
        assert!(chip.state.timer_a.reload);
        assert_eq!(
            chip.state.csm_pulse,
            config.csm_trigger == CsmTrigger::LoadAndOverflow
        );
        assert!(!chip.irq());
        slots(&mut chip, 1);
        assert_eq!(chip.state.timer_a.count, 1023);
        slots(&mut chip, 22);
        assert_eq!(chip.state.timer_a.count, 0);
        assert!(!chip.irq());
        slots(&mut chip, 1);
        assert_eq!(chip.read(0) & 3, 1);
        assert!(chip.state.csm_pulse);
        write(&mut chip, 0, 0x27, 0x10);
        assert!(!chip.irq());
    }

    let mut chip = Opn2::new(Config::YM3438);
    write(&mut chip, 0, 0x26, 0xff);
    write(&mut chip, 0, 0x27, 0x0a);
    let mut carries = Vec::new();
    for i in 0..(3 * 16 * 24) {
        slots(&mut chip, 1);
        if chip.state.timer_b.carry {
            carries.push(i);
        }
    }
    assert!(carries.len() >= 2);
    assert!(carries.windows(2).all(|pair| pair[1] - pair[0] == 16 * 24));
    assert_eq!(chip.read(0) & 3, 2);
}

#[test]
fn pitch_and_lfo_ranges() {
    numeric_vectors::check_pitch(|pitch, dt_mul| {
        let mut chip = Opn2::new(Config::YM3438);
        chip.state.latched_pitch = pitch;
        chip.state.operators[0].dt_mul = dt_mul;
        slots(&mut chip, 1);
        (
            crate::synthesis::key_code(pitch),
            chip.state.operators[0].increment,
        )
    });
    numeric_vectors::check_pitch_modulation(|pitch, pm, pms, dt_mul| {
        let mut chip = Opn2::new(Config::YM3438);
        chip.state.latched_pitch = pitch;
        chip.state.q = pm << 2;
        chip.state.channels[0].pms = pms;
        chip.state.operators[0].dt_mul = dt_mul;
        slots(&mut chip, 1);
        chip.state.operators[0].increment
    });
    numeric_vectors::check_operator(|phase, modulation, attenuation| {
        let mut chip = Opn2::new(Config::YM3438);
        chip.state.operators[0].phase = phase;
        chip.state.operators[0].modulation = modulation;
        chip.state.operators[0].attenuation = attenuation;
        chip.operator_output::<false>(0);
        chip.state.operators[0].result
    });
    for (speed, period) in [108_u32, 77, 71, 67, 62, 44, 8, 5].into_iter().enumerate() {
        let mut chip = Opn2::new(Config::YM3438);
        chip.state.lfo_reg = 8 | u8::try_from(speed).unwrap();
        slots(&mut chip, 24 * period);
        assert_eq!(chip.state.q, 0);
        slots(&mut chip, 1);
        assert_eq!((chip.state.q, chip.state.am), (1, 126));
        slots(&mut chip, 24);
        assert_eq!(chip.state.am, 124);
    }
}

#[test]
fn envelope_keys_instant_threshold_and_ssg_boundary() {
    let mut chip = Opn2::new(Config::YM3438);
    write(&mut chip, 0, 0x50, 31);
    write(&mut chip, 0, 0x28, 0x10);
    slots(&mut chip, 96);
    assert_eq!(chip.state.operators[0].level, 0);
    assert_eq!(chip.state.operators[0].stage, EnvelopeStage::Sustain);
    write(&mut chip, 0, 0x28, 0x10);
    assert_eq!(chip.state.operators[0].stage, EnvelopeStage::Sustain);
    write(&mut chip, 0, 0x28, 0);
    slots(&mut chip, 48);
    assert_eq!(chip.state.operators[0].stage, EnvelopeStage::Release);

    for shape in 8..16 {
        let mut chip = Opn2::new(Config::YM3438);
        let op = &mut chip.state.operators[0];
        op.ssg = shape;
        op.level = 516;
        op.key = true;
        op.manual = true;
        op.stage = EnvelopeStage::Sustain;
        slots(&mut chip, 1);
        let op = chip.state.operators[0];
        assert_eq!(op.ssg_hold, matches!(shape, 0xb | 0xd));
        assert_eq!(op.ssg_repeat, shape & 1 == 0);
        assert_eq!(op.ssg_restart, matches!(shape, 8 | 12));
        assert_eq!(op.ssg_direction, shape & 2 != 0);
        assert_eq!(op.ssg_invert, matches!(shape, 0xa..=0xd));
    }
}

#[test]
fn carrier_additions_clip_before_the_next_carrier() {
    let mut chip = Opn2::new(Config::YM3438);
    chip.state.channels[0].algorithm = 7;
    for (i, result) in [8191, 8191, -8192, -8192].into_iter().enumerate() {
        chip.state.operators[6 * i].result = result;
        chip.accumulate(6 * i);
    }
    assert_eq!(chip.state.channels[0].accumulator, -256);
    // O1 publishes the previous accumulation before starting a new one.
    chip.accumulate(0);
    assert_eq!(chip.state.channels[0].published, -256);
    assert_eq!(chip.state.channels[0].accumulator, 255);
}

#[test]
fn all_nine_bit_pcm_codes_follow_pin_duty_and_pan() {
    for config in [Config::YM2612, Config::YM3438] {
        let mut chip = Opn2::new(config);
        chip.state.dac_enabled = true;
        chip.state.channels[5].pan = 1;
        for code in -256_i16..=255 {
            chip.state.dac = u16::from_le_bytes(code.to_le_bytes()) & 511;
            for slot in 4..8 {
                let out = chip.output_pins(slot);
                if config.variant == crate::Variant::Ym2612 {
                    let pedestal = if code < 0 { -3 } else { 3 };
                    let driven = (code + i16::from(code >= 0)) * 3;
                    assert_eq!(out, [if slot == 7 { driven } else { pedestal }, pedestal]);
                } else {
                    assert_eq!(out, [if slot == 4 { 0 } else { code }, 0]);
                }
            }
        }
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn random_port_strobes_survive_canonical_save_and_restore() {
    for config in [Config::YM2612, Config::YM3438] {
        let mut seed = 0xc014_857e_u32;
        let mut original = Opn2::new(config);
        let mut restored = Opn2::new(config);
        for step in 0..30_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [port, value, delta, action] = seed.to_le_bytes();
            if action & 7 < 5 {
                original.write(port, value);
                restored.write(port, value);
            } else if action & 7 == 5 {
                assert_eq!(original.read(port), restored.read(port));
            } else if action & 7 == 6 {
                original.set_test_input(value & 1 != 0);
                restored.set_test_input(value & 1 != 0);
            } else if action == 255 {
                original.reset();
                restored.reset();
            }

            let elapsed = u64::from(delta);
            let mut expected = Vec::new();
            let mut actual = Vec::new();
            original.advance(elapsed, |pins| expected.push(pins));
            restored.advance(elapsed / 2, |pins| actual.push(pins));
            restored.advance(elapsed - elapsed / 2, |pins| actual.push(pins));
            assert_eq!(expected, actual);
            assert_eq!(original.state(), restored.state());
            if step % 7 == 0 {
                let mut checkpoint = Opn2State::RESET;
                original.save_scalars(&mut checkpoint);
                let mut wire = Bytes(Vec::new());
                checkpoint.put(&mut wire);
                assert_eq!(wire.0.len(), Opn2State::WIRE_LEN);
                let mut decoded = Opn2State::RESET;
                decoded.get(&mut &wire.0[..]).unwrap();
                Opn2::validate(&decoded, &config).unwrap();
                let mut next = Opn2::new(config);
                next.load_scalars(&decoded);
                restored = next;
            }
        }
    }
}

#[test]
fn malformed_state_is_rejected() {
    let mut state = Opn2State::RESET;
    state.channels[1].ams = 0xff;
    assert_eq!(
        Opn2::validate(&state, &Config::YM3438),
        Err(StateError::InvalidScalar)
    );
    let mut wire = Bytes(Vec::new());
    Opn2State::RESET.put(&mut wire);
    wire.0[0] = 24;
    assert_eq!(state.get(&mut &wire.0[..]), Err(StateError::InvalidScalar));
}

#[test]
fn diagnostic_bytes_select_operator_and_channel_words() {
    let mut chip = Opn2::new(Config::YM3438);
    chip.state.slot = 7;
    chip.state.operators[1].result = -2;
    chip.state.phase_serial = 1;
    chip.state.eg_serial = 1;
    chip.state.test21 = 0x41;
    assert_eq!(chip.read(2), 0xff);
    chip.state.test21 = 0xc1;
    assert_eq!(chip.read(3), 0xfe);

    chip.state.test2c = 0x10;
    chip.state.diagnostic_channel = -128;
    chip.state.test21 = 0x40;
    assert_eq!(chip.read(0), 0x81);
    chip.state.test21 = 0xc0;
    assert_eq!(chip.read(0), 0x80);

    chip.state.slot = 2;
    chip.state.operators[21].phase = 0b101;
    chip.state.operators[0].attenuation = 0b110;
    chip.advance_envelope_clock(2);
    assert_eq!(
        (chip.state.phase_serial, chip.state.eg_serial),
        (0b101, 0b110)
    );
    chip.advance_envelope_clock(3);
    assert_eq!(
        (chip.state.phase_serial, chip.state.eg_serial),
        (0b10, 0b11)
    );
}

#[test]
fn test_pin_is_high_only_between_slots_22_and_23() {
    for config in [Config::YM2612, Config::YM3438] {
        let mut chip = Opn2::new(config);
        write(&mut chip, 0, 0x2c, 0x80);
        for _ in 0..48 {
            assert_eq!(chip.test_output(), chip.state.slot == 23);
            slots(&mut chip, 1);
        }
        write(&mut chip, 0, 0x2c, 0);
        for _ in 0..24 {
            assert!(!chip.test_output());
            slots(&mut chip, 1);
        }
    }
}

#[test]
fn dac_test_refreshes_pan_each_cell_and_holds_the_fm_sample() {
    for (config, driven, muted) in [(Config::YM2612, 765, 3), (Config::YM3438, 254, 0)] {
        let mut chip = Opn2::new(config);
        chip.state.dac = 254;
        chip.state.held = 123;
        chip.state.channels[1].published = 45;
        chip.state.test2c = 0x20;
        chip.state.channels[1].pan = 1;
        assert_eq!(chip.output_pins(0), [driven, muted]);
        chip.state.channels[1].pan = 2;
        for slot in 1..4 {
            assert_eq!(chip.output_pins(slot), [driven, muted]);
        }
        for slot in 4..24 {
            assert_eq!(chip.output_pins(slot), [driven, driven]);
        }
        assert_eq!(chip.output_pins(0), [muted, driven]);
        assert_eq!(chip.state.held, 123);
    }
}

#[test]
fn adsr_uses_ssg_enable_from_the_earlier_operator_visit() {
    for (old, new, expected_step, expected_off_level) in [(0, 8, 1, 601), (8, 0, 4, 1023)] {
        let mut chip = Opn2::new(Config::YM3438);
        chip.state.operators[0].ssg = old;
        chip.update_ssg(0);
        chip.state.operators[0].ssg = new;
        chip.state.eg.exponent = 1;
        let op = &mut chip.state.operators[0];
        op.stage = EnvelopeStage::Release;
        op.level = 100;
        chip.update_envelope::<true>(0);
        assert_eq!(chip.state.operators[0].level, 100 + expected_step);
        chip.state.operators[0].level = 600;
        chip.update_envelope::<true>(0);
        assert_eq!(chip.state.operators[0].level, expected_off_level);
        chip.state.operators[0].level = 100;
        chip.update_ssg(0);
        chip.update_envelope::<true>(0);
        assert_eq!(chip.state.operators[0].level, 105 - expected_step);
    }
}

#[test]
fn slot_paths_match_reference_through_writes_and_retention_expiry() {
    for cfg in [Config::YM2612, Config::YM3438] {
        let mut fast = Opn2::new(cfg);
        let mut reference = Opn2::new(cfg);
        // A restored busy latch can be the sole reason to sample the host.
        for chip in [&mut fast, &mut reference] {
            chip.state.host.busy_latch = true;
            chip.state.operators[0].level = 0;
        }
        let mut seed = 43_u32;
        for slot in 0..8192 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if slot == 65 {
                fast.write(0, 0x28);
                reference.write(0, 0x28);
            }
            if slot > 70 && slot % 113 < 2 {
                let port = (seed.to_le_bytes()[2] & 2) | u8::from(slot % 113 == 1);
                for chip in [&mut fast, &mut reference] {
                    chip.write(port, seed.to_be_bytes()[0]);
                }
            }
            if slot % 97 == 0 {
                assert_eq!(fast.read(0), reference.read(0));
                // Restore immediately before the retained status expires.
                fast.state.host.retention = 2;
                reference.state.host.retention = 2;
            }
            let retention = fast.state.host.retention.saturating_sub(1);
            assert_eq!(fast.clock_slot(), reference.slot_pipeline::<24, false>());
            assert_eq!(fast.state.host.retention, retention);
            assert_eq!(fast.state(), reference.state(), "slot {slot}");
            assert_eq!(fast.read(3), reference.read(3));
        }
        let hits = fast.path_counts();
        assert!(hits.iter().all(|&count| count > 0), "{hits:?}");
    }
}

#[test]
fn silent_paths_match_at_attenuation_and_test_boundaries() {
    let mut chip = Opn2::new(Config::YM2612);
    for angle in 0..1024 {
        for attenuation in [830, 831, 832, 833, 1023] {
            for test in [0, 16] {
                chip.state.test21 = test;
                chip.state.operators[0].phase = angle << 10;
                chip.state.operators[0].attenuation = attenuation;
                chip.operator_output::<false>(0);
                let reference = chip.state.operators[0].result;
                chip.operator_output::<true>(0);
                assert_eq!(chip.state.operators[0].result, reference);
            }
        }
    }
}

fn lockstep(fast: &mut Opn2, reference: &mut Opn2, count: u32) {
    for _ in 0..count {
        assert_eq!(fast.clock_slot(), reference.slot_pipeline::<24, false>());
        assert_eq!(fast.state(), reference.state());
    }
}

#[test]
fn lone_data_strobes_match_reference_after_any_address_gap() {
    for cfg in [Config::YM2612, Config::YM3438] {
        let mut fast = Opn2::new(cfg);
        let mut reference = Opn2::new(cfg);
        let mut lone = 0;
        for gap in 0..8 {
            for (bank, address, data) in [
                (0, 0x28, 0xf1),
                (0, 0x2b, 0x80),
                (0, 0x22, 0x0b),
                (1, 0xb5, 0xc7),
                (0, 0x46, 0x11),
                (0, 0x28, 0x01),
            ] {
                // Let busy and both strobe latches fall first.
                lockstep(&mut fast, &mut reference, 40);
                for chip in [&mut fast, &mut reference] {
                    chip.write(bank * 2, address);
                }
                lockstep(&mut fast, &mut reference, gap);
                let h = &fast.state.host;
                if !(h.pending || h.address_strobe || h.address_high || h.busy || h.busy_latch) {
                    // The data strobe will be the only host activity.
                    lone += 1;
                }
                for chip in [&mut fast, &mut reference] {
                    chip.write(bank * 2 + 1, data);
                }
                lockstep(&mut fast, &mut reference, 40);
            }
        }
        assert_eq!(lone, 36);
        assert_eq!(fast.read(0), reference.read(0));
    }
}

#[test]
fn phase_increment_memo_misses_on_each_input_bit() {
    let mut fast = Opn2::new(Config::YM2612);
    let mut reference = Opn2::new(Config::YM2612);
    for chip in [&mut fast, &mut reference] {
        chip.state.latched_pitch = 0x2fff;
        chip.state.channels.iter_mut().for_each(|ch| ch.pms = 7);
    }
    let mut seed = 0x2545_f491_u32;
    for step in 0..48_000_u32 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, kind, bit, _] = seed.to_le_bytes();
        // Revisit one operator eight times, flipping at most one input bit each time.
        let slot = usize::try_from(step / 8 % 24).unwrap();
        for chip in [&mut fast, &mut reference] {
            let s = &mut chip.state;
            match kind % 5 {
                0 => s.latched_pitch ^= 1 << (bit % 14),
                1 => s.pm ^= 1 << (bit % 5),
                2 => s.channels[slot % 6].pms ^= 1 << (bit % 3),
                3 => s.operators[slot].dt_mul ^= 1 << (bit % 7),
                _ => (),
            }
        }
        fast.advance_phase::<true>(slot);
        reference.advance_phase::<false>(slot);
        assert_eq!(fast.state(), reference.state(), "step {step}");
    }
    let hits = fast.path_counts();
    assert!(hits[2] > 0 && hits[3] > 0, "{hits:?}");
}

#[test]
fn released_envelope_path_matches_reference_over_latch_grid() {
    let mut chip = Opn2::new(Config::YM2612);
    let mut released = 0;
    for stage in [
        EnvelopeStage::Attack,
        EnvelopeStage::Decay,
        EnvelopeStage::Sustain,
        EnvelopeStage::Release,
    ] {
        for level in [0, 511, 512, 1007, 1008, 1015, 1022, 1023] {
            for flags in 0_u8..0x80 {
                for (exponent, instant) in [(0, false), (3, false), (0, true)] {
                    let op = &mut chip.state.operators[0];
                    op.stage = stage;
                    op.level = level;
                    op.sampled_key = flags & 0x01 != 0;
                    op.key = flags & 0x02 != 0;
                    op.csm = flags & 0x04 != 0;
                    op.ssg_enabled = flags & 0x08 != 0;
                    op.ssg_invert = flags & 0x10 != 0;
                    op.ssg_hold = flags & 0x20 != 0;
                    op.ssg_repeat = flags & 0x40 != 0;
                    op.ssg_restart = flags & 0x48 == 0x48;
                    op.phase_reset = flags & 0x01 == 0;
                    chip.state.eg.exponent = exponent;
                    chip.state.eg.instant = instant;
                    chip.state.eg.tl = [0x15, 0x2a];
                    let shortcut = stage == EnvelopeStage::Release
                        && level == 1023
                        && !op.sampled_key
                        && !op.key;
                    let before = chip.state;
                    chip.update_envelope::<false>(0);
                    let expected = chip.state;
                    chip.state = before;
                    chip.update_envelope::<true>(0);
                    assert_eq!(chip.state, expected, "{stage:?} {level} {flags:#x}");
                    released += u32::from(shortcut);
                }
            }
        }
    }
    assert_eq!(released, 96);
}

#[test]
fn slot_offsets_match_stage_positions_at_wraps() {
    // At slots 0 and 23 the five stages straddle the frame boundary.
    for (slot, expected) in [(0, [18, 19, 22, 23, 1]), (23, [17, 18, 21, 22, 0])] {
        let offsets = SlotOffsets::new(slot);
        assert_eq!(
            [
                offsets.accumulate,
                offsets.operator,
                offsets.envelope,
                offsets.attenuation,
                offsets.pitch
            ],
            expected
        );
    }
}

#[test]
fn timer_stage_matches_reference_at_every_slot() {
    for cfg in [Config::YM2612, Config::YM3438] {
        let mut fast = Opn2::new(cfg);
        let mut reference = Opn2::new(cfg);
        // Exercise each reason to clock outside slots 1 and 2 in isolation,
        // then test their interactions with a simultaneous load or clear.
        // Clear flags too, so a guard that read a flag instead of its carry
        // would skip a pending carry. Flags stay clear while their enable is
        // off, and a fast-test increment can leave a carry at any slot.
        let controls = [0x00, 0x0c, 0x8f].into_iter();
        let cases: Vec<(u8, bool)> = controls.flat_map(|c| [(c, false), (c, true)]).collect();
        for slot in 0..24 {
            for events in 0_u8..128 {
                for &(control, flag) in &cases {
                    let mut state = Opn2State::RESET;
                    state.slot = slot;
                    state.timer_control = control | ((events & 0x60) >> 1);
                    state.test21 = (events & 0x10) >> 2;
                    state.b_divider = 15;
                    state.csm_pulse = true;
                    state.timer_a.count = 1023;
                    state.timer_b.count = 255;
                    state.timer_a.preload = 1001;
                    state.timer_b.preload = 239;
                    state.timer_a.flag = flag;
                    state.timer_b.flag = flag;
                    state.timer_a.carry = events & 1 != 0;
                    state.timer_a.reload = events & 2 != 0;
                    state.timer_b.carry = events & 4 != 0;
                    state.timer_b.reload = events & 8 != 0;
                    fast.load_scalars(&state);
                    reference.load_scalars(&state);
                    lockstep(&mut fast, &mut reference, 4);
                }
            }
        }
        let hits = fast.path_counts();
        assert!(hits[8] > 0 && hits[9] > 0, "{hits:?}");
    }
}

#[test]
fn lone_data_rearms_retired_writes_and_restores_pending_payloads() {
    let mut fast = Opn2::new(Config::YM3438);
    let mut reference = Opn2::new(Config::YM3438);
    lockstep(&mut fast, &mut reference, 1);
    assert_eq!(fast.path_counts()[0], 1, "reset host must be idle");
    assert_eq!(fast.path_counts()[1], 0);
    for slot in 0..24 {
        for (port, address) in [(0, 0x46), (2, 0xbe), (2, 0xa6), (0, 0xaa), (2, 0x4d)] {
            let mut start = Opn2State::RESET;
            start.slot = slot;
            fast.load_scalars(&start);
            reference.load_scalars(&start);
            for chip in [&mut fast, &mut reference] {
                chip.write(port, address);
            }
            lockstep(&mut fast, &mut reference, 3);

            // The first data write is alone after an address gap. The next
            // data write is alone even though the old hardware latch is pending.
            for payload in [0x3e, 0x15] {
                let h = &fast.state.host;
                assert!(!(h.address_high || h.data_high || h.busy || h.busy_latch));
                for chip in [&mut fast, &mut reference] {
                    // A mismatched data bank still uses the selected FM bank.
                    chip.write((port ^ 2) + 1, payload);
                }
                lockstep(&mut fast, &mut reference, 1);
                assert!(!fast.write_retired);
                let mut pending = Opn2State::RESET;
                fast.save_scalars(&mut pending);
                lockstep(&mut fast, &mut reference, 40);
                assert!(fast.write_retired);
                fast.load_scalars(&pending);
                reference.load_scalars(&pending);
                lockstep(&mut fast, &mut reference, 40);
                assert!(fast.write_retired);
            }
        }
    }
    let hits = fast.path_counts();
    assert!(hits[10..].iter().all(|&count| count > 0), "{hits:?}");
}

#[test]
fn replacement_strobes_follow_the_old_write_opportunity() {
    for slot in 0..24 {
        let mut fast = Opn2::new(Config::YM3438);
        let mut reference = Opn2::new(Config::YM3438);
        fast.state.slot = slot;
        reference.state.slot = slot;
        for chip in [&mut fast, &mut reference] {
            chip.write(0, 0x4c);
        }
        lockstep(&mut fast, &mut reference, 2);
        for chip in [&mut fast, &mut reference] {
            chip.write(1, 0x48);
        }
        lockstep(&mut fast, &mut reference, 2);
        for chip in [&mut fast, &mut reference] {
            chip.write(1, 0x51);
        }
        lockstep(&mut fast, &mut reference, 2);
        let deposited = if (slot + 5) % 12 == 6 {
            0x51
        } else if matches!((slot + 3) % 12, 5 | 6) {
            0x48
        } else {
            0
        };
        assert_eq!(fast.state.operators[18].tl, deposited);
        for chip in [&mut fast, &mut reference] {
            chip.write(2, 0xac);
            chip.write(3, 0xad); // Both strobes sample this shared input word.
        }
        lockstep(&mut fast, &mut reference, 40);
        assert_eq!(fast.state.special_high, 0x2d);
        let expected = if (slot + 6) % 12 == 6 {
            0x51
        } else {
            deposited
        };
        assert_eq!(fast.state.operators[18].tl, expected);
    }
}

#[test]
fn reference_path_ignores_the_retired_write_shortcut() {
    // The reference must deposit a pending write even when the shortcut bit
    // claims it already landed. Otherwise lockstep would compare the shortcut
    // with itself.
    let mut chip = Opn2::new(Config::YM3438);
    chip.write(0, 0x40);
    for _ in 0..2 {
        chip.slot_pipeline::<24, false>();
    }
    chip.write(1, 0x2a);
    chip.slot_pipeline::<24, false>();
    assert!(chip.state.host.pending && chip.state.operators[0].tl == 0);
    chip.write_retired = true;
    for _ in 0..24 {
        chip.slot_pipeline::<24, false>();
    }
    assert_eq!(chip.state.operators[0].tl, 0x2a);
}

#[test]
fn dac_replaces_only_the_sixth_voice_in_the_slot_attribution() {
    let mut chip = Opn2::new(Config::YM2612);
    for enabled in [false, true] {
        chip.state.dac_enabled = enabled;
        let mut counts = [0; 7];
        chip.advance_channels(24 * u64::from(crate::SLOT_TICKS), |source, _| {
            counts[source] += 1;
        });
        assert_eq!(
            counts,
            if enabled {
                [4, 4, 4, 4, 4, 0, 4]
            } else {
                [4, 4, 4, 4, 4, 4, 0]
            }
        );
    }
}

#[test]
fn interrupt_output_keeps_its_level_for_the_promised_slots() {
    let mut seed = 0x5279_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut chip = Opn2::new(Config::YM3438);
    let (mut edges, mut longest) = (0, 0);
    for _ in 0..4000 {
        let [pick, value, gap, rest] = noise().to_le_bytes();
        // Short periods, and each control bit on its own now and then.
        let (address, data) = match pick % 8 {
            0 => (0x24, 0xfe | value & 1),
            1 => (0x25, value),
            2 => (0x26, 0xfe | value & 1),
            3 => (0x21, value & (4 * u8::from(gap < 16))),
            _ => (0x27, value),
        };
        chip.write(0, address);
        slots(&mut chip, 1 + u32::from(gap & 1));
        chip.write(1, data);
        let mut left = 1 + u64::from(rest) * 4;
        while left > 0 {
            let quiet = chip.quiet_irq_slots();
            let level = chip.irq();
            for _ in 0..quiet.min(left) {
                slots(&mut chip, 1);
                assert_eq!(chip.irq(), level);
            }
            longest = longest.max(quiet.min(left));
            left -= quiet.min(left);
            if left > 0 {
                slots(&mut chip, 1);
                // Not zero: the level must move right after the promise.
                assert!(quiet == 0 || chip.irq() != level);
                edges += u32::from(chip.irq() != level);
                left -= 1;
            }
        }
    }
    assert!(edges > 500 && longest > 300, "{edges} {longest}");
}

#[test]
fn polled_status_keeps_its_byte_for_the_promised_slots() {
    let mut seed = 0x0052_7932_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut chip = Opn2::new(Config::YM3438);
    let (mut edges, mut longest, mut unknown) = (0, 0, 0);
    for _ in 0..4000 {
        let [pick, value, gap, rest] = noise().to_le_bytes();
        let (address, data) = match pick % 8 {
            0 => (0x24, 0xfe | value & 1),
            1 => (0x25, value),
            2 => (0x26, 0xfe | value & 1),
            3 => (0x21, value & (0x44 * u8::from(gap < 16))),
            _ => (0x27, value),
        };
        chip.write(0, address);
        slots(&mut chip, 1 + u32::from(gap & 1));
        chip.write(1, data);
        let mut left = 1 + u64::from(rest) * 4;
        while left > 0 {
            let before = chip.state;
            let promise = chip.still_status();
            assert_eq!(chip.state, before, "a question changes nothing");
            let Some((status, quiet)) = promise else {
                unknown += 1;
                slots(&mut chip, 1);
                left -= 1;
                continue;
            };
            for _ in 0..quiet.min(left) {
                assert_eq!(chip.read(1), status);
                slots(&mut chip, 1);
            }
            assert_eq!(chip.read(1), status);
            longest = longest.max(quiet.min(left));
            left -= quiet.min(left);
            if left > 0 {
                slots(&mut chip, 1);
                // The byte must move right after the promise.
                assert_ne!(chip.read(1), status);
                edges += 1;
                left -= 1;
            }
        }
    }
    assert!(
        edges > 500 && longest > 300 && unknown > 1000,
        "{edges} {longest} {unknown}"
    );
}

#[test]
fn a_late_stamp_leaves_the_state_of_a_read_in_time() {
    for gap in [0, 1, 23, 24, 1000] {
        let [mut read, mut late] = [0; 2].map(|_| Opn2::new(Config::YM3438));
        assert_eq!(read.read(0), 0);
        for chip in [&mut read, &mut late] {
            slots(chip, gap);
        }
        late.stamp_status_read(u64::from(gap));
        assert_eq!(read.state, late.state, "{gap} slots");
    }
}
