// SPDX-License-Identifier: MPL-2.0
//! Digital envelope and integration across asynchronous deadlines.

use alloc::vec::Vec;

use super::*;

const TONE: &[u8] = &[
    0x86, 0x60, 0x97, 2, // write high while both pins are inputs
    0x97, 0, // enable both outputs
    0x86, 0x40, 0x97, 2, // release gate, keep waveform high
    0x86, 0, 0x97, 2, // waveform low
    0x86, 0x40, 0x97, 2, // waveform high again
];

const ON: u64 = 10 * E_TICKS - CLOCK_TICKS;
const RELEASE: u64 = 15 * E_TICKS - CLOCK_TICKS;
const FIRST_STEP: u64 = FULL_GAIN * 100 / 101;

#[test]
fn sound_follows_driven_pins_and_wave_edges_do_not_restart_decay() {
    for part in PARTS {
        let mut b = board(part, TONE);
        run(&mut b, ON);
        assert_eq!(b.sound().gain(), 0);
        run(&mut b, ON + 1);
        assert_eq!(b.sound().level(), FULL_GAIN);
        run(&mut b, RELEASE);
        assert_eq!(b.sound().level(), FULL_GAIN);
        run(&mut b, RELEASE + 1);
        assert_eq!(b.sound().level(), FIRST_STEP);
        run(&mut b, 20 * E_TICKS);
        assert_eq!(b.sound().level(), 0);
        assert_eq!(b.sound().gain(), FIRST_STEP);
        run(&mut b, RELEASE + DECAY_TICKS);
        assert_eq!(b.sound().level(), FIRST_STEP);
        run(&mut b, RELEASE + DECAY_TICKS + 1);
        assert_eq!(b.sound().level(), FIRST_STEP * 100 / 101);
    }
}

#[test]
fn a_retrigger_on_the_decay_deadline_restores_full_gain_and_cancels_the_tail() {
    let mut sound = Sound::new();
    sound.drive(0, 0x60);
    sound.drive(1, 0x40);
    assert_eq!(sound.gain(), FIRST_STEP);
    let at = 1 + DECAY_TICKS;
    for sample in 1..=48 {
        assert!(sound.clock(sample * SAMPLE_TICKS).is_some());
    }
    assert_eq!(sound.next_event(), at);
    assert_eq!(sound.clock(at), None);
    sound.drive(at, 0x60);
    assert_eq!(sound.level(), FULL_GAIN);
    sound.drive(at + 1, 0x20);
    assert_eq!(sound.level(), 0);
    assert_eq!(sound.gain(), FULL_GAIN);
    for sample in 49..=96 {
        assert!(sound.clock(sample * SAMPLE_TICKS).is_some());
    }
    assert_eq!(sound.next_event(), 97 * SAMPLE_TICKS);
    assert_eq!(sound.gain(), FULL_GAIN);
}

#[test]
fn warm_reset_releases_the_audio_drivers_without_losing_sample_area() {
    let mut b = board(Mc6801U4, TONE);
    let cut = ON + 123;
    run(&mut b, cut);
    b.reset();
    assert_eq!(b.sound().level(), 0);
    assert_eq!(b.sound().gain(), FIRST_STEP);
    let mut samples = Vec::new();
    b.run_until(SAMPLE_TICKS + 1, |tick, output| {
        if let Output::Sample(sample) = output {
            samples.push((tick, sample));
        }
    })
    .unwrap();
    assert_eq!(samples, [(SAMPLE_TICKS, 123 * FULL_GAIN / SAMPLE_TICKS)]);
}

#[test]
fn sample_areas_include_partial_pulses_and_sub_dot_decay_edges() {
    assert_eq!(SAMPLE_TICKS, 551_250);
    assert_eq!(DECAY_TICKS, 26_460_000);
    let mut b = board(Hd6801V0P, TONE);
    let mut samples = Vec::new();
    b.run_until(50 * SAMPLE_TICKS, |tick, output| {
        if let Output::Sample(sample) = output {
            assert_eq!(
                tick,
                (u64::try_from(samples.len()).unwrap() + 1) * SAMPLE_TICKS
            );
            samples.push(sample);
        }
    })
    .unwrap();
    assert_eq!(samples.len(), 49);
    let first = FULL_GAIN * (RELEASE - ON) + FIRST_STEP * (SAMPLE_TICKS - RELEASE);
    assert_eq!(samples[0], first / SAMPLE_TICKS);
    let second = FIRST_STEP * (SAMPLE_TICKS - 5 * E_TICKS);
    assert_eq!(samples[1], second / SAMPLE_TICKS);
    assert_eq!(samples[2..48], [FIRST_STEP; 46]);
    let attenuated = FIRST_STEP * 100 / 101;
    let area = FIRST_STEP * RELEASE + attenuated * (SAMPLE_TICKS - RELEASE);
    assert_eq!(samples[48], area / SAMPLE_TICKS);
}

#[test]
fn irregular_cuts_and_clones_preserve_a_field_and_its_unfinished_sample() {
    assert_eq!(LINE_TICKS, 1_685_376);
    assert_eq!(FIELD_TICKS, 441_568_512);
    assert_eq!(FIELD_TICKS, 14_934 * E_TICKS);
    let end = FIELD_TICKS + 2 * SAMPLE_TICKS;
    let mut whole = board(Mc6801U4, TONE);
    let mut split = whole.clone();
    let mut expected = Vec::new();
    whole
        .run_until(end, |t, out| expected.push((t, out)))
        .unwrap();
    let mut actual = Vec::new();
    let fs = 217 * LINE_TICKS;
    for cut in [
        1,
        CLOCK_TICKS,
        ON,
        RELEASE + 1,
        SAMPLE_TICKS,
        RELEASE + DECAY_TICKS,
        25 * LINE_TICKS + 87 * DOT_TICKS,
        fs + 1,
        fs + IRQ_TICKS,
        FIELD_TICKS,
        FIELD_TICKS + 1,
        end,
    ] {
        let mut resumed = split.clone();
        resumed
            .run_until(cut, |t, out| actual.push((t, out)))
            .unwrap();
        split = resumed;
    }
    assert_eq!(actual, expected);
    assert!(whole == split);
    let mut gain = FIRST_STEP;
    for _ in 0..(end - RELEASE) / DECAY_TICKS {
        gain = gain * 100 / 101;
    }
    assert_eq!(whole.sound().level(), gain);
}
