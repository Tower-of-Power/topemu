// SPDX-License-Identifier: MPL-2.0
//! Expected values come from the data sheet's tables and the decibel formula.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::*;

const EN: u8 = CONTROL_ENABLE;
const C0: u8 = CONTROL_ZERO_DB;
const C32: u8 = CONTROL_MINUS_32_DB;

/// Control write, then data write: the order of the sheet's Figure 1.
fn set(chip: &mut Mb87078, channel: u8, switches: u8, code: u8) {
    chip.write(Register::Control, channel | switches);
    chip.write(Register::Data, code);
}

/// Unsigned integer of any size, least significant limb first.
fn times(limbs: &mut Vec<u64>, factor: u64) {
    let mut carry = 0u128;
    for limb in limbs.iter_mut() {
        let product = u128::from(*limb) * u128::from(factor) + carry;
        *limb = u64::try_from(product & u128::from(u64::MAX)).unwrap();
        carry = product >> 64;
    }
    if carry != 0 {
        limbs.push(u64::try_from(carry).unwrap());
    }
}

fn power(base: u64, exponent: u32) -> Vec<u64> {
    let mut value = vec![1];
    for _ in 0..exponent {
        times(&mut value, base);
    }
    value
}

fn at_most(a: &[u64], b: &[u64]) -> bool {
    (a.len(), a.iter().rev().collect::<Vec<_>>()) <= (b.len(), b.iter().rev().collect::<Vec<_>>())
}

/// Whether `gain` is 32768 × 10^(−steps/40) rounded to the nearest integer.
/// With t the gain: (2t − 1) / 2 ≤ 32768 × 10^(−steps/40) < (2t + 1) / 2.
/// Raised to the 40th power: (2t − 1)^40 × 10^steps ≤ 65536^40, and the same
/// with 2t + 1 is larger.
fn is_rounded_gain(gain: u16, steps: u32) -> bool {
    let limit = power(65536, 40);
    let bound = |odd: u64| {
        let mut value = power(odd, 40);
        for _ in 0..steps {
            times(&mut value, 10);
        }
        value
    };
    let twice = 2 * u64::from(gain);
    at_most(&bound(twice - 1), &limit) && !at_most(&bound(twice + 1), &limit)
}

#[test]
fn every_table_entry_is_the_rounded_decibel_value() {
    for (code, &gain) in (0u32..).zip(GAIN_TABLE.iter()) {
        assert!(is_rounded_gain(gain, 63 - code), "code {code}");
    }
    assert!(is_rounded_gain(MINUS_32_DB, 64));
    // The check itself rejects a neighbour.
    assert!(!is_rounded_gain(MINUS_32_DB + 1, 64));
    assert!(!is_rounded_gain(MINUS_32_DB - 1, 64));
}

#[test]
fn entries_six_decibels_apart_have_the_same_ratio() {
    // 10^(−6/20) = 0.501187…; each entry is within half a unit.
    for pair in 0..GAIN_TABLE.len() - 12 {
        let low = i64::from(GAIN_TABLE[pair]);
        let high = i64::from(GAIN_TABLE[pair + 12]);
        assert!(
            (low * 1_000_000 - high * 501_187).abs() <= 760_000,
            "{pair}"
        );
    }
}

#[test]
fn the_table_rises_to_unity() {
    assert!(GAIN_TABLE.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(GAIN_TABLE[63], UNITY);
    assert!(UNITY.is_power_of_two());
    assert!(MINUS_32_DB < GAIN_TABLE[0]);
}

#[test]
fn a_code_sets_the_gain_of_the_sheet_table() {
    let mut chip = Mb87078::new();
    // Rows of the sheet: 111111 = 0 dB, 111110 = −0.5 dB, 000000 = −31.5 dB.
    for (code, steps) in [(0x3f, 0), (0x3e, 1), (0x3d, 2), (0x37, 8), (0, 63)] {
        set(&mut chip, 0, EN, code);
        assert!(is_rounded_gain(chip.gain(Channel::Ch0), steps), "{code}");
    }
}

#[test]
fn priority_of_the_switches() {
    let mut chip = Mb87078::new();
    let cases = [
        (0, 0),
        (C0, 0),
        (C32, 0),
        (C0 | C32, 0),
        (EN, GAIN_TABLE[20]),
        (EN | C32, MINUS_32_DB),
        (EN | C0, UNITY),
        (EN | C0 | C32, MINUS_32_DB),
    ];
    for (switches, gain) in cases {
        set(&mut chip, 0, switches, 20);
        assert_eq!(chip.gain(Channel::Ch0), gain, "switches {switches:#x}");
    }
}

#[test]
fn reset_sets_every_channel_to_zero_db() {
    let mut chip = Mb87078::new();
    for channel in 0..4 {
        set(&mut chip, channel, 0, 0);
    }
    chip.reset();
    assert_eq!(chip, Mb87078::new());
    for channel in Channel::ALL {
        assert_eq!(chip.gain(channel), UNITY);
    }
    // Channel 0 is selected, code 111111 and EN only.
    assert_eq!(chip.read(Register::Data), 0xff);
    assert_eq!(chip.read(Register::Control), 0xc0 | EN);
    // A data write straight after reset keeps the channel enabled.
    chip.write(Register::Data, 10);
    assert_eq!(chip.gain(Channel::Ch0), GAIN_TABLE[10]);
}

#[test]
fn the_select_bits_choose_the_channel() {
    for (number, channel) in (0u8..).zip(Channel::ALL) {
        let mut chip = Mb87078::new();
        set(&mut chip, number, EN, 5);
        for other in Channel::ALL {
            let want = if other == channel {
                GAIN_TABLE[5]
            } else {
                UNITY
            };
            assert_eq!(chip.gain(other), want);
        }
    }
}

#[test]
fn switches_written_for_one_channel_leave_the_others_alone() {
    let mut chip = Mb87078::new();
    set(&mut chip, 0, EN | C32, 1);
    set(&mut chip, 1, 0, 2);
    set(&mut chip, 2, EN, 3);
    set(&mut chip, 3, EN | C0, 4);
    let all = |chip: &Mb87078| Channel::ALL.map(|channel| chip.gain(channel));
    assert_eq!(all(&chip), [MINUS_32_DB, 0, GAIN_TABLE[3], UNITY]);
    set(&mut chip, 1, EN, 2);
    assert_eq!(
        all(&chip),
        [MINUS_32_DB, GAIN_TABLE[2], GAIN_TABLE[3], UNITY]
    );
}

#[test]
fn a_control_write_acts_without_a_data_write() {
    let mut chip = Mb87078::new();
    set(&mut chip, 2, EN, 20);
    chip.write(Register::Control, 2);
    assert_eq!(chip.gain(Channel::Ch2), 0);
    assert_eq!(chip.read(Register::Control), 0xc0 | 2);
    // The code of the channel is still there when it is enabled again.
    chip.write(Register::Control, 2 | EN);
    assert_eq!(chip.gain(Channel::Ch2), GAIN_TABLE[20]);
    // The switches stay with later data writes.
    chip.write(Register::Control, 2 | EN | C32);
    chip.write(Register::Data, 30);
    assert_eq!(chip.gain(Channel::Ch2), MINUS_32_DB);
}

#[test]
fn read_back_of_both_registers() {
    let mut chip = Mb87078::new();
    set(&mut chip, 1, EN | C0, 0x15);
    set(&mut chip, 2, C32, 0x2a);
    assert_eq!(chip.read(Register::Data), 0xc0 | 0x2a);
    assert_eq!(chip.read(Register::Control), 0xc0 | C32 | 2);
    // Selecting a channel shows its code and the switches just written.
    chip.write(Register::Control, 1 | EN | C0);
    assert_eq!(chip.read(Register::Data), 0xc0 | 0x15);
    assert_eq!(chip.read(Register::Control), 0xc0 | EN | C0 | 1);
}

#[test]
fn bits_the_part_does_not_have() {
    let mut chip = Mb87078::new();
    // D5 of the control register and D6, D7 of both are ignored.
    chip.write(Register::Control, 0xe0 | EN | 3);
    chip.write(Register::Data, 0xc0);
    assert_eq!(chip.gain(Channel::Ch3), GAIN_TABLE[0]);
    assert_eq!(chip.read(Register::Data), 0xc0);
    // D5 reads low in the control register.
    assert_eq!(chip.read(Register::Control), 0xc0 | EN | 3);
}

#[test]
fn dsel_selects_the_register() {
    assert_eq!(Register::from_dsel(false), Register::Data);
    assert_eq!(Register::from_dsel(true), Register::Control);
}

#[test]
fn scaling_a_sample() {
    let mut chip = Mb87078::new();
    for sample in [i32::from(i16::MIN), -1, 0, 1, i32::from(i16::MAX)] {
        assert_eq!(chip.apply(Channel::Ch0, sample), sample);
    }
    // Extremes of the argument type do not overflow either.
    assert_eq!(chip.apply(Channel::Ch0, i32::MIN), i32::MIN);
    assert_eq!(chip.apply(Channel::Ch0, i32::MAX), i32::MAX);
    // −6 dB (code 51) is 16423 / 32768; the quotient is cut toward zero.
    set(&mut chip, 0, EN, 51);
    assert_eq!(chip.apply(Channel::Ch0, 32767), 16422);
    assert_eq!(chip.apply(Channel::Ch0, -32768), -16423);
    assert_eq!(chip.apply(Channel::Ch0, 1), 0);
    assert_eq!(chip.apply(Channel::Ch0, -1), 0);
    set(&mut chip, 0, 0, 51);
    assert_eq!(chip.apply(Channel::Ch0, i32::from(i16::MIN)), 0);
}

#[test]
fn state_round_trip_and_validation() {
    let mut chip = Mb87078::new();
    set(&mut chip, 1, EN | C32, 7);
    chip.write(Register::Control, 2 | C0);
    let mut saved = State::RESET;
    chip.save_scalars(&mut saved);
    assert!(Mb87078::validate(&saved, &()).is_ok());
    let mut other = Mb87078::new();
    other.load_scalars(&saved);
    assert_eq!(other, chip);

    let bad = [
        State { select: 4, ..saved },
        State {
            code: [0, 0, 0, 0x40],
            ..saved
        },
        State {
            switches: [0, 0x20, 0, 0],
            ..saved
        },
    ];
    for state in bad {
        assert!(Mb87078::validate(&state, &()).is_err(), "{state:?}");
    }
}

#[test]
fn state_survives_the_wire_format() {
    use top_state::{Pod, Put};

    struct Bytes(Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    let mut chip = Mb87078::new();
    set(&mut chip, 1, EN | C32, 7);
    set(&mut chip, 3, 0, 42);
    chip.write(Register::Control, 2 | C0);
    let mut saved = State::RESET;
    chip.save_scalars(&mut saved);

    let mut bytes = Bytes(Vec::new());
    saved.put(&mut bytes);
    assert_eq!(bytes.0.len(), State::WIRE_LEN);
    let mut restored = State::RESET;
    let mut source = bytes.0.as_slice();
    restored.get(&mut source).unwrap();
    assert!(source.is_empty());
    assert!(restored.valid());
    assert_eq!(restored, saved);
}
