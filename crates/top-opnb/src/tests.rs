// SPDX-License-Identifier: MPL-2.0
use super::*;

#[path = "../../top-opn2/src/numeric_vectors.rs"]
mod numeric_vectors;

fn reg(chip: &mut Opnb, bank: u8, address: u8, data: u8) {
    chip.write(4 + 2 * bank, address);
    chip.write(5 + 2 * bank, data);
}

fn update_to(chip: &mut Opnb, at: u64, pcm: &[u8]) -> Stems {
    while chip.next() < at {
        chip.service(chip.next(), pcm);
    }
    chip.service(at, pcm)
}

fn dac(chip: &mut Opnb, sample: u64, pcm: &[u8]) -> [i16; 2] {
    update_to(chip, sample * FM_PERIOD, pcm).dac.unwrap()
}

#[test]
fn shared_opn_arithmetic() {
    numeric_vectors::check_pitch(|pitch, dt_mul| {
        (
            arithmetic::key_code(pitch),
            arithmetic::phase_increment(pitch, 0, 0, dt_mul),
        )
    });
    numeric_vectors::check_pitch_modulation(arithmetic::phase_increment);
    numeric_vectors::check_operator(arithmetic::operator_sample);
}

#[test]
fn status_ports_share_bank_selection_and_busy_accumulates_at_fm_edges() {
    let mut chip = Opnb::power_on(0);
    chip.write(4, 8);
    chip.write(6, 1);
    chip.write(5, 0x1f);
    assert_eq!([4, 5, 6, 7].map(|p| chip.read(p)), [0; 4]);
    chip.write(7, 0x3f);
    chip.write(7, 0);
    assert_eq!(chip.read(4), 0x80);
    for sample in 1..=3 {
        dac(&mut chip, sample, &[]);
        assert_eq!(chip.read(4), if sample < 3 { 0x80 } else { 0 });
    }
    reg(&mut chip, 0, 8, 0x1d);
    assert_eq!(chip.read(5), 0x1d);
    chip.write(4, 14);
    assert_eq!(chip.read(5), 0xff);
    chip.write(4, 15);
    assert_eq!(chip.read(5), 0xff);
    chip.write(4, 0xff);
    assert_eq!(chip.read(5), 1);
    dac(&mut chip, 4, &[]);
    chip.reset_sound();
    assert_eq!([chip.read(4), chip.read(5)], [0x80, 1]);
    dac(&mut chip, 5, &[]);
    assert_eq!(chip.read(4), 0);
}

#[test]
fn timers_are_independent_sticky_and_timer_b_first_period_uses_free_running_phase() {
    for phase in [0, 7, 15, 17] {
        let mut chip = Opnb::power_on(0);
        update_to(&mut chip, phase * FM_PERIOD, &[]);
        reg(&mut chip, 0, 0x24, 0xff);
        reg(&mut chip, 0, 0x25, 3);
        reg(&mut chip, 0, 0x26, 0xff);
        reg(&mut chip, 0, 0x27, 15);
        let b_first = (phase / 16 + 1) * 16;
        update_to(&mut chip, b_first * FM_PERIOD - 1, &[]);
        assert_eq!(chip.read(4) & 3, u8::from(phase + 1 < b_first));
        dac(&mut chip, b_first, &[]);
        assert_eq!(chip.read(4) & 3, 3);
        reg(&mut chip, 0, 0x27, 0x1a);
        assert!(chip.irq());
        assert_eq!(chip.read(4) & 3, 2);
        reg(&mut chip, 0, 0x27, 0x2a);
        assert!(!chip.irq());
        update_to(&mut chip, (b_first + 16) * FM_PERIOD - 1, &[]);
        assert!(!chip.irq());
        dac(&mut chip, b_first + 16, &[]);
        assert_eq!(chip.read(4) & 3, 2);
    }
}

fn program_voice(chip: &mut Opnb, slot: u8, pan: u8, alg: u8) {
    let bank = slot >> 2;
    let suffix = slot & 3;
    reg(chip, bank, 0xa4 + suffix, 0x24);
    reg(chip, bank, 0xa0 + suffix, 0);
    reg(chip, bank, 0xb0 + suffix, alg);
    reg(chip, bank, 0xb4 + suffix, pan);
    for offset in [0, 4, 8, 12] {
        reg(chip, bank, 0x30 + suffix + offset, 1);
        reg(chip, bank, 0x50 + suffix + offset, 31);
    }
}

#[test]
fn every_operator_in_the_four_active_slots_drives_the_programmed_side() {
    for slot in [0, 1, 2, 4, 5, 6] {
        for op in 0..4 {
            for (pan, expected) in [(0x80, [213, 0]), (0x40, [0, 213])] {
                let mut chip = Opnb::power_on(0);
                program_voice(&mut chip, slot, pan, 7);
                reg(&mut chip, 0, 0x28, (0x10 << op) | slot);
                assert_eq!(
                    dac(&mut chip, 1, &[]),
                    if matches!(slot, 0 | 4) {
                        [0; 2]
                    } else {
                        expected
                    }
                );
            }
        }
    }
}

#[test]
fn timer_a_csm_keys_only_special_channel_in_mode_two_without_enabling_the_flag() {
    for mode in [2, 3] {
        let mut chip = Opnb::power_on(0);
        program_voice(&mut chip, 2, 0x80, 7);
        // Same pitch for the three split operators as the normal O4.
        reg(&mut chip, 0, 0xac, 0x24);
        for address in 0xa8..=0xaa {
            reg(&mut chip, 0, address, 0);
        }
        for address in [0x82, 0x86, 0x8a, 0x8e] {
            reg(&mut chip, 0, address, 0x0f); // Fast release, zero sustain level.
        }
        reg(&mut chip, 0, 0x24, 0xff);
        reg(&mut chip, 0, 0x25, 2);
        reg(&mut chip, 0, 0x27, (mode << 6) | 1);
        assert_eq!(dac(&mut chip, 1, &[]), [0; 2]);
        assert_eq!(
            dac(&mut chip, 2, &[]),
            if mode == 2 { [852, 0] } else { [0; 2] }
        );
        // Update 3 is the first EG step. At angle 16 the release
        // raises attenuation by eight, yielding four carriers of 758 >> 1.
        assert_eq!(
            dac(&mut chip, 3, &[]),
            if mode == 2 { [1516, 0] } else { [0; 2] }
        );
        assert!(!chip.irq());
    }
}

#[test]
fn adpcm_a_nibble_latch_mask_restart_and_inclusive_terminal_block() {
    let mut pcm = [0; 256];
    pcm[0] = 0x17;
    let mut chip = Opnb::power_on(0);
    reg(&mut chip, 1, 1, 0x3f);
    reg(&mut chip, 1, 8, 0x9f);
    reg(&mut chip, 0, 0x1c, 1);
    reg(&mut chip, 1, 0, 1);

    assert_eq!(dac(&mut chip, 3, &pcm), [44, 0]);
    pcm[0] = 0x80;
    assert_eq!(dac(&mut chip, 6, &pcm), [268, 0]);
    assert_eq!(chip.read(6), 0);
    assert_ne!(dac(&mut chip, 3 * 512, &pcm), [0; 2]);
    assert_eq!(chip.read(6), 0);
    assert_eq!(dac(&mut chip, 3 * 513, &pcm), [0; 2]);
    assert_eq!(chip.read(6), 0);
    assert!(!chip.irq());

    reg(&mut chip, 0, 0x1c, 0);
    assert_eq!(chip.read(6), 1);
    reg(&mut chip, 1, 0, 1);
    assert_eq!(dac(&mut chip, 3 * 514, &pcm), [-16, 0]);
    assert_eq!(chip.read(6), 1);
    reg(&mut chip, 0, 0x1c, 1);
    reg(&mut chip, 0, 0x1c, 0);
    assert_eq!(chip.read(6), 0);

    reg(&mut chip, 1, 0, 0x81);
    assert_eq!(dac(&mut chip, 3 * 514 + 1, &pcm), [-16, 0]);
    assert_eq!(dac(&mut chip, 3 * 515, &pcm), [0; 2]);
}

#[test]
fn adpcm_b_has_no_sound_or_end_flag_even_with_pcm_present() {
    let mut chip = Opnb::power_on(0);
    for (addr, value) in [
        (0x11, 0xc0),
        (0x19, 0xff),
        (0x1a, 0xff),
        (0x1b, 0xff),
        (0x10, 0x80),
    ] {
        reg(&mut chip, 0, addr, value);
    }
    for i in 1..=1550 {
        assert_eq!(dac(&mut chip, i, &[0x77; 256]), [0; 2]);
        assert_eq!(chip.read(6), 0);
    }
}

#[test]
fn normal_pitch_high_persists_across_banks_and_repeated_low_writes() {
    let mut chip = Opnb::power_on(0);
    for slot in [1, 5] {
        program_voice(&mut chip, slot, if slot == 1 { 0x80 } else { 0x40 }, 7);
    }
    reg(&mut chip, 1, 0xa5, 0x25);
    reg(&mut chip, 0, 0xa1, 0); // Angle 10. A bank-local latch would give angle 8.
    reg(&mut chip, 1, 0xa1, 0x80);
    reg(&mut chip, 1, 0xa1, 0); // Angle 10, same high write.
    reg(&mut chip, 0, 0x28, 0x11);
    reg(&mut chip, 0, 0x28, 0x15);
    assert_eq!(dac(&mut chip, 1, &[]), [263, 263]);
}

#[test]
fn out_of_map_writes_leave_pitch_latches_unchanged() {
    let mut chip = Opnb::power_on(0);
    program_voice(&mut chip, 2, 0x80, 7);
    reg(&mut chip, 0, 0xac, 0x24);
    for address in [0xa4, 0xa7] {
        for bank in [0, 1] {
            reg(&mut chip, bank, address, 0x25);
        }
    }
    for address in 0xac..=0xae {
        reg(&mut chip, 1, address, 0x25);
    }
    reg(&mut chip, 0, 0xa2, 0);
    reg(&mut chip, 0, 0xaa, 0);
    reg(&mut chip, 0, 0x27, 0x40);
    reg(&mut chip, 0, 0x28, 0xa2); // O2 (split pitch) and O4 (normal pitch).
    assert_eq!(dac(&mut chip, 1, &[]), [426, 0]);
}

#[test]
fn split_registers_map_the_three_special_operators_in_musical_order() {
    for (op, expected) in [(0, 238), (1, 263), (2, 213), (3, 213)] {
        let mut chip = Opnb::power_on(0);
        program_voice(&mut chip, 2, 0x80, 7);
        reg(&mut chip, 0, 0xac, 0x24);
        for (addr, low) in [(0xa8, 0), (0xa9, 0x80), (0xaa, 0)] {
            if addr == 0xaa {
                reg(&mut chip, 0, 0xae, 0x25);
            }
            reg(&mut chip, 0, addr, low);
        }
        reg(&mut chip, 0, 0x27, 0x40);
        reg(&mut chip, 0, 0x28, (0x10 << op) | 2);
        assert_eq!(dac(&mut chip, 1, &[]), [expected, 0]);
    }
}

#[test]
fn fm_algorithms_use_current_operator_outputs_and_previous_feedback() {
    // OPNB §2.3, evaluated from angles 8, 16, 24 and 32 per first edge.
    let expected = [
        [662, 3954],
        [957, -3408],
        [12, 3976],
        [-1623, 4030],
        [1062, 2058],
        [12166, -7004],
        [5451, 769],
        [2047, 4145],
    ];
    for (algorithm, expected) in expected.into_iter().enumerate() {
        for (pan, side) in [(0x80, 0), (0x40, 1)] {
            let mut chip = Opnb::power_on(0);
            program_voice(&mut chip, 1, pan, 0x20 | u8::try_from(algorithm).unwrap());
            for (addr, mul) in [(0x31, 1), (0x39, 2), (0x35, 3), (0x3d, 4)] {
                reg(&mut chip, 0, addr, mul);
            }
            reg(&mut chip, 0, 0x28, 0xf1);
            for (i, code) in expected.into_iter().enumerate() {
                let mut stereo = [0; 2];
                stereo[side] = code;
                assert_eq!(dac(&mut chip, i as u64 + 1, &[]), stereo);
            }
        }
    }
}

#[test]
fn busy_quantum_at_the_strobe_is_retired_before_the_new_write() {
    for tick in [FM_PERIOD - 1, FM_PERIOD, FM_PERIOD + 1] {
        let mut chip = Opnb::power_on(0);
        update_to(&mut chip, tick, &[]);
        reg(&mut chip, 0, 0x22, 0);
        dac(&mut chip, 2, &[]);
        assert_eq!(chip.read(4), if tick < FM_PERIOD { 0 } else { 0x80 });
        dac(&mut chip, 3, &[]);
        assert_eq!(chip.read(4), 0);
    }
}
