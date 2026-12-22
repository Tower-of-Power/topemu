// SPDX-License-Identifier: MPL-2.0
extern crate std;

use self::std::vec::Vec;
use crate::{Ym2151, dac_word, envelope::Stage};
use top_state::{Pod, Put};

fn write(chip: &mut Ym2151, register: u8, data: u8) {
    chip.write(0, register);
    chip.write(1, data);
}

fn frames(chip: &mut Ym2151, clocks: u64) -> Vec<[i16; 2]> {
    let mut samples = Vec::new();
    chip.advance(clocks, |sample| samples.push(sample));
    samples
}

#[test]
fn ports_reset_and_timer_flags() {
    let mut chip = Ym2151::default();
    assert_eq!(chip.read(0), 255);
    assert_eq!(chip.read(1), 0);
    write(&mut chip, 0x10, 255);
    write(&mut chip, 0x11, 3);
    write(&mut chip, 0x12, 255);
    write(&mut chip, 0x14, 0x0f);
    chip.advance(63, |_| {});
    assert_eq!(chip.read(1), 0);
    chip.advance(1, |_| {});
    assert_eq!(chip.read(1), 1);
    chip.advance(960, |_| {});
    assert_eq!(chip.read(1), 3);
    write(&mut chip, 0x14, 0x10);
    assert_eq!(chip.read(1), 2);
    assert!(chip.irq_asserted());
    chip.write(0, 0x1b);
    chip.reset();
    assert!(!chip.irq_asserted());
    assert_eq!(chip.ct(), 0);
    chip.write(1, 0x80);
    assert_eq!(chip.ct(), 2);
}

#[test]
fn timer_control_keeps_deadline_and_reload_writes_apply_after_expiry() {
    let mut chip = Ym2151::default();
    write(&mut chip, 0x10, 255);
    write(&mut chip, 0x11, 3);
    write(&mut chip, 0x14, 1);
    chip.advance(31, |_| {});
    write(&mut chip, 0x11, 2);
    write(&mut chip, 0x14, 5);
    chip.advance(33, |_| {});
    assert_eq!(chip.read(1), 1);
    write(&mut chip, 0x14, 0x15);
    chip.advance(127, |_| {});
    assert_eq!(chip.read(1), 0);
    chip.advance(1, |_| {});
    assert_eq!(chip.read(1), 1);
}

#[test]
fn csm_timer_boundary_and_manual_key_overlap() {
    let mut chip = Ym2151::default();
    write(&mut chip, 0x08, 8);
    write(&mut chip, 0x10, 255);
    write(&mut chip, 0x11, 3);
    write(&mut chip, 0x14, 0x81);
    chip.advance(64, |_| {});
    assert_eq!(chip.read(1), 0);
    let [m1, m2, ..] = chip.channels[0].operators;
    assert_eq!(m1.phase, 10_368);
    assert_eq!(m2.phase, 0);
    assert_eq!(m2.stage, Stage::Attack);
    chip.advance(64, |_| {});
    assert_eq!(chip.channels[0].operators[1].phase, 10_368);
    write(&mut chip, 0x14, 1);
    chip.advance(64, |_| {});
    assert_eq!(chip.channels[0].operators[1].stage, Stage::Release);
    assert_eq!(chip.channels[0].operators[0].stage, Stage::Attack);
}

#[test]
fn left_only_carrier_and_delayed_m1() {
    let mut chip = Ym2151::default();
    write(&mut chip, 0x20, 0x47);
    write(&mut chip, 0x80, 31);
    write(&mut chip, 0x08, 8);
    assert_eq!(chip.channels[0].operators[0].level, 0);
    assert!(frames(&mut chip, 63).is_empty());
    assert_eq!(frames(&mut chip, 1), [[0, 0]]);
    assert_eq!(frames(&mut chip, 64), [[25, 0]]);
    write(&mut chip, 0x20, 0x87);
    assert_eq!(frames(&mut chip, 64), [[0, 25]]);
}

#[test]
fn channel_seven_noise_uses_prior_bit_and_aliases_rates_30_and_31() {
    let mut chip = Ym2151::default();
    write(&mut chip, 0x27, 0xc7);
    write(&mut chip, 0x9f, 31);
    write(&mut chip, 0x08, 0x47);
    write(&mut chip, 0x0f, 0x9e);
    let mut alias = chip;
    write(&mut alias, 0x0f, 0x9f);
    assert_eq!(frames(&mut chip, 128), [[-2046; 2], [2046; 2]]);
    assert_eq!(frames(&mut alias, 128), [[-2046; 2], [2046; 2]]);
    assert_eq!(chip.noise_history, alias.noise_history);
}

#[test]
fn lfo_hold_preserves_dividers_and_restarts_at_phase_zero() {
    let mut chip = Ym2151::default();
    write(&mut chip, 0x18, 0xff);
    write(&mut chip, 0x19, 127);
    chip.advance(17 * 64, |_| {});
    assert_eq!(
        (chip.lfo.phase, chip.lfo.frames, chip.lfo.fraction),
        (3, 1, 14)
    );
    write(&mut chip, 1, 2);
    chip.advance(64, |_| {});
    assert_eq!(
        (chip.lfo.phase, chip.lfo.frames, chip.lfo.fraction),
        (0, 1, 14)
    );
    assert_eq!(chip.lfo.am, 253);
    write(&mut chip, 1, 0);
    chip.advance(7 * 64, |_| {});
    assert_eq!(
        (chip.lfo.phase, chip.lfo.frames, chip.lfo.fraction),
        (2, 0, 13)
    );
}

#[test]
fn dac_encoding_uses_signed_shift_and_smallest_exponent() {
    assert_eq!(dac_word(0), 0x3000);
    assert_eq!(dac_word(-512), 0x2000);
    assert_eq!(dac_word(513), 0x5800);
    assert_eq!(dac_word(-513), 0x47f8);
    assert_eq!(dac_word(i16::MAX), 0xfff8);
    assert_eq!(dac_word(i16::MIN), 0xe000);
}

#[derive(Default)]
struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn save_restore_mid_frame_with_active_timers_and_noise() {
    let mut chip = Ym2151::default();
    for (register, value) in [
        (0x27, 0xc7),
        (0x9f, 31),
        (0xff, 15),
        (0x08, 0x47),
        (0x0f, 0x9f),
        (0x18, 0xff),
        (0x19, 127),
        (0x1b, 3),
        (0xbf, 128),
        (0x10, 255),
        (0x11, 2),
        (0x12, 255),
        (0x14, 0x8f),
    ] {
        write(&mut chip, register, value);
    }
    chip.advance(1061, |_| {});
    let mut wire = Wire::default();
    chip.put_file(&mut wire);
    let mut restored = Ym2151::default();
    restored.restore(&mut &wire.0[..]).unwrap();
    assert_eq!(chip, restored);

    let expected = frames(&mut chip, 2048);
    let mut actual = frames(&mut restored, 27);
    actual.extend(frames(&mut restored, 1000));
    actual.extend(frames(&mut restored, 1021));
    assert_eq!(actual, expected);
    assert_eq!(chip, restored);
}

#[test]
fn reject_invalid_snapshot_without_replacing_live_state() {
    let invalid = Ym2151 {
        frame_clocks: 64,
        ..Ym2151::default()
    };
    let mut wire = Wire::default();
    invalid.put_file(&mut wire);
    let mut chip = Ym2151::default();
    write(&mut chip, 0x1b, 0xc0);
    let previous = chip;
    assert!(chip.restore(&mut &wire.0[..]).is_err());
    assert_eq!(chip, previous);
}

#[test]
fn masked_listening_preserves_canonical_stereo_and_chip_state() {
    let mut plain = Ym2151::default();
    for (channel, pan) in [(0, 0x40), (1, 0x80)] {
        write(&mut plain, 0x20 + channel, pan | 7);
        write(&mut plain, 0x80 + channel, 31);
        write(&mut plain, 0x08, 8 | channel);
    }
    let mut monitored = plain;
    let canonical = frames(&mut plain, 128);
    let mut listening = Vec::new();
    monitored.advance_with_listening(128, 1, |sample, masked| {
        listening.push((sample, masked));
    });
    assert_eq!(listening, [(canonical[0], [0, 0]), (canonical[1], [25, 0])]);
    assert_eq!(canonical[1], [25, 25]);
    assert_eq!(plain, monitored);
}
