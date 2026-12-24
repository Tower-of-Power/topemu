// SPDX-License-Identifier: MPL-2.0
//! The envelopes against the times that the system architecture document gives
//! in tables 8-5 and 8-14.
use top_aica::SAMPLE_HZ;
use top_aica::envelope::{ATTACK, Amplitude, DECAY_1, DECAY_2, Filter, RELEASE, effective_rate};
use top_aica::slot::SlotRegs;

/// Key rate scaling off.
const NO_SCALING: u16 = 0xF << 10;

fn slot(writes: &[(usize, u16)]) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    slot.raw[5] = NO_SCALING;
    for &(register, value) in writes {
        slot.raw[register] = value;
    }
    slot
}

/// Registers that give effective rate `rate` in the field at `shift` of
/// `register`. Scaling 0 adds the octave and the top frequency bit, so an odd
/// rate needs only that bit.
fn with_rate(rate: u16, register: usize, shift: u16) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    slot.raw[register] = (rate / 2) << shift;
    slot.raw[6] = (rate % 2) << 9;
    slot
}

fn close(samples: u32, wanted_ms: f64, tolerance: f64) {
    let ms = f64::from(samples) * 1000.0 / f64::from(SAMPLE_HZ);
    assert!(
        (ms / wanted_ms - 1.0).abs() < tolerance,
        "{ms} ms, not {wanted_ms} ms"
    );
}

#[test]
fn the_effective_rate_follows_the_formula() {
    // Scaling 3, octave -2, frequency bit 9, rate 10: (3 - 2) × 2 + 1 + 20.
    let scaled = slot(&[(5, 3 << 10), (6, (0xE << 11) | 0x200)]);
    assert_eq!(effective_rate(&scaled, 10), 23);
    let off = slot(&[(6, (0x7 << 11) | 0x200)]);
    assert_eq!(effective_rate(&off, 10), 20);
    // Outside the table.
    assert_eq!(effective_rate(&slot(&[(5, 0), (6, 8 << 11)]), 3), 0);
    assert_eq!(
        effective_rate(&slot(&[(5, 14 << 10), (6, 7 << 11)]), 31),
        63
    );
}

#[test]
fn a_release_takes_the_documented_time() {
    for (rate, ms) in [
        (16, 11_100.0),
        (32, 690.0),
        (33, 550.0),
        (34, 460.0),
        (35, 390.0),
        (40, 170.0),
        (60, 5.4),
        (63, 3.1),
    ] {
        let slot = with_rate(rate, 5, 0);
        let mut envelope = Amplitude::SILENT;
        envelope.key_on();
        let attack = slot_with_instant_attack();
        envelope.step(&attack, false);
        assert_eq!((envelope.level(), envelope.stage()), (0, DECAY_1));
        envelope.key_off();
        let mut samples = 0;
        while !envelope.finished() {
            envelope.step(&slot, false);
            samples += 1;
        }
        close(samples, ms, 0.03);
    }
}

/// Attack rate 31, everything else still, decay level 31.
fn slot_with_instant_attack() -> SlotRegs {
    slot(&[(4, 31), (5, NO_SCALING | (31 << 5))])
}

#[test]
fn an_attack_takes_the_documented_time() {
    for (rate, ms) in [(16, 760.0), (32, 47.0), (33, 38.0), (34, 31.0), (48, 3.0)] {
        let slot = with_rate(rate, 4, 0);
        let mut envelope = Amplitude::SILENT;
        envelope.key_on();
        let mut samples = 0;
        while envelope.level() != 0 {
            envelope.step(&slot, false);
            samples += 1;
        }
        close(samples, ms, 0.08);
    }
}

#[test]
fn rate_zero_does_not_move() {
    let slot = slot(&[]);
    let mut envelope = Amplitude::SILENT;
    envelope.key_on();
    for _ in 0..1000 {
        envelope.step(&slot, false);
    }
    assert_eq!((envelope.level(), envelope.stage()), (0x3FF, ATTACK));
}

#[test]
fn the_decay_level_separates_the_decays() {
    // Decay 1 at full rate to level 5, then decay 2 stands still.
    let slot = slot(&[(4, (31 << 6) | 31), (5, NO_SCALING | (5 << 5))]);
    let mut envelope = Amplitude::SILENT;
    envelope.key_on();
    for _ in 0..200 {
        envelope.step(&slot, false);
    }
    assert_eq!(envelope.stage(), DECAY_2);
    assert_eq!(envelope.level() >> 5, 5);
    envelope.key_off();
    assert_eq!(envelope.stage(), RELEASE);
}

#[test]
fn the_loop_start_link_ends_the_attack() {
    let mut slot = slot_with_instant_attack();
    slot.raw[5] |= 1 << 14;
    let mut envelope = Amplitude::SILENT;
    envelope.key_on();
    for _ in 0..10 {
        envelope.step(&slot, false);
    }
    assert_eq!((envelope.level(), envelope.stage()), (0, ATTACK));
    envelope.step(&slot, true);
    assert_eq!(envelope.stage(), DECAY_1);
}

#[test]
fn the_filter_takes_the_documented_time() {
    for (rate, ms) in [
        (16, 44_300.0),
        (32, 2760.0),
        (33, 2200.0),
        (34, 1840.0),
        (60, 22.0),
        (63, 12.0),
    ] {
        // The rate of the attack is the upper field of the first register.
        let mut slot = with_rate(rate, 16, 8);
        slot.raw[11] = 0x0008;
        slot.raw[12] = 0x1FF8;
        let mut envelope = Filter::RESET;
        envelope.key_on(&slot);
        let mut samples = 0;
        while envelope.stage() == ATTACK {
            envelope.step(&slot);
            samples += 1;
        }
        assert_eq!(envelope.level(), 0x1FF8);
        close(samples, ms, 0.04);
    }
}

#[test]
fn the_filter_visits_its_five_levels() {
    let levels = [0x100, 0x1800, 0x800, 0xC00, 0x10];
    let mut slot = slot(&[(16, (31 << 8) | 31), (17, (31 << 8) | 31)]);
    slot.raw[11..16].copy_from_slice(&levels);
    let mut envelope = Filter::RESET;
    envelope.key_on(&slot);
    assert_eq!(envelope.level(), levels[0]);
    let mut turns = Vec::new();
    for _ in 0..2000 {
        let stage = envelope.stage();
        envelope.step(&slot);
        if envelope.stage() != stage {
            turns.push(envelope.level());
        }
    }
    assert_eq!(turns, levels[1..3]);
    assert_eq!((envelope.stage(), envelope.level()), (DECAY_2, levels[3]));
    envelope.key_off();
    for _ in 0..2000 {
        envelope.step(&slot);
    }
    assert_eq!(envelope.level(), levels[4]);
}
