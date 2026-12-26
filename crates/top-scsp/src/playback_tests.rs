// SPDX-License-Identifier: MPL-2.0
//! Playback, envelope, timers and interrupts. Register values are laid out
//! after \[1]; the step times of the envelope and the order inside a sample
//! period pin the readings that the crate header lists.

extern crate alloc;

use alloc::vec::Vec;

use super::*;

/// Fastest attack, no decay, slowest release.
const ATTACK_ONLY: u16 = 0x001F;

/// A chip whose slot 0 plays 16-bit sample number `n` as `n * 16`, or 8-bit
/// samples of `n`.
fn chip(loop_mode: u16, pcm8: bool, start: u16, end: u16) -> Scsp {
    let mut chip = Scsp::new(Config);
    for number in 0..0x800_u16 {
        let at = u32::from(number);
        let stored = if pcm8 {
            chip.write_sound_ram(0x1000 + at, &number.to_be_bytes()[1..])
        } else {
            chip.write_sound_ram(0x1000 + 2 * at, &(number * 16).to_be_bytes())
        };
        assert!(stored);
    }
    chip.write(0x02, 0x1000);
    chip.write(0x04, start);
    chip.write(0x06, end);
    chip.write(0x08, ATTACK_ONLY);
    // The sample skips the envelope.
    chip.write(0x0C, 0x0100);
    chip.write(0x00, 0x1800 | loop_mode << 5 | u16::from(pcm8) << 4);
    chip
}

fn outputs(chip: &mut Scsp, count: usize) -> Vec<i16> {
    (0..count)
        .map(|_| {
            chip.run_sample();
            chip.state().playback[0].output
        })
        .collect()
}

fn numbers(chip: &mut Scsp, count: usize) -> Vec<i16> {
    outputs(chip, count).iter().map(|s| s / 16).collect()
}

#[test]
fn the_phase_step_follows_octave_and_frequency_number() {
    for (pitch, step) in [
        (0x0000, 0x4000), // OCT 0: one sample per period.
        (0x0800, 0x8000),
        (0x3800, 0x20_0000), // OCT 7: 128 samples.
        (0x7800, 0x2000),    // OCT -1: half a sample.
        (0x4000, 0x0040),    // OCT -8: 1/256.
        (0x0200, 0x6000),    // FNS 200h: one and a half.
        (0x03FF, 0x7FF0),
    ] {
        let mut chip = chip(0, false, 0, 0xFFFF);
        chip.write(0x10, pitch);
        assert_eq!(chip.state().slots[0].phase_step(), step, "{pitch:04X}");
        chip.run_sample();
        let slot = chip.state().playback[0];
        let position = u32::from(slot.address) << 14 | u32::from(slot.phase);
        assert_eq!(position, step, "{pitch:04X}");
    }
}

#[test]
fn samples_between_two_positions_are_mixed() {
    let mut half = chip(0, false, 0, 0xFFFF);
    half.write(0x10, 0x7800);
    assert_eq!(outputs(&mut half, 5), [0, 8, 16, 24, 32]);
    let mut wide = chip(0, false, 0, 0xFFFF);
    wide.write(0x10, 0x0800);
    assert_eq!(numbers(&mut wide, 4), [0, 2, 4, 6]);
}

#[test]
fn both_sample_widths_use_the_whole_range() {
    let mut narrow = chip(0, true, 0, 0xFFFF);
    assert_eq!(outputs(&mut narrow, 3), [0, 0x100, 0x200]);
    assert!(narrow.write_sound_ram(0x1003, &[0x80, 0x7F]));
    assert_eq!(outputs(&mut narrow, 2), [-0x8000, 0x7F00]);
    // The start address may be odd for 8-bit samples only.
    let mut odd = chip(0, false, 0, 0xFFFF);
    odd.write(0x02, 0x1001);
    assert_eq!(numbers(&mut odd, 2), [0, 1]);
    let mut odd = chip(0, true, 0, 0xFFFF);
    odd.write(0x02, 0x1001);
    assert_eq!(outputs(&mut odd, 2), [0x100, 0x200]);
}

#[test]
fn sbctl_reverses_bits_of_the_sample() {
    for (control, expected) in [(0, 0x10), (1, 0x7FEF), (2, -0x7FF0), (3, -0x11)] {
        let mut chip = chip(0, false, 0, 0xFFFF);
        chip.write(0x00, 0x1800 | control << 9);
        assert_eq!(outputs(&mut chip, 2)[1], expected, "SBCTL {control}");
    }
}

#[test]
fn a_slot_without_a_loop_stops_at_the_end() {
    let mut chip = chip(0, false, 1, 4);
    assert_eq!(numbers(&mut chip, 7), [0, 1, 2, 3, 0, 0, 0]);
    assert!(!chip.state().playback[0].playing);
}

#[test]
fn the_forward_loop_repeats_from_start_to_end() {
    let mut chip = chip(1, false, 2, 5);
    assert_eq!(numbers(&mut chip, 10), [0, 1, 2, 3, 4, 2, 3, 4, 2, 3]);
}

#[test]
fn the_reverse_loop_runs_down_from_the_end() {
    let mut chip = chip(2, false, 2, 6);
    // At the start point it turns, then repeats from end to start.
    let played = numbers(&mut chip, 12);
    assert_eq!(&played[..2], [0, 1]);
    assert!(chip.state().playback[0].backward);
    for pair in played[2..].windows(2) {
        assert!(
            pair[1] == pair[0] - 1 || pair[1] == pair[0] + 3,
            "{played:?}"
        );
        assert!((2..=6).contains(&pair[0]), "{played:?}");
    }
}

#[test]
fn the_alternating_loop_turns_at_both_points() {
    let mut chip = chip(3, false, 2, 6);
    let played = numbers(&mut chip, 20);
    let mut turns = 0;
    for three in played.windows(3) {
        turns += usize::from((three[1] - three[0]) * (three[2] - three[1]) <= 0);
    }
    assert!(turns >= 4, "{played:?}");
    assert!(
        played[2..].iter().all(|n| (2..=6).contains(n)),
        "{played:?}"
    );
    for pair in played.windows(2) {
        assert!((pair[1] - pair[0]).abs() <= 1, "{played:?}");
    }
}

#[test]
fn key_requests_wait_for_the_execute_bit() {
    let mut chip = chip(1, false, 0, 0x400);
    // Slot 1 asks, slot 0 executes for all of them.
    chip.write(0x26, 0x0400);
    chip.write(0x20, 0x0800);
    chip.run_sample();
    assert!(chip.state().playback[1].playing);
    assert_eq!(chip.read(0x00), Some(0x0820));
    chip.write(0x00, 0x0020);
    chip.run_sample();
    assert_eq!(chip.state().playback[0].stage, stage::ATTACK);
    chip.write(0x00, 0x1020);
    chip.run_sample();
    let slot = chip.state().playback[0];
    assert_eq!(slot.stage, stage::RELEASE);
    // A second request while a slot plays does not start it again.
    let before = chip.state().playback[1].address;
    chip.write(0x20, 0x1800);
    chip.run_sample();
    assert!(chip.state().playback[1].address > before);
}

/// Sample periods in which the level of a slot that decays at `rate` changes,
/// counted from a multiple of 64.
fn decay_steps(rate: u16, periods: u32) -> Vec<(u32, u16)> {
    let mut chip = Scsp::new(Config);
    // DL 1Fh is not reached; KRS Fh turns scaling off.
    chip.write(0x08, rate << 6 | 0x1F);
    chip.write(0x0A, 0x3FE0);
    chip.write(0x00, 0x1800);
    // The attack is over after some 20 periods.
    for _ in 0..=64 {
        chip.run_sample();
    }
    assert_eq!(chip.state().playback[0].stage, stage::DECAY_1);
    let mut steps = Vec::new();
    let mut before = chip.state().playback[0].level;
    for period in 1..periods {
        chip.run_sample();
        let slot = chip.state().playback[0];
        if slot.level != before {
            steps.push((period, slot.level - before));
        }
        before = slot.level;
    }
    steps
}

#[test]
fn decay_rates_set_the_time_and_size_of_the_steps() {
    assert_eq!(decay_steps(0, 5000), []);
    assert_eq!(decay_steps(0x18, 9), [(2, 1), (4, 1), (6, 1), (8, 1)]);
    // Rate 16h moves half as often as 18h, 17h three times where 16h moves
    // twice.
    assert_eq!(decay_steps(0x16, 17), [(2, 1), (6, 1), (10, 1), (14, 1)]);
    assert_eq!(decay_steps(0x17, 11), [(2, 1), (4, 1), (6, 1), (10, 1)]);
    assert_eq!(decay_steps(0x19, 9), [(2, 1), (4, 2), (6, 1), (8, 2)]);
    assert_eq!(decay_steps(0x1A, 5), [(2, 2), (4, 2)]);
    assert_eq!(decay_steps(0x1E, 5), [(2, 8), (4, 8)]);
    assert_eq!(decay_steps(0x1F, 5), [(2, 8), (4, 8)]);
}

#[test]
fn the_envelope_goes_through_its_stages() {
    let mut chip = Scsp::new(Config);
    // D2R 0, D1R 1Fh, AR 1Eh; KRS Fh, DL 4, RR 1Fh.
    chip.write(0x08, 0x07DE);
    chip.write(0x0A, 0x3C9F);
    chip.write(0x00, 0x1800);
    chip.run_sample();
    let slot = chip.state().playback[0];
    assert_eq!((slot.stage, slot.level), (stage::ATTACK, 0x280));
    let mut seen = Vec::new();
    let mut before = slot.level;
    for _ in 0..200 {
        chip.run_sample();
        let slot = chip.state().playback[0];
        match slot.stage {
            stage::ATTACK => assert!(slot.level <= before),
            _ => assert!(slot.level >= before),
        }
        before = slot.level;
        if seen.last() != Some(&slot.stage) {
            seen.push(slot.stage);
        }
    }
    assert_eq!(seen, [stage::ATTACK, stage::DECAY_1, stage::DECAY_2]);
    assert_eq!(before >> 5, 4);
    chip.write(0x00, 0x1000);
    for _ in 0..300 {
        chip.run_sample();
    }
    let slot = chip.state().playback[0];
    assert_eq!((slot.stage, slot.level), (stage::RELEASE, LEVEL_MAX));
    assert!(!slot.playing);
}

#[test]
fn key_rate_scaling_adds_the_octave() {
    let mut chip = Scsp::new(Config);
    for (scaling, octave, expected) in [
        (0xF, 7, 0),
        (0, 7, 7),
        (0xE, 7, 0xF),
        (2, 0xE, 0), // OCT -2
        (2, 8, 0),
        (9, 0xF, 8),
    ] {
        chip.write(0x0A, scaling << 10);
        chip.write(0x10, octave << 11);
        assert_eq!(chip.state().slots[0].rate_scaling(), expected);
    }
}

#[test]
fn the_total_level_attenuates_in_steps_of_six_decibels() {
    for (level, expected) in [
        (0x00, 0x3F80), // 7Fh / 80h
        (0x10, 0x1FC0),
        (0x20, 0x0FE0),
        (0x08, 0x2F80), // Halfway between, on a line.
    ] {
        let mut chip = chip(0, false, 0, 0xFFFF);
        assert!(chip.write_sound_ram(0x1000, &[0x40, 0]));
        chip.write(0x0C, level);
        // Rate 1Fh with scaling starts at full level.
        chip.write(0x0A, 0x0400);
        chip.run_sample();
        assert_eq!(chip.state().playback[0].output, expected, "TL {level:02X}");
    }
}

#[test]
fn a_short_wave_repeats_by_the_loop_end_bits() {
    let mut chip = chip(1, false, 0, 0x780);
    chip.write(0x10, 0x8000);
    let played = numbers(&mut chip, 0x90);
    assert_eq!(played[0x7F], 0x7F);
    assert_eq!(played[0x80], 0);
}

#[test]
fn noise_does_not_repeat_soon_and_zero_is_silent() {
    let mut chip = chip(1, false, 0, 0x400);
    chip.write(0x00, 0x0880);
    let noise = outputs(&mut chip, 64);
    assert!(noise.iter().any(|s| *s > 0) && noise.iter().any(|s| *s < 0));
    assert_ne!(noise[..32], noise[32..]);
    chip.write(0x00, 0x0900);
    assert_eq!(outputs(&mut chip, 3), [0, 0, 0]);
}

#[test]
fn the_monitor_shows_the_chosen_slot() {
    let mut chip = chip(1, false, 0, 0xFFFF);
    chip.write(0x10, 0x3800);
    // 128 samples per period: address 1000h after 32 periods. The envelope is
    // in the second decay at full level.
    for _ in 0..33 {
        chip.run_sample();
    }
    assert_eq!(chip.read(reg::MONITOR), Some(0x00C0));
    chip.write(reg::MONITOR, 0x0FFF);
    chip.run_sample();
    // Slot 1 was never started: release, silence.
    assert_eq!(chip.read(reg::MONITOR), Some(0x007F));
}

#[test]
fn every_prescale_divides_the_timer_clock() {
    for control in 0..8_u16 {
        for timer in 0..3 {
            let mut chip = Scsp::new(Config);
            chip.write(reg::TIMER_A + 2 * timer, control << 8 | 0xFD);
            let source = interrupt::TIMER_A << timer;
            let mut periods = 0_u32;
            while chip.read(reg::SCIPD).unwrap_or(0) & source == 0 {
                chip.run_sample();
                periods += 1;
                assert!(periods < 1000);
            }
            // Loaded in period 0, then two clocks.
            assert_eq!(periods, 1 + (2 << control), "timer {timer}, {control}");
        }
    }
}

#[test]
fn a_timer_goes_on_from_zero_and_can_be_written_by_bytes() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::TIMER_B, 0x00FE);
    chip.run_sample();
    chip.run_sample();
    chip.write(reg::SCIRE, interrupt::ALL);
    // The upper byte sets the clock only.
    chip.write_lanes(reg::TIMER_B, 0x0000, 0xFF00);
    let mut periods = 0;
    while chip.read(reg::SCIPD).unwrap_or(0) & interrupt::TIMER_B == 0 {
        chip.run_sample();
        periods += 1;
    }
    assert_eq!(periods, 256);
    chip.write_lanes(reg::TIMER_B, 0xFF80, 0x00FF);
    chip.run_sample();
    assert_eq!(chip.state().timers[1], 0x80);
    assert_eq!(chip.read(reg::TIMER_B), Some(0));
}

#[test]
fn each_source_reaches_both_sides_when_enabled() {
    let raise = |chip: &mut Scsp, source: u16| match source {
        interrupt::EXTERNAL0 | interrupt::EXTERNAL1 | interrupt::EXTERNAL2 => {
            chip.external_interrupt(source);
        }
        interrupt::MANUAL => {
            chip.write(reg::SCIPD, 0xFFFF);
            chip.write(reg::MCIPD, 0xFFFF);
        }
        interrupt::SAMPLE => {
            chip.run_sample();
        }
        _ => chip.state.raise(source),
    };
    for bit in 0..11 {
        let source = 1 << bit;
        let mut chip = Scsp::new(Config);
        chip.write(reg::SCILV0, 0xFF);
        chip.write(reg::SCILV2, 0xFF);
        raise(&mut chip, source);
        assert_eq!(chip.read(reg::SCIPD), Some(source));
        assert_eq!(chip.read(reg::MCIPD), Some(source));
        assert_eq!((chip.sound_interrupt(), chip.main_interrupt()), (0, false));
        chip.write(reg::SCIEB, source);
        assert_eq!((chip.sound_interrupt(), chip.main_interrupt()), (5, false));
        chip.write(reg::MCIEB, source);
        assert!(chip.main_interrupt());
        chip.write(reg::SCIRE, source);
        assert_eq!((chip.sound_interrupt(), chip.main_interrupt()), (0, true));
        chip.write(reg::MCIRE, source);
        assert!(!chip.main_interrupt());
    }
}

#[test]
fn the_highest_enabled_level_wins() {
    let mut chip = Scsp::new(Config);
    // Timer A level 3, manual level 4, the shared sources level 1.
    chip.write(reg::SCILV0, 0x00C0);
    chip.write(reg::SCILV1, 0x0040);
    chip.write(reg::SCILV2, 0x0020);
    chip.write(reg::SCIEB, interrupt::ALL);
    chip.state.raise(interrupt::SAMPLE);
    assert_eq!(chip.sound_interrupt(), 1);
    chip.state.raise(interrupt::TIMER_A);
    assert_eq!(chip.sound_interrupt(), 3);
    chip.state.raise(interrupt::MANUAL);
    assert_eq!(chip.sound_interrupt(), 4);
}

#[test]
fn a_playing_chip_goes_on_after_a_save() {
    let mut chip = chip(3, false, 5, 0x20);
    chip.write(0x10, 0x7955);
    chip.write(reg::TIMER_A, 0x0110);
    outputs(&mut chip, 40);
    let mut saved = ScspState::power_on();
    chip.save_scalars(&mut saved);
    assert!(Scsp::validate(&saved, chip.config()).is_ok());
    let mut other = Scsp::new(Config);
    other.load_scalars(&saved);
    assert!(other.write_sound_ram(0, chip.sound_ram()));
    assert_eq!(outputs(&mut other, 100), outputs(&mut chip, 100));
    assert_eq!(other.state(), chip.state());
    saved.playback[3].stage = 4;
    assert!(Scsp::validate(&saved, chip.config()).is_err());
}
