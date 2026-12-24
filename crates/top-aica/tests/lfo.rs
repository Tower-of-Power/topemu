// SPDX-License-Identifier: MPL-2.0
//! The low-frequency oscillator against the frequencies and depths of
//! §8.1.1.5 of the system architecture document.
use top_aica::SAMPLE_HZ;
use top_aica::lfo::{Lfo, samples_per_step};
use top_aica::play::Playback;
use top_aica::slot::SlotRegs;

fn slot(register: u16) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    slot.raw[7] = register;
    slot
}

/// The attenuation and the bend of 256 steps at the highest rate.
fn waves(register: u16) -> Vec<(u32, i32)> {
    let slot = slot(register | (31 << 10));
    let mut lfo = Lfo::START;
    (0..256)
        .map(|_| {
            let now = (lfo.attenuation(&slot), lfo.bend(&slot));
            lfo.step(&slot);
            now
        })
        .collect()
}

#[test]
fn the_rates_give_the_documented_frequencies() {
    let hertz = [
        0.17, 0.19, 0.23, 0.27, 0.34, 0.39, 0.45, 0.55, 0.68, 0.78, 0.92, 1.10, 1.39, 1.60, 1.87,
        2.27, 2.87, 3.31, 3.92, 4.79, 6.15, 7.18, 8.6, 10.8, 14.4, 17.2, 21.5, 28.7, 43.1, 57.4,
        86.1, 172.3,
    ];
    for (rate, wanted) in (0..).zip(hertz) {
        let got = f64::from(SAMPLE_HZ) / 256.0 / f64::from(samples_per_step(rate));
        assert!((got / wanted - 1.0).abs() < 0.025, "{rate}: {got}");
    }
}

#[test]
fn a_rate_waits_its_samples_and_the_reset_bit_holds() {
    let mut lfo = Lfo::START;
    // Rate 28, four samples; rising wave at full depth.
    let slow = slot((28 << 10) | 7);
    let seen = [(); 9].map(|()| {
        lfo.step(&slow);
        lfo.attenuation(&slow)
    });
    assert_eq!(seen, [0, 0, 0, 1, 1, 1, 1, 2, 2]);
    let held = slot((1 << 15) | (31 << 10) | 7);
    for _ in 0..3 {
        lfo.step(&held);
    }
    assert_eq!(lfo, Lfo::START);
}

#[test]
fn the_attenuation_waves_have_their_shape_and_depth() {
    let at = |wave: u16, depth: u16| -> Vec<u32> {
        let register = (wave << 3) | depth;
        waves(register).into_iter().map(|(wave, _)| wave).collect()
    };
    assert_eq!(at(0, 7), (0..256).collect::<Vec<_>>());
    let square = at(1, 7);
    assert_eq!((square[127], square[128]), (0, 255));
    let triangle = at(2, 7);
    assert_eq!([0, 127, 128, 255].map(|i| triangle[i]), [0, 254, 254, 0]);
    // 24 dB at depth 7, and half of it for each step: 0.4 dB at depth 1.
    for (depth, decibel) in (1..=7).zip([0.4, 0.8, 1.5, 3.0, 6.0, 12.0, 24.0]) {
        let most = f64::from(at(1, depth)[255]) * 6.0 / 64.0;
        assert!((most - decibel).abs() < 0.15, "{depth}: {most} dB");
    }
    assert!(at(1, 0).iter().all(|wave| *wave == 0));
}

#[test]
fn the_pitch_waves_have_their_shape_and_depth() {
    let at = |wave: u16, depth: u16| -> Vec<i32> {
        let register = (wave << 8) | (depth << 5);
        waves(register).into_iter().map(|(_, bend)| bend).collect()
    };
    let rising = at(0, 7);
    assert_eq!([0, 127, 128, 255].map(|i| rising[i]), [0, 127, -128, -1]);
    let triangle = at(2, 7);
    assert_eq!(
        [0, 63, 64, 191, 192, 255].map(|i| triangle[i]),
        [0, 126, 127, -127, -128, -2]
    );
    let cents = |bend: i32| 1200.0 * (1.0 + f64::from(bend) / 1024.0).log2();
    let depths = [
        (3, 2),
        (7, 5),
        (14, 12),
        (27, 25),
        (55, 52),
        (112, 103),
        (231, 202),
    ];
    for (depth, (down, up)) in (1..=7).zip(depths) {
        let square = at(1, depth);
        let (high, low) = (cents(square[0]), cents(square[255]));
        assert!((high - f64::from(up)).abs() < 1.0, "{depth}: {high}");
        assert!((low + f64::from(down)).abs() < 1.0, "{depth}: {low}");
    }
}

#[test]
fn the_bend_multiplies_the_pitch() {
    let mut slot = slot(0);
    slot.raw[0] = 1 << 7;
    slot.raw[3] = 0xFFFF;
    // One and a half samples; 1/8 less is 1.3125, or 21 samples in 16 steps.
    slot.raw[6] = 512;
    let memory = vec![0; 256];
    let mut play = Playback::start(&slot, &memory);
    for _ in 0..16 {
        play.step_bent(&slot, &memory, -128);
    }
    assert_eq!(play.position(), 21);
}
