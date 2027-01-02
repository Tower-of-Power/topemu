// SPDX-License-Identifier: MPL-2.0
//! Generated vectors for the FM part, its clocks and the output pins.

use top_synth::fm::{EXPONENT, LOG_SINE};

use super::*;
use crate::fm::{Operator, Stage, Voice, tremolo, vibrato, waveform};

/// Output of one operator without loss.
const PEAK: i32 = 8168;
/// The negative half is the one's complement.
const TROUGH: i32 = !PEAK;
/// Output enables in register C0.
const A: u8 = 0x10;
const B: u8 = 0x20;
const C: u8 = 0x40;
const D: u8 = 0x80;
const TURN: u32 = 1 << 20;

/// Register offset of an operator, and of the channel with the given number.
fn operator_register(operator: u16) -> u16 {
    let index = operator % 18;
    operator / 18 * 0x100 + index / 6 * 8 + index % 6
}

fn channel_register(channel: u16) -> u16 {
    channel / 9 * 0x100 + channel % 9
}

/// Attack code 15, no decay, multiple 1, for one operator. The attack is instant
/// from key code 2 on, so from block 1.
fn operator(bench: &mut Bench, operator: u16, wave: u8) {
    let at = operator_register(operator);
    bench.fm(0x20 + at, 0x31);
    bench.fm(0x40 + at, 0);
    bench.fm(0x60 + at, 0xf0);
    bench.fm(0x80 + at, 0x0f);
    bench.fm(0xe0 + at, wave);
}

fn key(bench: &mut Bench, channel: u16, number: u16, block: u8, on: bool) {
    let at = channel_register(channel);
    let [high, low] = number.to_be_bytes();
    bench.fm(0xa0 + at, low);
    bench.fm(0xb0 + at, u8::from(on) << 5 | block << 2 | high);
}

/// A chip with the FM level at 0 dB and both operators of channel 0 ready.
fn pair(control: u8) -> Bench {
    let mut bench = Bench::new();
    bench.wave(0xf8, 0);
    operator(&mut bench, 0, 0);
    operator(&mut bench, 3, 0);
    bench.fm(0xc0, control);
    bench
}

/// Run one FM update and return the sums on outputs A to D.
fn step(bench: &mut Bench) -> [i32; 4] {
    let next = bench.chip.state.fm_updates() + 1;
    bench.run(next * FM_CLOCKS);
    bench.chip.state.synthesis.output
}

fn unit(bench: &Bench, operator: usize) -> Operator {
    bench.chip.state.synthesis.operators[operator]
}

/// A full-level sine at any phase, from the tables alone.
fn sine(phase: i32) -> i32 {
    let phase = phase.rem_euclid(1024);
    let quarter = phase % 256;
    let index = if phase & 256 == 0 {
        quarter
    } else {
        255 - quarter
    };
    let loss = LOG_SINE[usize::try_from(index).unwrap()];
    let value = (4 * i32::from(EXPONENT[usize::from(loss & 255)])) >> (loss >> 8);
    if phase < 512 { value } else { !value }
}

/// Keys that keep every kind of channel going, for the run comparisons.
pub(super) fn busy(bench: &mut Bench) {
    for (index, wave) in (0..36).zip((0..8).cycle()) {
        operator(bench, index, wave);
        bench.fm(0x20 + operator_register(index), 0xc2);
        bench.fm(0x60 + operator_register(index), 0x94);
        bench.fm(0x80 + operator_register(index), 0x42);
    }
    bench.fm(0x104, 0x09);
    for channel in 0..18 {
        bench.fm(0xc0 + channel_register(channel), 0xfb);
        key(bench, channel, 0x155 + 7 * channel, 4, true);
    }
    bench.fm(0xbd, 0xff);
}

// Clocks and pins.

#[test]
fn frames_hold_the_latest_of_192_updates_for_171_frames() {
    let mut bench = pair(C);
    // A square wave from the carrier, whose phase gains 32.0625 a clock.
    bench.fm(0x40, 0x3f);
    bench.fm(0x60, 0);
    bench.fm(0xe3, 6);
    key(&mut bench, 0, 513, 6, true);
    let gain = 513 << 6;
    let mut updates = 0;
    for frame in 1..=171_u32 {
        let time = u64::from(frame) * FRAME_CLOCKS;
        let sample = i32::from(bench.frames(1)[0].do0[0]);
        while u64::from(updates + 1) * FM_CLOCKS <= time {
            updates += 1;
        }
        let high = (updates * gain) % TURN < TURN / 2;
        assert_eq!(sample, if high { PEAK } else { TROUGH }, "{frame}");
    }
    assert_eq!(updates, 192);
    assert_eq!(bench.chip.now(), 192 * FM_CLOCKS);
    assert_eq!(unit(&bench, 3).phase, (192 * gain) % TURN);
}

#[test]
fn each_output_reaches_its_own_pin() {
    let frame = |enables: u8, level: u8| {
        let mut bench = pair(enables);
        bench.fm(0x60, 0);
        bench.fm(0xe3, 6);
        bench.wave(0xf8, level);
        key(&mut bench, 0, 1, 1, true);
        bench.frames(1)[0]
    };
    let peak = i16::try_from(PEAK).unwrap();
    for (enables, do0, do2) in [
        (0, [0, 0], [0, 0]),
        (A, [0, 0], [peak, 0]),
        (B, [0, 0], [0, peak]),
        (C, [peak, 0], [0, 0]),
        (D, [0, peak], [0, 0]),
    ] {
        let output = frame(enables, 0);
        assert_eq!((output.do0, output.do2), (do0, do2), "{enables:x}");
        assert_eq!(output.do1, [0; 2]);
    }
    let output = frame(A | B | C | D, 0o42);
    assert_eq!(output.do2, [peak / 2, peak / 4]);
    assert_eq!(output.do0, [peak; 2], "the mixer only acts on DO2");
    assert_eq!(frame(A, 0o07).do2, [0; 2]);
}

#[test]
fn fm_and_wave_add_before_the_pin_limits() {
    let mut bench = pair(A | B | 1);
    bench.sound(2, 0x2000, 1, 0, &[0x7f, 0xff]);
    bench.unison(1, 0);
    bench.wave(0xf9, 0);
    bench.fm(0xe0, 6);
    bench.fm(0xe3, 6);
    key(&mut bench, 0, 1, 1, true);
    let both = i16::try_from(2 * PEAK).unwrap();
    assert_eq!(bench.frames(1)[0].do2, [both + 0x1fff; 2]);
    bench.unison(3, 0);
    assert_eq!(bench.frames(1)[0].do2, [i16::MAX; 2]);
    bench.wave(0xf9, 0o77);
    assert_eq!(bench.frames(1)[0].do2, [both; 2]);
}

#[test]
fn a_slot_is_as_loud_as_an_operator_at_every_mixer_code() {
    // The stored sample is four times the operator.
    let stored = i16::try_from(4 * PEAK).unwrap();
    for code in 0..8 {
        let mixer = code << 3 | code;
        let mut slot = Bench::new();
        slot.sound(2, 0x2000, 1, 0, &stored.to_be_bytes());
        slot.unison(1, 0);
        slot.wave(0xf9, mixer);
        let mut operator = pair(A | B);
        operator.fm(0x60, 0);
        operator.fm(0xe3, 6);
        operator.wave(0xf8, mixer);
        key(&mut operator, 0, 1, 1, true);
        let frame = slot.frames(1)[0];
        assert_eq!(frame, operator.frames(1)[0], "code {code}");
        assert_eq!(frame.do2[0] == 0, code == 7);
    }
}

#[test]
fn board_sums_keep_every_half() {
    let frame = Frame {
        do0: [1, 10],
        do1: [200, 2_000],
        do2: [i16::MAX, i16::MIN],
    };
    assert_eq!(frame.sides(), [32_968, -30_758]);
    assert_eq!(frame.mono(), 2_210);
    assert_eq!(Frame::default().mono(), 0);
}

// Modes and latches.

#[test]
fn compatibility_mode_limits_writes_but_changes_nothing_else() {
    let mut bench = Bench::reset();
    bench.fm(0xe0, 7);
    bench.fm(0xc0, C | D);
    assert_eq!(unit(&bench, 0).wave, 3);
    let outputs = |bench: &Bench, channel: usize| bench.chip.state.synthesis.channels[channel];
    assert_eq!(outputs(&bench, 0).outputs, 3);
    bench.fm(0x105, 1);
    bench.fm(0xe0, 7);
    bench.fm(0x1f5, 5);
    bench.fm(0xc0, C | D);
    bench.fm(0x1c8, A);
    bench.fm(0x105, 0);
    assert_eq!([unit(&bench, 0).wave, unit(&bench, 35).wave], [7, 5]);
    assert_eq!(outputs(&bench, 0).outputs, 12);
    assert_eq!(outputs(&bench, 17).outputs, 1);
    assert_eq!(outputs(&bench, 16).outputs, 3, "never written");
}

#[test]
fn every_register_reaches_its_operator_and_channel() {
    for channel in 0..18 {
        let mut bench = Bench::new();
        let first = channel / 3 * 6 + channel % 3;
        operator(&mut bench, first, 6);
        operator(&mut bench, first + 3, 6);
        bench.fm(0xc0 + channel_register(channel), C | 1);
        key(&mut bench, channel, 1, 1, true);
        assert_eq!(step(&mut bench), [0, 0, 2 * PEAK, 0], "{channel}");
        let keyed = bench.chip.state.synthesis.operators.map(|o| o.keyed);
        let expected = [usize::from(first), usize::from(first + 3)];
        for (index, keyed) in keyed.into_iter().enumerate() {
            assert_eq!(keyed, expected.contains(&index), "{channel} {index}");
        }
    }
}

// Operators.

#[test]
fn waveforms_follow_their_shapes() {
    let at = |wave: u8| [0, 127, 128, 255, 256, 511, 512, 767, 1023].map(|p| waveform(wave, p));
    let low = Some((2137, false));
    let high = Some((0, false));
    let (minus_low, minus_high) = (Some((2137, true)), Some((0, true)));
    let middle = |phase: u32| waveform(0, phase);
    let (rise, next) = (middle(127), middle(128));
    // A doubled phase reaches the second entry of the table at its end.
    let (near, minus_near) = (Some((1731, false)), Some((1731, true)));
    assert_eq!(
        at(0),
        [
            low, rise, next, high, high, low, minus_low, minus_high, minus_low
        ]
    );
    assert_eq!(at(1), [low, rise, next, high, high, low, None, None, None]);
    assert_eq!(at(2), [low, rise, next, high, high, low, low, high, low]);
    assert_eq!(at(3), [low, rise, next, high, None, None, low, high, None]);
    assert_eq!(
        at(4),
        [
            low, high, high, near, minus_low, minus_near, None, None, None
        ]
    );
    assert_eq!(at(5), [low, high, high, near, low, near, None, None, None]);
    assert_eq!(
        at(6),
        [
            high, high, high, high, high, high, minus_high, minus_high, minus_high
        ]
    );
    let saw = |loss: u32, negative: bool| Some((8 * loss, negative));
    assert_eq!(
        at(7),
        [
            saw(0, false),
            saw(127, false),
            saw(128, false),
            saw(255, false),
            saw(256, false),
            saw(511, false),
            saw(511, true),
            saw(256, true),
            saw(0, true)
        ]
    );
}

fn voice() -> Voice {
    Voice {
        control: 1,
        level: 0,
        attack: 0,
        sustain: 0,
        number: 0x200,
        block: 4,
        code: 9,
    }
}

#[test]
fn pitch_follows_block_multiple_and_vibrato() {
    let gain = |control: u8, bend: i32| Voice { control, ..voice() }.step(bend);
    let base = 0x200 << 4;
    let halves = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
    for (code, halves) in (0..16).zip(halves) {
        assert_eq!(gain(code, 8), base * halves / 2, "{code}");
    }
    // The top three bits are 4, so the bend is 16 quarters of one number.
    assert_eq!(gain(0x41, 8), (0x200 + 4) << 4);
    assert_eq!(gain(0x41, -4), (0x200 - 2) << 4);
    let turn = |deep: bool| [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|n| vibrato(n << 10, deep));
    assert_eq!(turn(true), [8, 4, 0, -4, -8, -4, 0, 4, 8]);
    assert_eq!(turn(false), [4, 2, 0, -2, -4, -2, 0, 2, 4]);
    assert_eq!(vibrato(1_023, true), 8);
}

#[test]
fn losses_follow_level_key_scale_and_tremolo() {
    let loss = |level: u8, number: u16, block: u8| {
        Voice {
            level,
            number,
            block,
            ..voice()
        }
        .fixed_loss()
    };
    assert_eq!(loss(0x3f, 0x3ff, 7), 504);
    // 6, 3 and 1.5 dB per octave below the full 42, 21 and 10.5 dB.
    assert_eq!(
        [0xc0, 0x40, 0x80].map(|k| loss(k, 0x3ff, 7)),
        [448, 224, 112]
    );
    assert_eq!(
        [0xc0, 0x40, 0x80].map(|k| loss(k, 0x3ff, 6)),
        [384, 192, 96]
    );
    assert_eq!(loss(0xc0, 0x3ff, 0), 0);
    assert_eq!(loss(0xc0, 0x03f, 7), 0);
    let wave = |index: u64| (tremolo(index, false), tremolo(index, true));
    assert_eq!(wave(0), (0, 0));
    assert_eq!(wave(6_719), (13, 52));
    assert_eq!(wave(6_720), (13, 52));
    assert_eq!(wave(13_439), (0, 0));
    assert_eq!(wave(13_440 + 128), (0, 1));
}

#[test]
fn rates_use_the_key_code_or_a_quarter_of_it() {
    let rate = |control: u8, register: u8| Voice { control, ..voice() }.rate(register);
    assert_eq!([rate(0, 0), rate(0x10, 0xf0)], [0, 0]);
    assert_eq!([rate(0, 5), rate(0x10, 5)], [22, 29]);
    assert_eq!(rate(0x10, 15), 63);
}

#[test]
fn note_select_picks_the_last_bit_of_the_key_code() {
    for (select, number, steps) in [
        (0, 0x200, 20),
        (0, 0x100, 16),
        (0x40, 0x200, 16),
        (0x40, 0x100, 20),
    ] {
        let mut bench = pair(A);
        bench.fm(8, select);
        bench.fm(0x60, 0xfd);
        bench.fm(0x80, 0xff);
        key(&mut bench, 0, number, 0, true);
        // Rates 60 and 61 both halve the loss ten times.
        for _ in 0..10 {
            assert_ne!(unit(&bench, 0).level, 0);
            step(&mut bench);
        }
        assert_eq!(unit(&bench, 0).level, 0);
        // Rates 52 and 53 then differ over eight steps.
        for _ in 0..8 {
            step(&mut bench);
        }
        assert_eq!(unit(&bench, 0).level, steps, "{select:x} {number:x}");
    }
}

#[test]
fn envelope_runs_attack_decay_sustain_and_release() {
    let mut bench = pair(A | 1);
    // Attack rate 40, decay rate 52, held at 6 dB.
    bench.fm(0x20, 0x21);
    bench.fm(0x60, 0xad);
    bench.fm(0x80, 0x2f);
    key(&mut bench, 0, 1, 0, true);
    let mut last = 1023;
    while unit(&bench, 0).level > 0 {
        step(&mut bench);
        let level = unit(&bench, 0).level;
        assert!(level <= last);
        last = level;
        assert!(bench.chip.state.fm_updates() < 1_000);
    }
    assert_eq!(unit(&bench, 0).stage, Stage::Attack);
    for _ in 0..32 {
        step(&mut bench);
    }
    assert_eq!(
        (unit(&bench, 0).level, unit(&bench, 0).stage),
        (64, Stage::Decay)
    );
    for _ in 0..100 {
        step(&mut bench);
    }
    assert_eq!(
        (unit(&bench, 0).level, unit(&bench, 0).stage),
        (64, Stage::Sustain)
    );
    // Without the hold bit the release rate goes on during the sustain.
    bench.fm(0x20, 0x01);
    step(&mut bench);
    assert_eq!(
        (unit(&bench, 0).level, unit(&bench, 0).stage),
        (72, Stage::Sustain)
    );
    key(&mut bench, 0, 1, 0, false);
    for _ in 0..118 {
        step(&mut bench);
    }
    assert_eq!(
        (unit(&bench, 0).level, unit(&bench, 0).stage),
        (1016, Stage::Release)
    );
    step(&mut bench);
    assert_eq!(
        (unit(&bench, 0).level, unit(&bench, 0).stage),
        (1023, Stage::Off)
    );
}

#[test]
fn only_a_key_edge_restarts_the_phase() {
    let mut bench = pair(A | 1);
    key(&mut bench, 0, 0x200, 2, true);
    for _ in 0..3 {
        step(&mut bench);
    }
    assert_eq!(unit(&bench, 0).phase, 3 * 2_048);
    key(&mut bench, 0, 0x200, 2, true);
    step(&mut bench);
    assert_eq!(unit(&bench, 0).phase, 4 * 2_048);
    key(&mut bench, 0, 0x200, 2, false);
    step(&mut bench);
    assert_eq!(unit(&bench, 0).phase, 5 * 2_048, "release keeps turning");
    // A slow attack keeps the level it finds.
    bench.fm(0x60, 0x10);
    key(&mut bench, 0, 0x200, 2, true);
    let restarted = unit(&bench, 0);
    assert_eq!((restarted.phase, restarted.level), (0, 8));
    assert_eq!(restarted.stage, Stage::Attack);
    step(&mut bench);
    assert_eq!(unit(&bench, 0).phase, 2_048);
}

// Channels.

#[test]
fn feedback_adds_the_last_two_outputs() {
    for depth in 0..8 {
        let mut bench = pair(A | depth << 1 | 1);
        bench.fm(0x63, 0);
        key(&mut bench, 0, 0x200, 5, true);
        let mut history = [0; 2];
        for count in 1..200 {
            let by = if depth == 0 {
                0
            } else {
                (history[0] + history[1]) >> (10 - depth)
            };
            let expected = sine(16 * count + by);
            assert_eq!(step(&mut bench)[0], expected, "{depth} {count}");
            history = [expected, history[0]];
        }
    }
}

#[test]
fn two_operators_modulate_or_add() {
    let mut chained = pair(A);
    let mut added = pair(A | 1);
    for bench in [&mut chained, &mut added] {
        // The second operator turns twice as fast.
        bench.fm(0x23, 0x32);
        key(bench, 0, 0x200, 5, true);
    }
    for count in 1..200 {
        let first = sine(16 * count);
        assert_eq!(
            step(&mut chained)[0],
            sine(32 * count + (first >> 1)),
            "{count}"
        );
        assert_eq!(step(&mut added)[0], first + sine(32 * count), "{count}");
    }
}

#[test]
fn four_operators_take_four_routes() {
    for bank in 0..2_u16 {
        for additive in 0..4_u8 {
            let mut bench = Bench::new();
            let lead = 9 * bank + 1;
            let base = 18 * bank + 1;
            for (offset, multiple) in [(0, 1), (3, 2), (6, 3), (9, 4)] {
                operator(&mut bench, base + offset, 0);
                bench.fm(0x20 + operator_register(base + offset), 0x30 | multiple);
            }
            bench.fm(0x104, 2 << (3 * bank));
            let [own, other] = [additive >> 1, additive & 1];
            bench.fm(0xc0 + channel_register(lead), A | own);
            bench.fm(0xc0 + channel_register(lead + 3), D | other);
            // The pitch and the key of the second channel do not count.
            key(&mut bench, lead + 3, 0x3ff, 7, true);
            assert_eq!(step(&mut bench), [0; 4]);
            key(&mut bench, lead, 0x200, 5, true);
            for count in 1..100 {
                let at = |multiple: i32, by: i32| sine(16 * multiple * count + (by >> 1));
                let first = at(1, 0);
                let [left, right] = match additive {
                    0 => [0, at(4, at(3, at(2, first)))],
                    1 => [at(2, first), at(4, at(3, 0))],
                    2 => [first, at(4, at(3, at(2, 0)))],
                    _ => [first, at(3, at(2, 0)) + at(4, 0)],
                };
                assert_eq!(
                    step(&mut bench),
                    [left, 0, 0, right],
                    "{bank} {additive} {count}"
                );
            }
            // Breaking the pair up keys the second channel on its own.
            let second = usize::from(base + 6);
            bench.fm(0x104, 0);
            assert!(unit(&bench, second).keyed);
            key(&mut bench, lead + 3, 0, 0, false);
            assert!(!unit(&bench, second).keyed);
        }
    }
}

// Rhythm.

/// Channels 6 to 8 on output A with a standing pitch.
fn drums() -> Bench {
    let mut bench = Bench::new();
    for index in 12..18 {
        operator(&mut bench, index, 0);
    }
    for channel in 6..9 {
        bench.fm(0xc0 + channel, A);
        key(&mut bench, channel, 0, 1, false);
    }
    bench
}

#[test]
fn rhythm_keys_select_their_operators() {
    for (bit, operators) in [
        (0x10, &[12, 15][..]),
        (0x08, &[16][..]),
        (0x04, &[14][..]),
        (0x02, &[17][..]),
        (0x01, &[13][..]),
    ] {
        let mut bench = drums();
        bench.fm(0xbd, bit);
        assert!((0..36).all(|index| !unit(&bench, index).keyed));
        bench.fm(0xbd, 0x20 | bit);
        for index in 0..36 {
            assert_eq!(unit(&bench, index).keyed, operators.contains(&index));
        }
        // A channel key holds the operator when the rhythm key goes up.
        key(&mut bench, 7, 0, 0, true);
        bench.fm(0xbd, 0x20);
        for index in 0..36 {
            assert_eq!(unit(&bench, index).keyed, matches!(index, 13 | 16));
        }
    }
}

#[test]
fn rhythm_sounds_play_at_twice_the_level() {
    // The noise bit as a plain recurrence, one value per update.
    let mut bits = vec![0; 22];
    bits.push(1);
    for index in 23..1_023 {
        let bit = bits[index - 1] ^ bits[index - 8] ^ bits[index - 9] ^ bits[index - 23];
        bits.push(bit);
    }
    let run = |bit: u8, expected: &dyn Fn(i32) -> i32| {
        let mut bench = drums();
        bench.fm(0xbd, 0x20 | bit);
        for (count, &noise) in bits.iter().take(1_000).enumerate() {
            assert_eq!(
                step(&mut bench),
                [2 * expected(noise), 0, 0, 0],
                "{bit} {count}"
            );
        }
    };
    // With every phase at zero only the noise moves the hi-hat and the snare.
    run(0x01, &|noise| sine(0xd0 >> (2 * noise)));
    run(0x08, &|noise| sine(if noise == 0 { 0x100 } else { 0 }));
    run(0x04, &|_| sine(0));
    run(0x02, &|_| sine(0x100));
}

#[test]
fn metal_sounds_mix_the_phases_of_operators_13_and_17() {
    let mut bench = drums();
    key(&mut bench, 7, 0x155, 5, false);
    key(&mut bench, 8, 0x2a3, 4, false);
    bench.fm(0xbd, 0x22);
    for count in 1..2_000_u32 {
        let hat = (count * (0x155 << 5) % TURN) >> 10;
        let cymbal = (count * (0x2a3 << 4) % TURN) >> 10;
        let bit = |value: u32, index: u32| value >> index & 1;
        let select = (bit(hat, 2) ^ bit(hat, 7)) | bit(hat, 3) | (bit(cymbal, 3) ^ bit(cymbal, 5));
        let expected = if select == 0 {
            sine(0x100)
        } else {
            sine(0x300)
        };
        assert_eq!(step(&mut bench)[0], 2 * expected, "{count}");
    }
}

#[test]
fn the_bass_drum_drops_an_additive_first_operator() {
    for additive in [0, 1] {
        let mut bench = drums();
        bench.fm(0xc6, A | additive);
        key(&mut bench, 6, 0x200, 5, false);
        bench.fm(0xbd, 0x30);
        for count in 1..100 {
            let by = if additive == 0 {
                sine(16 * count) >> 1
            } else {
                0
            };
            assert_eq!(step(&mut bench)[0], 2 * sine(16 * count + by), "{count}");
        }
    }
}

#[test]
fn a_silent_chip_keeps_its_free_phases_and_noise() {
    let mut bench = Bench::new();
    key(&mut bench, 7, 0x155, 5, false);
    bench.run(1_000 * FM_CLOCKS);
    assert_eq!(unit(&bench, 13).phase, 1_000 * (0x155 << 5) / 2 % TURN);
    assert_eq!(unit(&bench, 12).phase, 0);
    assert_ne!(bench.chip.state.synthesis.noise, 1);
    assert_eq!(bench.chip.state.synthesis.output, [0; 4]);
}
