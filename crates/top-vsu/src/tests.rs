// SPDX-License-Identifier: MPL-2.0
//! Each test pins one rule of the header against the documentation.

extern crate alloc;

use alloc::vec::Vec;

use super::*;

const fn register(channel: u16, index: u16) -> u16 {
    0x400 + 0x40 * channel + 4 * index
}

/// A chip whose wave table 0 is a ramp and table 1 is constant 63.
fn chip() -> Vsu {
    let mut vsu = Vsu::new();
    for step in 0..32 {
        vsu.write(4 * step, step.to_le_bytes()[0]);
        vsu.write(0x80 + 4 * step, 63);
    }
    vsu
}

fn set_frequency(vsu: &mut Vsu, channel: u16, frequency: u16) {
    let [low, high] = frequency.to_le_bytes();
    vsu.write(register(channel, 2), low);
    vsu.write(register(channel, 3), high);
}

fn quiet(vsu: &mut Vsu, clocks: u32) {
    vsu.run(clocks, |_| {});
}

#[test]
fn decodes_the_documented_map() {
    assert_eq!(decode(0x000), Register::Wave { table: 0, step: 0 });
    assert_eq!(decode(0x27c), Register::Wave { table: 4, step: 31 });
    assert_eq!(decode(0x280), Register::Modulation { step: 0 });
    assert_eq!(decode(0x2fc), Register::Modulation { step: 31 });
    assert_eq!(decode(0x300), Register::Unmapped);
    let at = |channel, register| Register::Channel { channel, register };
    assert_eq!(decode(0x400), at(0, ChannelRegister::Interval));
    assert_eq!(decode(0x444), at(1, ChannelRegister::Level));
    assert_eq!(decode(0x488), at(2, ChannelRegister::FrequencyLow));
    assert_eq!(decode(0x4cc), at(3, ChannelRegister::FrequencyHigh));
    assert_eq!(decode(0x510), at(4, ChannelRegister::Envelope0));
    assert_eq!(decode(0x514), at(4, ChannelRegister::Envelope1));
    assert_eq!(decode(0x518), at(4, ChannelRegister::Wave));
    assert_eq!(decode(0x51c), at(4, ChannelRegister::Sweep));
    assert_eq!(decode(0x55c), Register::Unmapped);
    assert_eq!(decode(0x554), at(5, ChannelRegister::Envelope1));
    assert_eq!(decode(0x580), Register::Stop);
    assert_eq!(decode(0x584), Register::Unmapped);
    assert_eq!(decode(0xc00), decode(0x400));
}

#[test]
fn tables_are_locked_while_sound_plays() {
    let mut vsu = chip();
    vsu.write(register(5, 0), 0x80);
    vsu.write(4, 0x2a);
    assert_eq!(vsu.state().waves[0][1], 1);
    // Channel 5 is stopped, so the modulation table is open.
    vsu.write(0x284, 0xfe);
    assert_eq!(vsu.state().modulation[1], -2);
    vsu.write(register(4, 0), 0x80);
    vsu.write(0x284, 5);
    assert_eq!(vsu.state().modulation[1], -2);
    vsu.write(0x580, 1);
    assert!(!vsu.any_enabled());
    vsu.write(4, 0xea);
    assert_eq!(vsu.state().waves[0][1], 0x2a);
}

#[test]
fn wave_steps_every_2048_minus_f_clocks() {
    let mut vsu = chip();
    set_frequency(&mut vsu, 0, 2000);
    vsu.write(register(0, 0), 0x80);
    quiet(&mut vsu, 47);
    assert_eq!(vsu.wave_sample(0), Some(0));
    quiet(&mut vsu, 1);
    assert_eq!(vsu.wave_sample(0), Some(1));
    quiet(&mut vsu, 48 * 31);
    assert_eq!(vsu.wave_sample(0), Some(0));
    // A restart returns to the first step and a full delay.
    quiet(&mut vsu, 48 * 3 + 20);
    vsu.write(register(0, 0), 0x80);
    quiet(&mut vsu, 47);
    assert_eq!(vsu.wave_sample(0), Some(0));
}

#[test]
fn automatic_stop_after_interval_plus_one_units() {
    let mut vsu = chip();
    vsu.write(register(1, 0), 0x80 | 0x20 | 2);
    quiet(&mut vsu, 3 * 19_200 - 1);
    assert!(vsu.any_enabled());
    quiet(&mut vsu, 1);
    assert!(!vsu.any_enabled());
}

#[test]
fn envelope_decays_reloads_and_holds() {
    let mut vsu = chip();
    let level = |vsu: &Vsu| vsu.state().channels[0].envelope;
    vsu.write(register(0, 4), 0x21); // initial 2, decay, two units a step
    vsu.write(register(0, 5), 3);
    vsu.write(register(0, 0), 0x80);
    assert_eq!(level(&vsu), 2);
    quiet(&mut vsu, 2 * 76_800 - 1);
    assert_eq!(level(&vsu), 2);
    quiet(&mut vsu, 1);
    assert_eq!(level(&vsu), 1);
    quiet(&mut vsu, 2 * 76_800);
    assert_eq!(level(&vsu), 0);
    quiet(&mut vsu, 2 * 76_800);
    assert_eq!(level(&vsu), 2);
    // Without repeat a growing envelope stays at 15.
    vsu.write(register(0, 4), 0xe8);
    vsu.write(register(0, 5), 1);
    quiet(&mut vsu, 5 * 76_800);
    assert_eq!(level(&vsu), 15);
}

#[test]
fn sweep_applies_at_the_end_of_a_frame() {
    let mut vsu = chip();
    let frequency = |vsu: &Vsu| vsu.state().channels[4].frequency;
    set_frequency(&mut vsu, 4, 0x400);
    vsu.write(register(4, 5), 0x40);
    vsu.write(register(4, 7), 0x20 | 3); // two fast units, down, shift 3
    vsu.write(register(4, 0), 0x80);
    quiet(&mut vsu, 9_599);
    assert_eq!(frequency(&vsu), 0x400);
    quiet(&mut vsu, 1);
    assert_eq!(frequency(&vsu), 0x380);
    quiet(&mut vsu, 9_600);
    assert_eq!(frequency(&vsu), 0x380 - 0x70);
    assert_eq!(vsu.state().channels[4].written_frequency, 0x400);
}

#[test]
fn sweep_overflow_stops_even_when_disabled() {
    let mut vsu = chip();
    set_frequency(&mut vsu, 4, 0x600);
    vsu.write(register(4, 7), 8 | 1);
    vsu.write(register(4, 0), 0x80);
    assert!(!vsu.any_enabled());
    // The largest value that does not overflow plays on.
    vsu.write(register(4, 7), 8 | 2);
    vsu.write(register(4, 0), 0x80);
    assert!(vsu.any_enabled());
}

#[test]
fn a_shorter_interval_waits_for_the_running_frame() {
    let mut vsu = chip();
    set_frequency(&mut vsu, 4, 0x400);
    vsu.write(register(4, 5), 0x40);
    vsu.write(register(4, 7), 0x40 | 1);
    vsu.write(register(4, 0), 0x80);
    quiet(&mut vsu, 10_000);
    vsu.write(register(4, 7), 0x10 | 1);
    assert_eq!(vsu.state().sweep.frame, 4 * 4_800);
    vsu.write(register(4, 7), 0x30 | 1);
    assert_eq!(vsu.state().sweep.frame, 3 * 4_800);
}

#[test]
fn modulation_walks_the_table_from_the_written_frequency() {
    for repeat in [false, true] {
        let mut vsu = chip();
        for step in 0..32_u16 {
            vsu.write(0x280 + 4 * step, (step + 1).to_le_bytes()[0]);
        }
        vsu.write(0x280, 0xff);
        set_frequency(&mut vsu, 4, 0);
        vsu.write(register(4, 5), if repeat { 0x70 } else { 0x50 });
        vsu.write(register(4, 7), 0x10);
        vsu.write(register(4, 0), 0x80);
        quiet(&mut vsu, 4_800);
        // Zero minus one keeps eleven bits.
        assert_eq!(vsu.state().channels[4].frequency, 0x7ff);
        quiet(&mut vsu, 4_800);
        assert_eq!(vsu.state().channels[4].frequency, 2);
        quiet(&mut vsu, 30 * 4_800);
        assert_eq!(vsu.state().channels[4].frequency, 32);
        quiet(&mut vsu, 4_800);
        let expected = if repeat { 0x7ff } else { 32 };
        assert_eq!(vsu.state().channels[4].frequency, expected);
    }
}

#[test]
fn noise_sequences_have_the_documented_lengths() {
    let lengths = [32_767, 1_953, 254, 217, 73, 63, 42, 28];
    for (tap, length) in (0_u8..8).zip(lengths) {
        let mut vsu = chip();
        set_frequency(&mut vsu, 5, 2047);
        vsu.write(register(5, 5), tap << 4);
        vsu.write(register(5, 0), 0x80);
        // Some sequences are entered after a few samples.
        quiet(&mut vsu, 160);
        let start = vsu.state().noise;
        let mut count = 0;
        loop {
            quiet(&mut vsu, 10);
            count += 1;
            if vsu.state().noise == start {
                break;
            }
        }
        assert_eq!(count, length, "tap setting {tap}");
    }
}

#[test]
fn output_peaks_at_685() {
    let mut vsu = chip();
    for channel in 0..6 {
        vsu.write(register(channel, 1), 0xf0);
        vsu.write(register(channel, 4), 0xf0);
        vsu.write(register(channel, 6), 1);
        vsu.write(register(channel, 0), 0x80);
    }
    // The first noise bit after a restart is a one.
    set_frequency(&mut vsu, 5, 2047);
    vsu.write(register(5, 0), 0x80);
    quiet(&mut vsu, 10);
    assert_eq!(vsu.output(), [685, 0]);
    vsu.write(0x580, 1);
    assert_eq!(vsu.output(), [0, 0]);
}

#[test]
fn a_wave_number_without_a_table_is_silent_and_active() {
    let mut vsu = chip();
    vsu.write(register(0, 1), 0xff);
    vsu.write(register(0, 4), 0xf0);
    vsu.write(register(0, 6), 5);
    vsu.write(register(0, 0), 0x80);
    assert_eq!(vsu.output(), [0, 0]);
    assert!(vsu.any_enabled());
}

#[test]
fn samples_do_not_depend_on_the_split() {
    fn record(splits: &[u32]) -> (Vec<[u16; 2]>, VsuState) {
        let mut vsu = chip();
        for step in 0..32_u16 {
            vsu.write(0x280 + 4 * step, (step * 7).to_le_bytes()[0]);
        }
        for channel in 0..6 {
            set_frequency(&mut vsu, channel, 1500 + 90 * channel);
            vsu.write(register(channel, 1), 0xc7);
            vsu.write(register(channel, 4), 0x90);
            vsu.write(register(channel, 5), 0x73);
        }
        vsu.write(register(4, 7), 0x10);
        for channel in 0..6 {
            let control = if channel == 1 { 0xa1 } else { 0x80 };
            vsu.write(register(channel, 0), control);
        }
        let mut samples = Vec::new();
        let mut left = 240_000;
        for &split in splits.iter().cycle() {
            let clocks = split.min(left);
            vsu.run(clocks, |sample| samples.push(sample));
            left -= clocks;
            if left == 0 {
                break;
            }
        }
        (samples, *vsu.state())
    }
    let whole = record(&[240_000]);
    assert_eq!(whole.0.len(), 2_000);
    assert!(whole.0.iter().any(|sample| sample[0] != sample[1]));
    assert_eq!(whole, record(&[1, 7, 119, 4_801, 13]));
}
