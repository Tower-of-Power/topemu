// SPDX-License-Identifier: MPL-2.0
//! Spec-table tests for the PSG (crates/top-psg/src/lib.rs).
use std::cmp::Ordering;
use top_bus::{CycleKind, CycleReq, Device, LineSink, Response, Target};
use top_psg::{Psg, PsgConfig, Variant};
use top_state::{Pod, Put, Stateful};
use top_time::Time;

fn sega() -> Psg {
    Psg::power_on(PsgConfig {
        variant: Variant::SegaVdp,
    })
}

fn clock(psg: &mut Psg, n: usize) {
    for _ in 0..n {
        psg.clock_input();
    }
}

/// Writes a byte and runs its first input clock.
fn write(psg: &mut Psg, byte: u8) {
    psg.write(byte);
    psg.clock_input();
}

#[test]
fn reset_image_is_quiet() {
    let psg = sega();
    let view = psg.view();
    assert_eq!(view.periods, [0; 3]);
    assert_eq!(view.atten, [15; 4]);
    assert_eq!(view.noise_ctrl, 0);
    assert_eq!(view.latched, 0);
    assert_eq!(psg.output_milli(), 0);
}

#[test]
fn latch_and_data_bytes_fill_tone_period() {
    let mut psg = sega();
    write(&mut psg, 0x85); // latch tone 0, low nibble 5
    assert_eq!(psg.view().periods[0], 5);
    write(&mut psg, 0x55); // data: bit 6 ignored, high bits 0x15
    psg.clock_input();
    assert_eq!(psg.view().periods[0], 0x155);
    // Selection persists: another data byte needs no new latch.
    write(&mut psg, 0x01);
    psg.clock_input();
    assert_eq!(psg.view().periods[0], 0x15);
}

#[test]
fn attenuation_and_noise_data_bytes_use_latched_selection() {
    let mut psg = sega();
    write(&mut psg, 0x9F); // latch tone 0 attenuation, value 15
    write(&mut psg, 0x03); // data byte replaces the low 4 bits
    psg.clock_input();
    assert_eq!(psg.view().atten[0], 3);
    write(&mut psg, 0xE5); // latch noise control, white, rate 1
    psg.clock_input();
    assert_eq!(psg.view().noise_ctrl, 5);
    write(&mut psg, 0x02); // data byte replaces the low 3 bits
    psg.clock_input();
    assert_eq!(psg.view().noise_ctrl, 2);
}

#[test]
fn first_data_byte_after_power_on_updates_tone0() {
    let mut psg = sega();
    write(&mut psg, 0x2A);
    assert_eq!(psg.view().periods[0], 0x2A0);
}

#[test]
fn tone_periods_zero_and_one_flip_every_visit() {
    for period in [0u16, 1] {
        let mut psg = sega();
        write(&mut psg, 0x80 | u8::try_from(period).unwrap());
        write(&mut psg, 0x00);
        write(&mut psg, 0x90); // tone 0 attenuation 0
        let first = psg.view().polarity[0];
        clock(&mut psg, 16);
        assert_ne!(psg.view().polarity[0], first, "period {period}");
        clock(&mut psg, 16);
        assert_eq!(psg.view().polarity[0], first, "period {period}");
    }
}

fn next_tone0_edge(psg: &mut Psg, limit: usize) -> usize {
    let before = psg.view().polarity[0];
    for ticks in 1..=limit {
        psg.clock_input();
        if psg.view().polarity[0] != before {
            return ticks;
        }
    }
    panic!("tone 0 did not flip in {limit} clocks");
}

#[test]
fn tone_frequency_law_period_scales_half_cycle() {
    // The steady-state counter visits each tone once in 16 clocks.
    for period in [0_u16, 1, 2, 4, 32, 254, 1023] {
        let mut psg = sega();
        write(&mut psg, 0x80 | u8::try_from(period & 0xF).unwrap());
        write(&mut psg, u8::try_from(period >> 4).unwrap());
        let interval = usize::from(period.max(1)) * 16;
        next_tone0_edge(&mut psg, interval + 32);
        next_tone0_edge(&mut psg, interval + 32);
        assert_eq!(next_tone0_edge(&mut psg, interval), interval);
    }
}

#[test]
fn live_compare_shortens_and_extends_in_flight_period() {
    // T6: single-source reference behavior (U-0132).
    for (new_period, expected_clocks) in [(4, 64), (12, 192)] {
        let mut psg = sega();
        write(&mut psg, 0x88);
        clock(&mut psg, 512);
        next_tone0_edge(&mut psg, 128);
        clock(&mut psg, 32);
        write(&mut psg, 0x80 | new_period);
        assert_eq!(33 + next_tone0_edge(&mut psg, 192), expected_clocks);
    }
}

#[test]
fn noise_shift_rates_and_periodic_duty() {
    // Rate 0 shifts every 512 input clocks; periodic output is
    // high for one shift in sixteen.
    let mut psg = sega();
    write(&mut psg, 0xF0); // noise attenuation 0
    write(&mut psg, 0xE0); // periodic, rate 0
    clock(&mut psg, 512 * 20);
    let mut highs = 0;
    let mut last = psg.view().lfsr;
    let mut shifts = 0;
    for _ in 0..(512 * 16) {
        psg.clock_input();
        let view = psg.view();
        if view.lfsr != last {
            shifts += 1;
            if view.noise_output {
                highs += 1;
            }
            last = view.lfsr;
        }
    }
    assert_eq!(shifts, 16);
    assert_eq!(highs, 1);
}

#[test]
fn noise_fixed_rates_shift_on_rising_edges() {
    for (rate, interval) in [(0, 512), (1, 1024), (2, 2048)] {
        let mut psg = sega();
        write(&mut psg, 0xE0 | rate);
        let mut last = psg.view().lfsr;
        let mut shifts = Vec::new();
        for tick in 1..=interval * 6 {
            psg.clock_input();
            let lfsr = psg.view().lfsr;
            if lfsr != last {
                if lfsr != 0 {
                    shifts.push(tick);
                }
                last = lfsr;
            }
        }
        assert!(shifts.len() >= 5);
        assert!(shifts.windows(2).all(|pair| pair[1] - pair[0] == interval));
    }
}

#[test]
fn noise_write_clears_and_next_rising_edge_reseeds() {
    let mut psg = sega();
    write(&mut psg, 0xF0);
    write(&mut psg, 0xE4); // white, rate 0
    clock(&mut psg, 512 * 18);
    assert_ne!(psg.view().lfsr, 0);
    // Both write forms restart the generator.
    write(&mut psg, 0xE4);
    clock(&mut psg, 8); // phase 2: clear nine clocks after the write
    assert_eq!(psg.view().lfsr, 0);
    for _ in 0..512 {
        let was_high = psg.view().noise_clock;
        psg.clock_input();
        if !was_high && psg.view().noise_clock {
            assert_eq!(psg.view().lfsr, 1);
            return;
        }
        assert_eq!(psg.view().lfsr, 0);
    }
    panic!("fixed-rate noise did not reach its next rising edge");
}

#[test]
fn sega_white_noise_uses_the_documented_taps() {
    let mut psg = sega();
    write(&mut psg, 0xE4);
    let mut lfsr = 0_u16;
    let mut edges = 0;
    let mut was_high = false;
    for _ in 0..(512 * 40) {
        psg.clock_input();
        let view = psg.view();
        if view.noise_clock && !was_high {
            // The spec describes right shift with taps 0 and 3.
            lfsr = if lfsr == 0 {
                0x8000
            } else {
                let feedback = (lfsr ^ (lfsr >> 3)) & 1;
                (lfsr >> 1) | (feedback << 15)
            };
            assert_eq!(view.lfsr.reverse_bits(), lfsr);
            edges += 1;
        } else if view.lfsr == 0 {
            lfsr = 0;
        }
        was_high = view.noise_clock;
    }
    assert!(edges >= 40);
}

#[test]
fn period_one_volume_steps_have_half_amplitude_mean() {
    // T10: the carrier's mean over a full cycle tracks the level.
    let mut psg = sega();
    write(&mut psg, 0x81);
    for atten in [0, 14, 15, 1] {
        write(&mut psg, 0x90 | atten);
        let sum: i32 = (0..32)
            .map(|_| {
                psg.clock_input();
                psg.output_milli()
            })
            .sum();
        assert_eq!(
            sum,
            16 * Variant::SegaVdp.levels_milli()[usize::from(atten)]
        );
    }
}

#[test]
fn rate3_shifts_follow_tone2_rising_edges() {
    let mut psg = sega();
    write(&mut psg, 0xC0); // tone 2 period 0x10
    write(&mut psg, 0x01);
    write(&mut psg, 0xF0);
    write(&mut psg, 0xE3); // periodic, rate 3
    clock(&mut psg, 16);
    let mut shifts = 0;
    let mut last = psg.view().lfsr;
    // Tone 2 rises once per 2*16 visits = 512 input clocks.
    for _ in 0..(512 * 4) {
        psg.clock_input();
        let lfsr = psg.view().lfsr;
        if lfsr != last {
            shifts += 1;
            last = lfsr;
        }
    }
    assert_eq!(shifts, 4);
}

#[test]
fn volume_tables_per_variant() {
    assert_eq!(Variant::SegaVdp.levels_milli()[1], 772);
    assert_eq!(Variant::SegaVdp.levels_milli()[14], 9);
    assert_eq!(Variant::SegaVdp.levels_milli()[15], 0);
    assert_eq!(Variant::Sn76489.levels_milli()[1], 794);
    assert_eq!(Variant::Sn76489A.levels_milli()[14], 40);
    assert_eq!(Variant::Sn76489.levels_milli()[15], 0);
}

#[test]
fn discrete_period_zero_counts_as_1024() {
    assert_eq!(Variant::Sn76489.effective_period(0), 1024);
    assert_eq!(Variant::Sn76489A.effective_period(0), 1024);
    assert_eq!(Variant::SegaVdp.effective_period(0), 1);
    assert_eq!(Variant::SegaVdp.effective_period(1), 1);
}

#[test]
fn discrete_noise_is_15_stage() {
    for variant in [Variant::Sn76489, Variant::Sn76489A] {
        let mut psg = Psg::power_on(PsgConfig { variant });
        write(&mut psg, 0xF0);
        write(&mut psg, 0xE0); // periodic, rate 0
        clock(&mut psg, 512 * 15 + 16);
        // The single periodic bit has recirculated after 15 shifts.
        assert_eq!(psg.view().lfsr, 0x4000);
    }
}

#[test]
fn master_clock_divider_is_45_ticks_per_input() {
    let mut a = sega();
    let mut b = sega();
    write(&mut a, 0x81);
    write(&mut b, 0x81);
    clock(&mut a, 32);
    b.advance_master_ticks(45 * 32);
    assert_eq!(a.view(), b.view());
    assert_eq!(a.output_milli(), b.output_milli());
    // Advance is associative, including a cut between input clocks.
    let mut c = sega();
    write(&mut c, 0x81);
    c.advance_master_ticks(45 * 13 + 7);
    c.advance_master_ticks(45 * 19 - 7);
    assert_eq!(c.state(), b.state());
}

#[test]
fn test_override_selects_one_channel_on_baseline() {
    let mut psg = sega();
    write(&mut psg, 0x90); // tone 0 attenuation 0
    psg.set_test_word(0x0200); // enable, select tone 0
    psg.clock_input();
    assert_eq!(psg.output_milli(), 1000 - 3177);
    psg.set_test_word(0x0600); // select tone 1 (attenuation 15)
    psg.clock_input();
    assert_eq!(psg.output_milli(), -3177);
    psg.set_test_word(0x0000);
    psg.clock_input();
    assert!(psg.output_milli() >= 0);
}

#[test]
fn first_data_byte_targets_3155313a_latch() {
    // U-0130: single-source report scoped to this revision.
    let mut psg = Psg::power_on(PsgConfig {
        variant: Variant::SegaVdp3155313A,
    });
    write(&mut psg, 0x06);
    assert_eq!(psg.view().latched, 3);
    assert_eq!(psg.view().atten, [15, 6, 15, 15]);
}

struct NoLines;

impl LineSink for NoLines {
    fn drive(&mut self, _: u16, _: u8, _: Time) {
        panic!("PSG drives no bus lines");
    }
}

#[test]
fn routed_writes_use_the_effect_tick_and_low_data_byte() {
    // The composition decodes ports and lanes before invoking the target.
    let mut psg = sega();
    let req = CycleReq {
        kind: CycleKind::Write,
        data: 0xFF95,
        ..CycleReq::default()
    };
    let effect = Time::md(45);
    assert_eq!(
        psg.respond(&req, effect),
        Response::Timed {
            effect,
            ready: effect
        }
    );
    psg.change(&req, effect, &mut NoLines);
    psg.advance(Time::md(89), &mut NoLines);
    assert_eq!(psg.view().atten[0], 15);
    psg.advance(Time::md(90), &mut NoLines);
    assert_eq!(psg.view().latched, 1);
    assert_eq!(psg.view().atten[0], 15);
    psg.advance(Time::md(135), &mut NoLines);
    assert_eq!(psg.view().atten[0], 5);
    psg.reset();
    psg.advance(Time::md(135), &mut NoLines);
    assert_eq!(psg.view().visit, 8);
}

#[test]
fn writes_within_one_input_clock_compose_in_bus_order() {
    let mut psg = sega();
    for byte in [0x85, 0x55, 0x9F, 0x03, 0xA6, 0x02, 0xD0, 0xE7, 0xF2] {
        psg.write(byte);
    }
    assert_eq!(psg.view().periods, [0; 3]);
    psg.clock_input();
    assert_eq!(psg.view().periods, [0x155, 0x26, 0]);
    assert_eq!(psg.view().atten, [3, 15, 0, 2]);
    assert_eq!(psg.view().noise_ctrl, 7);
}

struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn random(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

fn drive_random(psg: &mut Psg, random_state: &mut u32) {
    let input = random(random_state).to_le_bytes();
    for _ in 0..input[0] % 8 {
        psg.write(random(random_state).to_le_bytes()[0]);
    }
    if input[1] == 0 {
        psg.set_ic(input[2] & 1 != 0);
    }
    if input[1] == 1 {
        psg.set_test_word(u16::from_le_bytes([input[2], input[3]]));
    }
    psg.advance_master_ticks(u64::from(input[3]));
}

#[test]
fn random_writes_and_wire_save_restore_continue_identically() {
    for variant in [
        Variant::SegaVdp,
        Variant::Sn76489,
        Variant::Sn76489A,
        Variant::SegaVdp3155313A,
    ] {
        let cfg = PsgConfig { variant };
        let mut psg = Psg::power_on(cfg);
        let mut saved = Psg::power_on(cfg);
        let mut seed = 0x16A9_B32F;
        for _ in 0..100 {
            for _ in 0..16 {
                drive_random(&mut psg, &mut seed);
            }
            let mut scalars = *saved.state();
            psg.save_scalars(&mut scalars);
            let mut wire = Wire(Vec::new());
            scalars.put(&mut wire);
            scalars = *saved.state();
            scalars.get(&mut wire.0.as_slice()).unwrap();
            Psg::validate(&scalars, &cfg).unwrap();
            saved.load_scalars(&scalars);
            let mut replay_seed = seed;
            for _ in 0..512 {
                drive_random(&mut psg, &mut seed);
                drive_random(&mut saved, &mut replay_seed);
                assert_eq!(psg.output_sample(), saved.output_sample());
                assert_eq!(psg.state(), saved.state());
            }
        }
    }
}

#[test]
fn validate_rejects_out_of_range_scalars() {
    let psg = sega();
    let mut scalars = *psg.state();
    let mut wire = Wire(Vec::new());
    scalars.put(&mut wire);
    // First attenuation follows three 16-bit periods.
    wire.0[6] = 16;
    scalars.get(&mut wire.0.as_slice()).unwrap();
    assert!(Psg::validate(&scalars, psg.config()).is_err());
}

#[test]
fn host_selection_and_data_follow_all_four_write_phases() {
    // YM7101 reference pipeline (single-source, U-0135).
    for phase in 0..4 {
        let mut psg = sega();
        clock(&mut psg, 32 + phase);
        psg.write(0xA5);
        assert_eq!(psg.view().latched, 0);
        psg.clock_input();
        assert_eq!(psg.view().latched, 2);
        assert_eq!(psg.view().periods[1], if phase == 0 { 5 } else { 0 });
        psg.clock_input();
        assert_eq!(psg.view().periods[1], 5);
    }
}

#[test]
fn tone_data_ignores_bit_six() {
    let mut psg = sega();
    write(&mut psg, 0x85);
    for (byte, expected) in [(0x40, 5), (0x3F, 0x3F5), (0x7F, 0x3F5), (0x6A, 0x2A5)] {
        psg.write(byte);
        clock(&mut psg, 2);
        assert_eq!(psg.view().periods[0], expected);
        assert_eq!(psg.view().latched, 0);
    }
}

#[test]
fn noise_clear_uses_the_second_visit_for_both_write_forms() {
    // YM7101 reference pipeline (single-source, U-0135).
    for (phase, clear_clock) in [7, 6, 9, 8].into_iter().enumerate() {
        for byte in [0xE4, 0x7C] {
            let mut psg = sega();
            clock(&mut psg, 32);
            write(&mut psg, 0xE0);
            clock(&mut psg, 512 + 31 + phase);
            assert_ne!(psg.view().lfsr, 0);
            psg.write(byte);
            psg.clock_input();
            assert_eq!(psg.view().noise_ctrl, if phase == 0 { 4 } else { 0 });
            psg.clock_input();
            assert_eq!(psg.view().noise_ctrl, 4);
            clock(&mut psg, clear_clock - 3);
            assert_ne!(psg.view().lfsr, 0);
            psg.clock_input();
            assert_eq!(psg.view().lfsr, 0);
        }
    }
}

#[test]
fn noise_source_switch_can_shift_before_clearing() {
    // Establish rate 3 with a low sampled clock while the fixed timer is high.
    let mut psg = sega();
    clock(&mut psg, 32);
    write(&mut psg, 0xE3);
    clock(&mut psg, 31);
    for _ in 0..32 {
        let before = psg.view();
        if before.signs & 1 != 0 && !before.noise_clock && before.lfsr != 0 {
            write(&mut psg, 0xE0);
            clock(&mut psg, 2);
            assert_eq!(psg.view().lfsr, before.lfsr.rotate_left(1));
            clock(&mut psg, 4);
            assert_eq!(psg.view().lfsr, 0);
            return;
        }
        clock(&mut psg, 4);
    }
    panic!("no rate-3 low sample during the fixed timer's high phase");
}

#[test]
fn sn76489_output_negates_sn76489a() {
    // MAME lineage, single-source (U-0290 tracks the noise-output stage).
    let mut inverted = Psg::power_on(PsgConfig {
        variant: Variant::Sn76489,
    });
    let mut normal = Psg::power_on(PsgConfig {
        variant: Variant::Sn76489A,
    });
    for psg in [&mut inverted, &mut normal] {
        psg.write(0x81);
        psg.write(0x90);
        psg.write(0xF4);
    }
    let mut sounding = false;
    for _ in 0..1024 {
        inverted.clock_input();
        normal.clock_input();
        assert_eq!(inverted.view(), normal.view());
        assert_eq!(inverted.output_milli(), -normal.output_milli());
        assert_eq!(inverted.output_sample(), -normal.output_sample());
        sounding |= normal.output_milli() > 0;
    }
    assert!(sounding);
}

#[test]
fn model_reads_return_gated_attenuation_without_touching_state() {
    let mut psg = sega();
    for byte in [0x91, 0xB2, 0xD3, 0xF4] {
        psg.write(byte);
    }
    clock(&mut psg, 19);
    let before = *psg.state();
    assert_eq!(psg.read_attenuation(), 0x123F);
    assert_eq!(*psg.state(), before);
    psg.set_test_word(0x0200);
    psg.clock_input();
    let before = *psg.state();
    for _ in 0..3 {
        assert_eq!(psg.read_attenuation(), 0x1234);
        assert_eq!(*psg.state(), before);
    }
}

#[test]
fn ic_broadcast_uses_data_bits_and_preserves_selection_under_the_mask() {
    // Aligned IC pulse (single-source, U-0130).
    let mut psg = sega();
    clock(&mut psg, 32);
    psg.write(0xB5);
    psg.set_ic(true);
    psg.clock_input();
    assert_eq!(psg.view().atten, [15, 5, 15, 15]);
    assert_eq!(psg.view().latched, 3);
    clock(&mut psg, 4);
    assert_eq!(psg.view().periods, [5; 3]);
    assert_eq!(psg.view().atten, [5; 4]);
    assert_eq!(psg.view().noise_ctrl, 5);
    clock(&mut psg, 7);
    write(&mut psg, 0xD2);
    assert_eq!(psg.view().latched, 3);
    assert_eq!(psg.view().atten, [15; 4]);
    clock(&mut psg, 3);
    write(&mut psg, 0x47);
    assert_eq!(psg.view().latched, 3);
    assert_eq!(psg.view().atten, [15; 4]);
    psg.set_ic(false);
    clock(&mut psg, 15);
    psg.set_ic(true);
    clock(&mut psg, 6);
    assert_eq!(psg.view().periods, [0x77; 3]);
    assert_eq!(psg.view().atten, [7; 4]);
    assert_eq!(psg.view().noise_ctrl, 7);
    assert_eq!(psg.view().latched, 3);
}

#[test]
fn ic_assertion_samples_each_phase_before_enabling_broadcast_and_mask() {
    // YM7101 reference IC synchroniser and visit latches (single-source, U-0130).
    for (phase, reset_start) in [5, 4, 3, 6].into_iter().enumerate() {
        let mut psg = sega();
        write(&mut psg, 0xB6);
        clock(&mut psg, 31 + phase);
        psg.set_ic(true);
        for tick in 1..=reset_start + 5 {
            psg.clock_input();
            let view = psg.view();
            assert_eq!(view.flags & 1, 1, "phase {phase}, clock {tick}");
            assert_eq!(view.flags & 4 != 0, tick >= reset_start);
            assert_eq!(view.flags & 8 != 0, tick >= reset_start + 4);
            let expected = if tick < reset_start {
                [15, 6, 15, 15]
            } else if tick < reset_start + 4 {
                [6; 4]
            } else {
                [15; 4]
            };
            assert_eq!(view.atten, expected, "phase {phase}, clock {tick}");
        }
    }
}

#[test]
fn ic_broadcast_takes_live_bus_bytes_and_mask_start_keeps_the_new_latch() {
    // YM7101 reference broadcast window (single-source, U-0130).
    let mut psg = sega();
    psg.write(0x85);
    psg.write(0x23);
    clock(&mut psg, 32);
    psg.set_ic(true);
    clock(&mut psg, 5);
    assert_eq!(psg.view().periods, [0x233; 3]);
    write(&mut psg, 0xA5);
    let live = psg.view();
    assert_eq!(live.periods, [0x235; 3]);
    assert_eq!(live.atten, [5; 4]);
    assert_eq!(live.noise_ctrl, 5);
    assert_eq!(live.latched, 2);
    clock(&mut psg, 2);
    write(&mut psg, 0xD3);
    let masked = psg.view();
    assert_eq!(masked.periods, [0; 3]);
    assert_eq!(masked.atten, [15; 4]);
    assert_eq!(masked.noise_ctrl, 0);
    assert_eq!(masked.latched, 5);
}

#[test]
fn ic_release_realigns_steps_and_gates_writes_at_the_mask_boundary() {
    // YM7101 reference release timing and selection, single-source (U-0130).
    for (phase, mask_end) in [9, 9, 5, 9].into_iter().enumerate() {
        for write_time in 0..=12 {
            let mut psg = sega();
            write(&mut psg, 0xB6);
            clock(&mut psg, 31 + phase);
            psg.set_ic(true);
            clock(&mut psg, 24);
            psg.set_ic(false);
            let mut phase_at_release = 0;
            for tick in 1..=15 {
                if tick == write_time + 1 {
                    psg.write(0x92);
                }
                psg.clock_input();
                let view = psg.view();
                if tick == 1 {
                    phase_at_release = view.visit_index;
                } else {
                    assert_eq!(view.visit_index, (phase_at_release + ((tick - 1) / 4)) % 4);
                }
                assert_eq!(view.flags & 1, 0);
                assert_eq!(view.flags & 4 != 0, tick < 5);
                assert_eq!(view.flags & 8 != 0, tick < mask_end);
            }
            let view = psg.view();
            let (latched, atten) = match write_time.cmp(&(mask_end - 1)) {
                Ordering::Less => (3, [15; 4]),
                Ordering::Equal => (3, [15, 2, 15, 15]),
                Ordering::Greater => (1, [2, 15, 15, 15]),
            };
            assert_eq!(view.latched, latched, "phase {phase}, write {write_time}");
            assert_eq!(view.atten, atten, "phase {phase}, write {write_time}");
            // Every write, including a masked one, becomes the next bus byte.
            psg.set_ic(true);
            for _ in 0..6 {
                psg.clock_input();
                if psg.view().flags & 4 != 0 {
                    break;
                }
            }
            assert_eq!(psg.view().atten, [2; 4]);
        }
    }
}

#[test]
fn masked_write_to_the_selected_noise_register_arms_a_clear() {
    // The mask blocks writes for four clocks after reset ends in this phase.
    let mut psg = sega();
    write(&mut psg, 0xE7);
    clock(&mut psg, 31);
    psg.set_ic(true);
    clock(&mut psg, 24);
    psg.set_ic(false);
    clock(&mut psg, 5);
    assert_eq!(psg.view().flags, 8);
    psg.write(0x93);
    clock(&mut psg, 2);
    assert_eq!(psg.view().flags, 10);
    assert_eq!(psg.view().latched, 6);
    assert_eq!(psg.view().noise_ctrl, 0);
    assert_eq!(psg.view().atten, [15; 4]);
}
