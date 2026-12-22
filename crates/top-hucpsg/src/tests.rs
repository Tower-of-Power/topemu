// SPDX-License-Identifier: MPL-2.0
//! Chip witnesses. Expected values are worked out from the numbered notes of
//! the crate header, not from the implementation.

extern crate alloc;

use alloc::vec::Vec;

use super::*;

const REVISIONS: [Revision; 2] = [Revision::HuC6280, Revision::HuC6280A];

fn chip(revision: Revision) -> Psg {
    let mut psg = Psg::new(revision, Psg::PATH);
    psg.write(1, 0xFF);
    psg
}

fn select(psg: &mut Psg, channel: u8) {
    psg.write(0, channel);
    psg.write(5, 0xFF);
}

fn frequency(psg: &mut Psg, value: u16) {
    let [low, high] = value.to_le_bytes();
    psg.write(2, low);
    psg.write(3, high);
}

fn load_wave(psg: &mut Psg, value: impl Fn(u8) -> u8) {
    for i in 0..32 {
        psg.write(6, value(i));
    }
}

fn run(psg: &mut Psg, ticks: u32) {
    for _ in 0..ticks {
        psg.tick();
    }
}

fn view(psg: &Psg, channel: usize) -> ChannelView {
    psg.channel(channel).unwrap()
}

#[test]
fn dda_holds_its_latch_apart_from_wave_ram() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 0);
    load_wave(&mut psg, |_| 3);
    // Preload while off.
    psg.write(4, 0x40);
    psg.write(6, 17);
    assert_eq!(view(&psg, 0).dda_latch, 17);
    assert_eq!(psg.level(), [0; 2], "a channel that is off adds nothing");
    psg.write(4, 0xDF);
    assert_eq!(psg.level(), [17 * 255; 2]);
    psg.write(6, 0xE9);
    assert_eq!(view(&psg, 0).sample, 9, "only five bits are stored");
    run(&mut psg, 5000);
    assert_eq!(view(&psg, 0).sample, 9, "DDA holds until the next write");
    assert_eq!(view(&psg, 0).wave_address, 0);
    assert_eq!(psg.wave(0).unwrap(), [3; 32]);
    // Leaving DDA keeps the latch, and wave writes do not touch it.
    psg.write(4, 0x9F);
    psg.write(6, 30);
    assert_eq!(view(&psg, 0).dda_latch, 9);
}

#[test]
fn attenuation_and_balance_follow_the_unit_sum() {
    let mut psg = chip(Revision::HuC6280);
    for channel in 0..6 {
        select(&mut psg, channel);
        psg.write(4, 0x40);
        psg.write(6, 31);
        psg.write(4, 0xDF);
    }
    assert_eq!(psg.level(), [47_430; 2]);
    assert_eq!(psg.channel_output(2), [31 * 255; 2]);
    assert_eq!(psg.level_masked(0b101), [2 * 31 * 255; 2]);
    select(&mut psg, 0);
    // Volume 30 is one unit (214); left balance 14 adds two more (151).
    psg.write(4, 0xDE);
    assert_eq!(psg.channel_output(0), [31 * 214; 2]);
    psg.write(5, 0xEF);
    assert_eq!(psg.channel_output(0), [31 * 151, 31 * 214]);
    // Right balance 0 is 30 units on its own: silent.
    psg.write(5, 0xF0);
    assert_eq!(psg.channel_output(0), [31 * 214, 0]);
    // Global left 14 adds two units to the left side only.
    psg.write(5, 0xFF);
    psg.write(1, 0xEF);
    assert_eq!(psg.channel_output(0), [31 * 151, 31 * 214]);
    // Volume 2 is 29 units (1); volume 1 is 30 units (0).
    psg.write(1, 0xFF);
    psg.write(4, 0xC2);
    assert_eq!(psg.channel_output(0), [31; 2]);
    psg.write(4, 0xC1);
    assert_eq!(psg.channel_output(0), [0; 2]);
}

#[test]
fn both_revisions_offset_the_dac() {
    for (revision, low, high) in [
        (Revision::HuC6280, 0, 47_430),
        (Revision::HuC6280A, -24_480, 22_950),
    ] {
        assert_eq!(revision.level_range(), (low, high));
        for (sample, expected) in [(0, low), (31, high)] {
            let mut psg = chip(revision);
            for channel in 0..6 {
                select(&mut psg, channel);
                psg.write(4, 0x40);
                psg.write(6, sample);
                psg.write(4, 0xDF);
            }
            assert_eq!(psg.level(), [expected; 2]);
        }
    }
}

#[test]
fn wave_writes_move_the_address_only_while_the_channel_is_off() {
    for revision in REVISIONS {
        let mut psg = chip(revision);
        select(&mut psg, 0);
        load_wave(&mut psg, |i| i);
        assert_eq!(view(&psg, 0).wave_address, 0, "32 writes wrap");
        assert!(psg.wave(0).unwrap().iter().copied().eq(0..32));
        psg.write(6, 7);
        assert_eq!(view(&psg, 0).wave_address, 1);
        frequency(&mut psg, 3);
        psg.write(4, 0x9F);
        assert_eq!(view(&psg, 0).counter, 3);
        assert_eq!(view(&psg, 0).wave_address, 1, "enabling does not advance");
        run(&mut psg, 2);
        assert_eq!(view(&psg, 0).wave_address, 1);
        run(&mut psg, 1);
        assert_eq!(view(&psg, 0).wave_address, 2);
        // A write while on replaces the current entry in place.
        psg.write(6, 29);
        assert_eq!(view(&psg, 0).wave_address, 2);
        assert_eq!(view(&psg, 0).sample, 29);
        // A frequency write waits for the next reload.
        run(&mut psg, 1);
        frequency(&mut psg, 10);
        assert_eq!(view(&psg, 0).counter, 2);
        run(&mut psg, 2);
        assert_eq!(view(&psg, 0).counter, 10);
        // DDA rewinds the address, on or off.
        psg.write(4, 0xDF);
        assert_eq!(view(&psg, 0).wave_address, 0);
    }
}

#[test]
fn frequency_zero_lasts_4096_ticks() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 0);
    psg.write(4, 0x9F);
    run(&mut psg, 4095);
    assert_eq!(view(&psg, 0).wave_address, 0);
    run(&mut psg, 1);
    assert_eq!(view(&psg, 0).wave_address, 1);
}

#[test]
fn channels_six_and_seven_and_low_noise_registers_change_nothing() {
    let mut psg = chip(Revision::HuC6280);
    let before = psg.s;
    for channel in [6, 7] {
        psg.write(0, channel);
        for register in 2..8 {
            psg.write(register, 0xFF);
        }
    }
    psg.write(0, 3);
    psg.write(7, 0xFF);
    psg.write(0, 0);
    for register in 10..16 {
        psg.write(register, 0xFF);
    }
    assert_eq!(psg.s, before);
    // Only the low four offset bits are decoded.
    psg.write(0xF1, 0x5A);
    assert_eq!(psg.global_volume(), 0x5A);
}

#[test]
fn noise_steps_the_lfsr_at_the_data_period() {
    for (data, period) in [(0x1E, 64), (0, 1984), (0x1F, 32)] {
        let mut psg = chip(Revision::HuC6280);
        select(&mut psg, 4);
        psg.write(7, 0x80 | data);
        // The power-on counter of 1 makes the first tick shift.
        run(&mut psg, 1);
        let noise = view(&psg, 4).noise.unwrap();
        assert_eq!((noise.lfsr, noise.output), (0x2_0000, true));
        run(&mut psg, period - 1);
        assert_eq!(view(&psg, 4).noise.unwrap().lfsr, 0x2_0000);
        run(&mut psg, 1);
        let noise = view(&psg, 4).noise.unwrap();
        assert_eq!((noise.lfsr, noise.output), (0x3_0000, false));
        run(&mut psg, period);
        assert_eq!(view(&psg, 4).noise.unwrap().lfsr, 0x3_8000);
    }
}

#[test]
fn noise_replaces_the_wave_and_freezes_its_cursor() {
    for revision in REVISIONS {
        let mut psg = chip(revision);
        select(&mut psg, 5);
        load_wave(&mut psg, |_| 12);
        frequency(&mut psg, 2);
        psg.write(4, 0x9F);
        psg.write(7, 0x9F);
        run(&mut psg, 1);
        assert_eq!(view(&psg, 5).sample, 31);
        run(&mut psg, 100);
        assert_eq!(view(&psg, 5).wave_address, 0);
        assert_eq!(view(&psg, 5).counter, 2);
        // DDA takes precedence over noise.
        psg.write(4, 0xDF);
        psg.write(6, 5);
        assert_eq!(view(&psg, 5).sample, 5);
        // The generator runs with the channel off.
        psg.write(4, 0);
        let before = view(&psg, 5).noise.unwrap().lfsr;
        run(&mut psg, 32);
        assert_ne!(view(&psg, 5).noise.unwrap().lfsr, before);
    }
}

#[test]
fn lfsr_sequence_repeats_after_131071_steps() {
    let mut noise = NoiseState::POWER_ON;
    noise.control = 0x1F;
    let mut steps = 0_u32;
    loop {
        noise.counter = 1;
        noise.tick(1);
        steps += 1;
        if noise.lfsr == LFSR_SEED {
            break;
        }
        assert!(steps < 200_000);
    }
    assert_eq!(steps, 131_071);
}

/// Channel 1 holds `value` everywhere; returns channel 0's period.
fn modulated(value: u8, ctl: u8, f0: u16) -> u32 {
    let mut psg = chip(Revision::HuC6280A);
    select(&mut psg, 1);
    load_wave(&mut psg, |_| value);
    psg.write(4, 0x9F);
    psg.write(9, ctl);
    select(&mut psg, 0);
    frequency(&mut psg, f0);
    psg.write(4, 0x9F);
    view(&psg, 0).counter
}

#[test]
fn lfo_shifts_the_signed_offset_and_wraps_at_twelve_bits() {
    assert_eq!(modulated(20, 0, 100), 100);
    assert_eq!(modulated(20, 1, 100), 104);
    assert_eq!(modulated(20, 2, 100), 116);
    assert_eq!(modulated(20, 3, 100), 164);
    assert_eq!(modulated(16, 3, 100), 100);
    assert_eq!(modulated(0, 3, 100), 3940);
    assert_eq!(modulated(15, 3, 4), 4084);
    assert_eq!(modulated(15, 1, 1), 4096);
}

#[test]
fn lfo_slows_channel_one_and_needs_it_on() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 1);
    frequency(&mut psg, 3);
    psg.write(8, 5);
    psg.write(9, 1);
    assert_eq!(view(&psg, 1).period, 15);
    psg.write(8, 0);
    assert_eq!(view(&psg, 1).period, 768);
    frequency(&mut psg, 0);
    assert_eq!(view(&psg, 1).period, 1_048_576);
    // Channel 1 is off: channel 0 is not modulated.
    select(&mut psg, 0);
    frequency(&mut psg, 100);
    assert_eq!(view(&psg, 0).period, 100);
    // Channel 1 stays audible while modulating.
    select(&mut psg, 1);
    load_wave(&mut psg, |_| 31);
    psg.write(4, 0x9F);
    assert_eq!(psg.channel_output(1), [31 * 255; 2]);
}

#[test]
fn channel_zero_reads_channel_one_before_it_advances() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 1);
    load_wave(&mut psg, |i| if i == 0 { 16 } else { 20 });
    frequency(&mut psg, 2);
    psg.write(8, 1);
    psg.write(9, 1);
    psg.write(4, 0x9F);
    select(&mut psg, 0);
    frequency(&mut psg, 2);
    psg.write(4, 0x9F);
    run(&mut psg, 2);
    assert_eq!(view(&psg, 1).wave_address, 1);
    assert_eq!(view(&psg, 0).counter, 2, "entry 0 was still current");
    run(&mut psg, 2);
    assert_eq!(view(&psg, 0).counter, 6);
}

#[test]
fn lfo_trigger_holds_and_releases_channel_one() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 1);
    load_wave(&mut psg, |i| i);
    frequency(&mut psg, 4);
    psg.write(8, 2);
    psg.write(9, 1);
    psg.write(4, 0x9F);
    run(&mut psg, 17);
    assert_eq!(view(&psg, 1).wave_address, 2);
    psg.write(9, 0x81);
    assert_eq!((view(&psg, 1).wave_address, view(&psg, 1).counter), (0, 8));
    run(&mut psg, 1000);
    assert_eq!((view(&psg, 1).wave_address, view(&psg, 1).counter), (0, 8));
    psg.write(9, 0x02);
    assert_eq!(view(&psg, 1).counter, 8);
    run(&mut psg, 8);
    assert_eq!(view(&psg, 1).wave_address, 1);
    // TRG with CTL = 0 does not hold.
    psg.write(9, 0x80);
    run(&mut psg, 8);
    assert_eq!(view(&psg, 1).wave_address, 2);
}

fn busy_chip() -> Psg {
    let mut psg = chip(Revision::HuC6280A);
    psg.write(8, 3);
    psg.write(9, 2);
    for (channel, f) in [(0, 37), (1, 5), (2, 1), (3, 0), (4, 90), (5, 4095)] {
        select(&mut psg, channel);
        load_wave(&mut psg, |i| (i * 7 + channel) & 31);
        frequency(&mut psg, f);
        psg.write(4, 0x80 | (20 + channel));
    }
    select(&mut psg, 4);
    psg.write(7, 0x9D);
    psg
}

#[test]
fn advance_equals_ticking() {
    let mut ticked = busy_chip();
    let mut advanced = busy_chip();
    let mut levels = Vec::new();
    let mut at = 0_u64;
    for chunk in [1_u32, 2, 63, 64, 500, 4096, 9999] {
        for _ in 0..chunk {
            ticked.tick();
        }
        advanced.advance(u64::from(chunk), |done, psg| {
            levels.push((at + done, psg.level()));
        });
        at += u64::from(chunk);
        assert_eq!(advanced.s, ticked.s);
        assert_eq!(advanced.wave.bytes(), ticked.wave.bytes());
    }
    // Every level change happens at a reported tick.
    let mut reference = busy_chip();
    let mut reported = levels.into_iter();
    let mut next = reported.next();
    let mut held = reference.level();
    for tick in 1..=at {
        reference.tick();
        if next.is_some_and(|(t, _)| t == tick) {
            held = next.unwrap().1;
            next = reported.next();
        }
        assert_eq!(reference.level(), held, "tick {tick}");
    }
}

#[test]
fn state_round_trips_and_continues_identically() {
    let mut source = busy_chip();
    run(&mut source, 12_345);
    let mut saved = PsgScalars::power_on(Revision::HuC6280A);
    source.save_scalars(&mut saved);
    Psg::validate(&saved, source.config()).unwrap();
    assert!(Psg::validate(&saved, &Revision::HuC6280.into()).is_err());

    let mut restored = Psg::new(Revision::HuC6280A, Psg::PATH);
    restored.load_scalars(&saved);
    restored.blocks_mut(|block| {
        assert!(block.write(0, source.wave.bytes()));
    });
    run(&mut source, 5000);
    run(&mut restored, 5000);
    assert_eq!(restored.s, source.s);
    assert_eq!(restored.level(), source.level());
}

#[test]
fn state_refuses_values_the_chip_cannot_hold() {
    let valid = busy_chip().s;
    let refuse = |change: fn(&mut PsgScalars)| {
        let mut s = valid;
        change(&mut s);
        assert!(
            Psg::validate(&s, &Revision::HuC6280A.into()).is_err(),
            "{s:?}"
        );
    };
    refuse(|s| s.select = 8);
    refuse(|s| s.lfo_control = 0x04);
    refuse(|s| s.channels[0].frequency = 0x1000);
    refuse(|s| s.channels[0].control |= 0x20);
    refuse(|s| s.channels[0].address = 32);
    refuse(|s| s.channels[0].dda = 32);
    refuse(|s| s.channels[0].counter = 0);
    refuse(|s| s.channels[0].counter = 1_048_577);
    refuse(|s| {
        s.channels[0].control = 0xC0;
        s.channels[0].address = 1;
    });
    refuse(|s| s.noise[0].lfsr = 0);
    refuse(|s| s.noise[0].lfsr = 1 << 18);
    refuse(|s| s.noise[1].counter = 0);
    refuse(|s| s.noise[1].counter = 1985);
    let psg = busy_chip();
    let mut wire = [0_u8; 192];
    let cut = top_time::Time::md(0);
    psg.validate_block_wire(psg.wave.id(), &wire, &psg.s, cut)
        .unwrap();
    wire[191] = 32;
    assert!(
        psg.validate_block_wire(psg.wave.id(), &wire, &psg.s, cut)
            .is_err()
    );
}

#[test]
fn reset_returns_to_power_on() {
    let mut psg = busy_chip();
    run(&mut psg, 100);
    psg.reset();
    assert_eq!(psg.s, PsgScalars::power_on(Revision::HuC6280A));
    assert!(psg.wave.bytes().iter().all(|&v| v == 0));
}

#[test]
fn wave_writes_report_their_block_offset() {
    let mut psg = chip(Revision::HuC6280);
    select(&mut psg, 2);
    assert_eq!(psg.write(6, 1), Some(64));
    assert_eq!(psg.write(6, 2), Some(65));
    assert_eq!(psg.write(2, 9), None);
    psg.write(4, 0x40);
    assert_eq!(psg.write(6, 3), None, "a DDA write leaves wave RAM alone");
}

#[test]
fn a_view_after_quiet_ticks_matches_ticking() {
    let mut psg = busy_chip();
    run(&mut psg, 1);
    let quiet = u64::from(psg.ticks_to_event()) - 1;
    let predicted: Vec<_> = (0..6).map(|c| psg.channel_after(c, quiet)).collect();
    run(&mut psg, u32::try_from(quiet).unwrap());
    assert_eq!(
        (0..6).map(|c| psg.channel(c)).collect::<Vec<_>>(),
        predicted
    );
}

#[test]
fn chunk_layout_is_locked() {
    top_state::file::assert_locked_layout(
        Psg::CHUNK,
        Psg::VERSION,
        top_state::file::layout::<PsgScalars>(),
    );
}

fn sound_box() -> Psg {
    Psg::with_config(
        PsgConfig {
            revision: Revision::HuC6280A,
            profile: Profile::SoundBox,
        },
        Psg::PATH,
    )
}

/// Note 20: doubled periods, a running counter under noise, and half units.
#[test]
fn sound_box_profile_doubles_periods_and_centres_in_half_units() {
    let mut psg = sound_box();
    for (register, data) in [(0, 4), (1, 0xFF), (2, 3), (5, 0xFF), (7, 0x9E), (4, 0x9F)] {
        psg.write(register, data);
    }
    let view = psg.channel(4).unwrap();
    assert_eq!((view.period, view.counter), (6, 6));
    for _ in 0..6 {
        psg.tick();
    }
    let view = psg.channel(4).unwrap();
    assert_eq!(view.wave_address, 1);
    // The noise counter took the first tick: 2 x 64 ticks, five of them run.
    assert_eq!(view.noise.unwrap().counter, 128 - 5);
    // The first noise sample is the seed's bit 0, level 31.
    assert_eq!(psg.channel_output(4), [31 * 255; 2]);
}

/// Note 20: `TRG` holds without depth, and a live modulation has a floor.
#[test]
fn sound_box_lfo_holds_at_depth_zero_and_floors_the_carrier() {
    let mut psg = sound_box();
    for (register, data) in [(0, 1), (2, 2), (4, 0x9F), (9, 0x80)] {
        psg.write(register, data);
    }
    for _ in 0..16 {
        psg.tick();
    }
    let view = psg.channel(1).unwrap();
    assert_eq!((view.wave_address, view.counter), (0, 4));
    // Channel 1 reads 0, so m = -16 and F = 17 leaves a period of 1 unit.
    for (register, data) in [(9, 1), (8, 1), (0, 0), (2, 17), (4, 0x9F)] {
        psg.write(register, data);
    }
    assert_eq!(psg.channel(0).unwrap().counter, SOUND_BOX_MIN_LFO_PERIOD);
}
