// SPDX-License-Identifier: MPL-2.0
//! Two-port register-trace fixture for the T6W28 (crates/top-psg/src/t6w28.rs).
//!
//! The expectations come from the spec's fixture proposal and quirks 1–8.
//! Latch scope, the shared selection, the noise reseed, the visit cadence and
//! the noise polynomial are single-source (ares) and tagged as such. A green
//! test here means "agrees with the spec baseline", not "measured on silicon".
#![allow(
    clippy::cast_possible_truncation,
    reason = "fixture values are bounded by construction"
)]
use top_psg::t6w28::{LEVELS_Q24, Port, T6w28, T6w28State};
use top_state::{Pod, Put, StateError, Stateful};

use Port::{Left, Right};

/// Who drives a beat. Both CPUs reach the same two ports (quirk 8), so the
/// chip ignores it. The trace keeps it so the fixture reads like the bus.
#[derive(Clone, Copy, Debug)]
enum Bus {
    Tlcs,
    Z80,
}

struct Beat {
    bus: Bus,
    port: Port,
    byte: u8,
}

const fn beat(bus: Bus, port: Port, byte: u8) -> Beat {
    Beat { bus, port, byte }
}

fn play(chip: &mut T6w28, trace: &[Beat]) {
    for b in trace {
        // The bus source carries no chip state; it only labels the trace.
        let _ = b.bus;
        chip.write(b.port, b.byte);
    }
}

fn visits(chip: &mut T6w28, n: usize) {
    for _ in 0..n {
        chip.visit();
    }
}

/// Visit numbers (1-based from the call) at which `watch` changed value.
fn changes<T: PartialEq + Copy>(
    chip: &mut T6w28,
    total: usize,
    watch: impl Fn(&T6w28) -> T,
) -> Vec<usize> {
    let mut last = watch(chip);
    let mut at = Vec::new();
    for visit in 1..=total {
        chip.visit();
        let now = watch(chip);
        if now != last {
            at.push(visit);
            last = now;
        }
    }
    at
}

fn gaps(points: &[usize]) -> Vec<usize> {
    points.windows(2).map(|w| w[1] - w[0]).collect()
}

#[test]
fn cold_image_is_quiet_and_deterministic() {
    let chip = T6w28::power_on();
    assert_eq!(chip.selection(), 0);
    assert_eq!(chip.tone_periods(), [0; 3]);
    assert_eq!(chip.noise_period(), 0);
    assert_eq!(chip.noise_control(), 0);
    assert_eq!(chip.attenuation(Left), [15; 4]);
    assert_eq!(chip.attenuation(Right), [15; 4]);
    assert_eq!(chip.lfsr(), 0x4000);
    assert_eq!(chip.gates(), [false; 4]);
    assert_eq!(chip.countdowns(), ([0; 3], 0));
    assert!(!chip.noise_clock());
    assert_eq!(chip.sum_q24(Left) + chip.sum_q24(Right), 0);
    let mut chip = chip;
    chip.write(Left, 0xc3);
    chip.reset();
    assert_eq!(chip, T6w28::power_on());
}

/// Spec fixture 1: port ownership of the tone and noise periods.
#[test]
fn trace_port_ownership_and_shared_selection() {
    let mut chip = T6w28::power_on();
    play(
        &mut chip,
        &[
            beat(Bus::Tlcs, Left, 0xc3),
            beat(Bus::Tlcs, Right, 0x12),
            beat(Bus::Tlcs, Left, 0x05),
        ],
    );
    assert_eq!(chip.tone_periods(), [0, 0, 0x053]); // single-source (ares)
    assert_eq!(chip.noise_period(), 0x120);
    assert_eq!(chip.selection(), 4);

    // An unused right slot still replaces the common selection.
    play(
        &mut chip,
        &[beat(Bus::Z80, Right, 0xa5), beat(Bus::Z80, Left, 0x02)],
    );
    assert_eq!(chip.selection(), 2);
    assert_eq!(chip.tone_periods(), [0, 0x020, 0x053]);
    assert_eq!(chip.noise_period(), 0x120);
}

#[test]
fn unused_slots_change_only_the_selection() {
    let mut chip = T6w28::power_on();
    let before = chip;
    // Right selections 0, 2 and left selection 6 own nothing.
    for (port, byte, selection) in [
        (Right, 0x8f, 0),
        (Right, 0xaf, 2),
        (Left, 0xef, 6),
        (Right, 0xcf, 4),
    ] {
        chip.write(port, byte);
        assert_eq!(chip.selection(), selection);
        if byte != 0xcf {
            assert_eq!(chip.tone_periods(), before.tone_periods());
            assert_eq!(chip.noise_period(), 0);
            assert_eq!(chip.noise_control(), 0);
            assert_eq!(chip.lfsr(), 0x4000);
        }
    }
    assert_eq!(chip.noise_period(), 0x00f); // right selection 4 owns the noise period
    // A data byte on an unowned slot is ignored.
    chip.write(Left, 0xe0);
    chip.write(Left, 0x3f);
    assert_eq!(chip.tone_periods(), [0; 3]);
    chip.write(Right, 0xa0);
    chip.write(Right, 0x3f);
    assert_eq!(chip.tone_periods(), [0; 3]);
}

#[test]
fn period_bytes_replace_only_their_bits() {
    let mut chip = T6w28::power_on();
    chip.write(Left, 0x80 | 0x0a); // tone 0 low nibble
    chip.write(Left, 0x3f); // high six bits
    assert_eq!(chip.tone_periods()[0], 0x3fa);
    chip.write(Left, 0x85); // low nibble again, high bits stay
    assert_eq!(chip.tone_periods()[0], 0x3f5);
    chip.write(Left, 0x40 | 0x15); // bit 6 of a data byte is not part of the period
    assert_eq!(chip.tone_periods()[0], 0x155);
}

/// Spec fixture 2: attenuation banks and continuation bytes.
#[test]
fn trace_attenuation_banks_ignore_continuation_bytes() {
    let mut chip = T6w28::power_on();
    play(
        &mut chip,
        &[
            beat(Bus::Tlcs, Left, 0x93),
            beat(Bus::Tlcs, Right, 0x95),
            beat(Bus::Tlcs, Left, 0x07),
            beat(Bus::Tlcs, Right, 0x08),
        ],
    );
    assert_eq!(chip.attenuation(Left), [3, 15, 15, 15]);
    assert_eq!(chip.attenuation(Right), [5, 15, 15, 15]);
    play(
        &mut chip,
        &[beat(Bus::Z80, Left, 0xf1), beat(Bus::Z80, Right, 0xf2)],
    );
    assert_eq!(chip.attenuation(Left)[3], 1);
    assert_eq!(chip.attenuation(Right)[3], 2);
    // Every voice has its own code on each side.
    for (voice, select) in [0x90, 0xb0, 0xd0, 0xf0].into_iter().enumerate() {
        chip.write(Left, select | voice as u8);
        chip.write(Right, select | (15 - voice as u8));
    }
    assert_eq!(chip.attenuation(Left), [0, 1, 2, 3]);
    assert_eq!(chip.attenuation(Right), [15, 14, 13, 12]);
}

/// Spec fixture 3: noise control, reseed and the register sequences.
#[test]
fn trace_noise_control_and_reseed_rules() {
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe4); // white noise, rate 0
    assert_eq!((chip.noise_control(), chip.lfsr()), (4, 0x4000));
    // Run to a shift with a non-seed register.
    visits(&mut chip, 1);
    assert_ne!(chip.lfsr(), 0x4000);
    visits(&mut chip, 5);
    let held = chip;
    // The left latch of selection 6 and the right data byte leave it alone.
    play(
        &mut chip,
        &[beat(Bus::Tlcs, Left, 0xe0), beat(Bus::Tlcs, Right, 0x00)],
    );
    assert_eq!(chip.noise_control(), held.noise_control());
    assert_eq!(chip.lfsr(), held.lfsr());
    assert_eq!(chip.countdowns(), held.countdowns());
    // Repeating the right latch reseeds and keeps the timer and held gate.
    chip.write(Right, 0xe4);
    assert_eq!(chip.lfsr(), 0x4000);
    assert_eq!(chip.countdowns(), held.countdowns());
    assert_eq!(chip.noise_clock(), held.noise_clock());
    assert_eq!(chip.gates()[3], held.gates()[3]);
}

fn shift_values(chip: &mut T6w28, count: usize) -> Vec<u16> {
    let mut values = Vec::new();
    let mut last = chip.lfsr();
    while values.len() < count {
        chip.visit();
        if chip.lfsr() != last {
            last = chip.lfsr();
            values.push(last);
        }
    }
    values
}

#[test]
fn noise_register_sequences_from_the_seed() {
    // White: shifts 12–15 give $0004, $4002, $2001, $5000 (single-source ares).
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe4);
    let white = shift_values(&mut chip, 15);
    assert_eq!(white[0], 0x2000);
    assert_eq!(&white[11..15], &[0x0004, 0x4002, 0x2001, 0x5000]);
    // Periodic: the 15th shift returns to the seed.
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe0);
    let periodic = shift_values(&mut chip, 15);
    assert_eq!(periodic[13], 0x0001);
    assert_eq!(periodic[14], 0x4000);
    // The held gate is the inverse of the bit shifted out.
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe0);
    visits(&mut chip, 1);
    assert!(chip.gates()[3]); // old bit 0 was clear
}

#[test]
fn noise_fixed_rates_shift_every_34_66_and_130_visits() {
    for (rate, spacing) in [(0u8, 34), (1, 66), (2, 130)] {
        let mut chip = T6w28::power_on();
        chip.write(Right, 0xe0 | rate);
        let shifts = changes(&mut chip, 800, T6w28::lfsr);
        assert!(shifts.len() >= 5, "rate {rate}");
        assert_eq!(shifts[0], 1, "rate {rate} shifts on the first cold visit");
        assert!(gaps(&shifts).iter().all(|&g| g == spacing), "rate {rate}");
    }
}

#[test]
fn noise_rate_three_uses_the_right_port_period() {
    // Period 0 gives two visits, period 5 gives twelve (twice the value + 2).
    for (period, spacing) in [(0u16, 2usize), (5, 12), (1023, 2048)] {
        let mut chip = T6w28::power_on();
        chip.write(Right, 0xe3);
        chip.write(Right, 0xc0 | (period & 15) as u8);
        chip.write(Right, (period >> 4) as u8);
        assert_eq!(chip.noise_period(), period);
        let shifts = changes(&mut chip, spacing * 4 + 4, T6w28::lfsr);
        assert!(
            gaps(&shifts).iter().all(|&g| g == spacing),
            "period {period}"
        );
        assert!(shifts.len() >= 3);
    }
}

#[test]
fn live_noise_period_write_applies_at_the_next_reload() {
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe3);
    chip.write(Right, 0xc4); // period 4: ten visits per shift
    let first = changes(&mut chip.clone(), 40, T6w28::lfsr);
    assert!(gaps(&first).iter().all(|&g| g == 10));
    // Stop on a shift: the timer has just reloaded with 4.
    let mut last = chip.lfsr();
    loop {
        chip.visit();
        if chip.lfsr() != last {
            break;
        }
        last = chip.lfsr();
    }
    let countdown = chip.countdowns();
    assert_eq!(countdown.1, 4);
    chip.write(Right, 0xc9); // period 9
    assert_eq!(chip.countdowns(), countdown);
    let after = changes(&mut chip, 60, T6w28::lfsr);
    // The falling reload uses 9 already: 5 visits to it plus 10, then 20.
    assert_eq!(after[0], 15);
    assert_eq!(gaps(&after)[0], 20);
}

#[test]
fn noise_control_write_keeps_the_running_timer() {
    let mut chip = T6w28::power_on();
    chip.write(Right, 0xe0);
    visits(&mut chip, 10);
    let timer = chip.countdowns();
    chip.write(Right, 0xe2); // new rate, same running countdown
    assert_eq!(chip.countdowns(), timer);
    visits(&mut chip, 7);
    assert_eq!(chip.countdowns().1, 0); // the old 16-visit countdown expires first
}

#[test]
fn tone_toggles_every_period_plus_one_visits() {
    for period in [0u16, 1, 2, 63, 1023] {
        let mut chip = T6w28::power_on();
        chip.write(Left, 0x80 | (period & 15) as u8);
        chip.write(Left, (period >> 4) as u8);
        assert_eq!(chip.tone_periods()[0], period);
        let toggles = changes(&mut chip, (period as usize + 1) * 4 + 2, |c| c.gates()[0]);
        assert_eq!(
            toggles[0], 1,
            "period {period} flips on the first cold visit"
        );
        assert!(
            gaps(&toggles).iter().all(|&g| g == period as usize + 1),
            "period {period}"
        );
        assert!(toggles.len() >= 3, "period {period}");
    }
}

#[test]
fn live_tone_period_write_leaves_countdown_and_polarity() {
    let mut chip = T6w28::power_on();
    chip.write(Left, 0x8a); // period 10
    visits(&mut chip, 3);
    let (counters, _) = chip.countdowns();
    let gates = chip.gates();
    chip.write(Left, 0x83);
    assert_eq!(chip.countdowns().0, counters);
    assert_eq!(chip.gates(), gates);
    // The countdown that was already running (period 10) completes first.
    let mut flip = 0;
    while chip.gates()[0] == gates[0] {
        chip.visit();
        flip += 1;
    }
    assert_eq!(flip, counters[0] as usize + 1);
    // The reload at that flip used the new period 3.
    assert_eq!(chip.countdowns().0[0], 3);
}

#[test]
fn z80_and_tlcs_latch_and_data_share_one_selection() {
    let mut chip = T6w28::power_on();
    // A TLCS latch followed by a Z80 data byte completes one period.
    play(
        &mut chip,
        &[beat(Bus::Tlcs, Left, 0x82), beat(Bus::Z80, Left, 0x21)],
    );
    assert_eq!(chip.tone_periods()[0], 0x212);
    // A latch from either bus moves the selection for the other.
    play(
        &mut chip,
        &[beat(Bus::Z80, Left, 0xa1), beat(Bus::Tlcs, Left, 0x04)],
    );
    assert_eq!(chip.tone_periods()[1], 0x041);
}

#[test]
fn output_sum_follows_gates_and_attenuation() {
    let mut chip = T6w28::power_on();
    chip.write(Left, 0x90); // tone 0 loudest on the left
    chip.write(Right, 0x93); // tone 0 attenuation 3 on the right
    chip.visit(); // every tone and the noise gate rise on the first visit
    assert_eq!(chip.gates(), [true, true, true, true]);
    assert_eq!(chip.sum_q24(Left), LEVELS_Q24[0]);
    assert_eq!(chip.sum_q24(Right), LEVELS_Q24[3]);
    chip.write(Left, 0xb2);
    chip.write(Left, 0xd4);
    chip.write(Left, 0xf6);
    assert_eq!(
        chip.sum_q24(Left),
        LEVELS_Q24[0] + LEVELS_Q24[2] + LEVELS_Q24[4] + LEVELS_Q24[6]
    );
}

#[test]
fn attenuation_table_is_the_rounded_curve() {
    assert_eq!(LEVELS_Q24[0], 1 << 24);
    assert_eq!(LEVELS_Q24[15], 0);
    // Every third code halves the amplitude, up to the rounding of each entry.
    for index in 0..12 {
        assert!(LEVELS_Q24[index].abs_diff(2 * LEVELS_Q24[index + 3]) <= 1);
    }
    // Round-to-nearest of 2^(24 - i/3): cube the neighbours and compare.
    for (index, &level) in LEVELS_Q24[..15].iter().enumerate() {
        let a = u128::from(level);
        let target = 1u128 << (72 - index as u32);
        assert!((2 * a - 1).pow(3) < 8 * target, "code {index} too high");
        assert!(8 * target < (2 * a + 1).pow(3), "code {index} too low");
    }
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn busy_chip() -> T6w28 {
    let mut chip = T6w28::power_on();
    play(
        &mut chip,
        &[
            beat(Bus::Tlcs, Left, 0xc3),
            beat(Bus::Tlcs, Right, 0x12),
            beat(Bus::Tlcs, Left, 0x05),
            beat(Bus::Tlcs, Left, 0x90),
            beat(Bus::Tlcs, Right, 0x92),
            beat(Bus::Tlcs, Right, 0xe7),
        ],
    );
    visits(&mut chip, 777);
    chip
}

#[test]
fn state_round_trips_and_validates() {
    let chip = busy_chip();
    let scalars = *chip.state();
    assert_eq!(<T6w28 as Stateful>::CHUNK, *b"T6W8");
    assert_eq!(T6w28::PATH, *b"NPSG");
    assert_eq!(<T6w28 as Stateful>::VERSION, 1);
    let mut bytes = Bytes(Vec::new());
    scalars.put(&mut bytes);
    assert_eq!(bytes.0.len(), T6w28State::WIRE_LEN);
    let mut back = *T6w28::power_on().state();
    let mut slice = bytes.0.as_slice();
    back.get(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert_eq!(back, scalars);
    assert!(T6w28::validate(&back, &()).is_ok());
    let mut restored = T6w28::power_on();
    restored.load_scalars(&back);
    assert_eq!(restored, chip);
    // Restore continues the same trajectory.
    let (mut a, mut b) = (chip, restored);
    visits(&mut a, 500);
    visits(&mut b, 500);
    assert_eq!(a, b);
}

#[test]
fn state_rejects_out_of_range_scalars() {
    let mut bytes = Bytes(Vec::new());
    busy_chip().state().put(&mut bytes);
    // Wire offsets: selection 0, periods 1, noise period 7, attenuation 9
    // and 13, noise control 17, countdowns 18 and 24, lfsr 31.
    for (offset, patch) in [
        (0usize, &[8u8][..]),
        (1, &[4, 0]),
        (7, &[4, 0]),
        (9, &[16]),
        (13, &[16]),
        (17, &[8]),
        (18, &[4, 0]),
        (24, &[4, 0]),
        (31, &[0x80, 0]),
    ] {
        let mut tampered = bytes.0.clone();
        tampered[offset..offset + patch.len()].copy_from_slice(patch);
        let mut scalars = *T6w28::power_on().state();
        let decoded = scalars.get(&mut tampered.as_slice());
        let rejected = decoded.is_err() || T6w28::validate(&scalars, &()).is_err();
        assert!(rejected, "offset {offset} accepted");
    }
    let _ = StateError::InvalidScalar;
}
