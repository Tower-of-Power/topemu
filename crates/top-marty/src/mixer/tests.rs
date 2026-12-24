// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use super::*;
use crate::{
    clock::{FM_SAMPLE, PCM_SAMPLE, TIMER},
    timers::{BUZZER_SWITCH, ChannelTimers},
};

const OPEN: u8 = OUTPUT_OPEN;
const BOTH: u8 = GATE_FM | GATE_PCM;
const ENABLE: u8 = top_mb87078::CONTROL_ENABLE;

/// Levels that a test holds.
#[derive(Clone, Copy, Default)]
struct Held {
    fm: [i16; 2],
    pcm: [i16; 2],
    cd: [i16; 2],
    buzzer: Option<bool>,
}

const FM: Held = Held {
    fm: [300, -300],
    ..SILENCE
};
const PCM: Held = Held {
    pcm: [8000, -8000],
    ..SILENCE
};
const CD: Held = Held {
    cd: [20_000, -20_000],
    ..SILENCE
};
const BUZZER: Held = Held {
    buzzer: Some(true),
    ..SILENCE
};
const SILENCE: Held = Held {
    fm: [0; 2],
    pcm: [0; 2],
    cd: [0; 2],
    buzzer: None,
};

fn open(gates: u8, output: u8) -> Mixer {
    let mut mixer = Mixer::new();
    mixer.write(GATES, gates);
    mixer.write(OUTPUT, output);
    mixer
}

/// Give the mixer constant levels for some pairs, and return the pairs.
fn play(mixer: &mut Mixer, held: Held, pairs: u64) -> Vec<[i16; 2]> {
    let start = mixer.state().now;
    let mut samples = Vec::new();
    mixer.advance(
        start + pairs * PAIR,
        |_, sources| {
            if sources.state.now == start {
                sources.fm(start, held.fm);
                sources.pcm(start, held.pcm);
                sources.cd(start, held.cd);
                sources.buzzer(start, held.buzzer);
            }
        },
        |_, pair| samples.push(pair),
    );
    samples
}

/// First pair of a constant level: the coupling has taken one step.
fn coupled(level: i64) -> i16 {
    let exact = level << FRACTION;
    ((exact - exact / COUPLING + (1 << (FRACTION - 1))) >> FRACTION) as i16
}

#[test]
fn each_source_has_its_level() {
    // One channel of FM at 100 is 300 in its sample and 1600 at the output.
    assert_eq!(
        play(&mut open(BOTH, OPEN), FM, 1),
        [[1600, -1600].map(coupled)]
    );
    assert_eq!(
        play(&mut open(BOTH, OPEN), CD, 1),
        [[5000, -5000].map(coupled)]
    );
    assert_eq!(
        play(&mut open(BOTH, OPEN), BUZZER, 1),
        [[1024; 2].map(coupled)]
    );
    let low = Held {
        buzzer: Some(false),
        ..SILENCE
    };
    assert_eq!(
        play(&mut open(BOTH, OPEN), low, 1),
        [[-1024; 2].map(coupled)]
    );
    // PCM comes to its level behind the filter, minus what the coupling took.
    let pairs = play(&mut open(BOTH, OPEN), PCM, 40);
    let [left, right] = pairs[39];
    assert!((4_790..5_000).contains(&left), "{left}");
    assert!((-5_000..-4_790).contains(&right), "{right}");
}

#[test]
fn each_gate_silences_only_its_own_source() {
    let sounds = |gates, output, held| {
        play(&mut open(gates, output), held, 20)
            .iter()
            .any(|pair| *pair != [0, 0])
    };
    for gates in 0..4 {
        for output in [OPEN, 0xff] {
            assert_eq!(sounds(gates, output, FM), gates & GATE_FM != 0);
            assert_eq!(sounds(gates, output, PCM), gates & GATE_PCM != 0);
            assert!(sounds(gates, output, CD));
            assert!(sounds(gates, output, BUZZER));
        }
        for held in [FM, PCM, CD, BUZZER] {
            assert!(!sounds(gates, !OPEN, held));
        }
    }
    // The gate of one source leaves the samples of the other as they are.
    let all = Held { cd: CD.cd, ..FM };
    assert_eq!(
        play(&mut open(GATE_FM, OPEN), all, 50),
        play(&mut open(BOTH, OPEN), all, 50)
    );
}

#[test]
fn a_gate_acts_from_its_write_on() {
    // Levels of the last pair: the gate is open in all of it, closes or opens
    // after a quarter of it, or is closed in all of it.
    let last = |held: Held, port, gate: u8, before: bool, after: bool| {
        let mut mixer = open(BOTH, OPEN);
        let value = |open| if open { gate } else { 0 };
        let mut pairs = play(&mut mixer, held, 40);
        // A closed gate in the pairs before changes the coupling only.
        for (time, open) in [(PAIR / 4, before), (PAIR, after)] {
            mixer.write(port, value(open));
            let end = 40 * PAIR + time;
            mixer.advance(end, |_, _| {}, |_, pair| pairs.push(pair));
        }
        assert_eq!(pairs.len(), 41);
        i32::from(pairs[40][0])
    };
    let cases = [
        (FM, GATES, GATE_FM),
        (PCM, GATES, GATE_PCM),
        (FM, OUTPUT, OPEN),
        (PCM, OUTPUT, OPEN),
        (CD, OUTPUT, OPEN),
        (BUZZER, OUTPUT, OPEN),
    ];
    for (held, port, gate) in cases {
        let open = last(held, port, gate, true, true);
        let closed = last(held, port, gate, false, false);
        let level = open - closed;
        assert!(level > 900, "{level}");
        let first_part = last(held, port, gate, true, false) - closed;
        let last_part = last(held, port, gate, false, true) - closed;
        assert!(
            (first_part - level / 4).abs() <= 2,
            "{first_part} of {level}"
        );
        assert!(
            (last_part - level * 3 / 4).abs() <= 2,
            "{last_part} of {level}"
        );
    }
}

#[test]
fn the_volume_acts_on_cd_audio_only() {
    let set = |mixer: &mut Mixer, control: u8, data: u8| {
        mixer.write(0x04e3, control);
        mixer.write(0x04e2, data);
    };
    let mut mixer = open(BOTH, OPEN);
    // −6 dB on the left, off on the right.
    set(&mut mixer, ENABLE, 0x33);
    set(&mut mixer, 1, 0x3f);
    let gain = i64::from(top_mb87078::GAIN_TABLE[0x33]);
    let [left, right] = play(&mut mixer, CD, 1)[0];
    assert!((i64::from(left) - i64::from(coupled(5000 * gain / 0x8000))).abs() <= 1);
    assert_eq!(right, 0);
    for held in [FM, PCM, BUZZER] {
        let mut mixer = open(BOTH, OPEN);
        let plain = play(&mut mixer.clone(), held, 20);
        for channel in 0..4 {
            set(&mut mixer, channel, 0);
            mixer.write(0x04e1, channel);
        }
        assert_eq!(play(&mut mixer, held, 20), plain);
    }
    // The other channels and the other chip leave CD audio alone.
    let mut mixer = open(BOTH, OPEN);
    let plain = play(&mut mixer.clone(), CD, 20);
    set(&mut mixer, 2, 0);
    set(&mut mixer, 3, 0);
    for channel in 0..4 {
        mixer.write(0x04e1, channel);
    }
    assert_eq!(play(&mut mixer, CD, 20), plain);
}

#[test]
fn ports_read_back() {
    let mut mixer = Mixer::new();
    let ports = [GATES, OUTPUT, 0x04e0, 0x04e1, 0x04e2, 0x04e3];
    let read = |mixer: &Mixer| ports.map(|port| mixer.peek(port));
    let reset = [0, 0, 0xff, 0xe4, 0xff, 0xe4];
    assert_eq!(read(&mixer), reset);
    mixer.write(GATES, 0xfe);
    mixer.write(OUTPUT, 0xbf);
    mixer.write(0x04e1, 0x0e);
    mixer.write(0x04e0, 0x2a);
    // The values that the hardware test reads on a console.
    mixer.write(0x04e3, 0x07);
    mixer.write(0x04e2, 0x15);
    assert_eq!(read(&mixer), [2, 0xbf, 0xea, 0xee, 0xd5, 0xe7]);
    mixer.reset();
    assert_eq!(read(&mixer), reset);
    for port in [0x04d4, 0x04df, 0x04e4, 0x04e6, 0x04e9, 0x04ed] {
        assert_eq!(mixer.peek(port), 0xff);
        mixer.write(port, 0x12);
    }
    assert_eq!(read(&mixer), reset);
}

/// Sum of the squares of `period` outputs of the filter, once it has settled,
/// for a sine with these values.
fn power(sine: &[i64]) -> i128 {
    let mut filter = LowPass::default();
    let mut outputs = sine.iter().cycle().map(|input| filter.step(*input));
    let settled = 1_200 / sine.len() * sine.len();
    outputs
        .by_ref()
        .skip(settled)
        .take(sine.len())
        .map(|output| i128::from(output) * i128::from(output))
        .sum()
}

#[test]
fn the_filter_has_its_corner_at_four_kilohertz() {
    let peak = 0x8000 << FRACTION;
    // √3 / 2 of the peak.
    let high = 1_859_775_393;
    let squares = |sine: &[i64]| -> i128 {
        sine.iter()
            .map(|value| i128::from(*value) * i128::from(*value))
            .sum()
    };
    // Parts in a million of the power that passes.
    let passes = |sine: &[i64]| power(sine) * 1_000_000 / squares(sine);
    // 4 kHz has twelve pairs in a period: half the power, −3 dB.
    let half = peak / 2;
    let corner = [
        0, half, high, peak, high, half, 0, -half, -high, -peak, -high, -half,
    ];
    assert!((499_990..=500_010).contains(&passes(&corner)));
    // 8 kHz: 1 / (1 + r⁴) with r = tan 30° / tan 15°, −13.5 dB. One pole would
    // let 177 000 pass.
    let octave = [0, high, high, 0, -high, -high];
    assert!((44_300..=44_350).contains(&passes(&octave)));
    // A constant passes unchanged, and half the output rate not at all.
    assert_eq!(passes(&[peak]), 1_000_000);
    assert_eq!(passes(&[peak, -peak]), 0);
}

#[test]
fn the_filter_keeps_its_bounds() {
    // The input that drives the output furthest: the sign of each term of the
    // impulse response, the last term first.
    let peak = 0x8000 << FRACTION;
    let mut filter = LowPass::default();
    let mut response: Vec<i64> = vec![filter.step(peak)];
    response.extend((0..200).map(|_| filter.step(0)));
    let mut filter = LowPass::default();
    let mut highest = 0;
    for term in response.iter().rev() {
        highest = filter.step(if *term < 0 { -peak } else { peak });
    }
    assert!((peak..FILTER_PEAK * 3 / 4).contains(&highest), "{highest}");
    // The whole sum with that PCM peak stays in the bound of the coupling.
    let pcm = highest * PCM_LEVEL.numerator / PCM_LEVEL.divisor;
    assert!(SUM_PEAK / (UNIT >> FRACTION) + pcm < FILTER_PEAK);
}

#[test]
fn the_output_loses_a_constant() {
    let pairs = play(&mut open(BOTH, OPEN), CD, 48_000);
    // One time constant leaves 1 / e, 1839 of 5000.
    let after = pairs[COUPLING as usize - 1][0];
    assert!((1_830..=1_845).contains(&after), "{after}");
    assert_eq!(pairs[47_999], [0, 0]);
}

#[test]
fn the_sum_is_cut_to_sixteen_bits() {
    let loud = |sign: i16| Held {
        fm: [sign * FM_PEAK; 2],
        pcm: [sign * 0x7fff; 2],
        cd: [sign * 0x7fff; 2],
        buzzer: Some(sign > 0),
    };
    assert_eq!(play(&mut open(BOTH, OPEN), loud(1), 10)[9], [i16::MAX; 2]);
    assert_eq!(play(&mut open(BOTH, OPEN), loud(-1), 10)[9], [i16::MIN; 2]);
}

/// Sources with their own rates, as the board runs them.
struct Board {
    mixer: Mixer,
    now: u64,
    pairs: Vec<(u64, [i16; 2])>,
}

impl Board {
    fn new() -> Self {
        Self {
            mixer: open(BOTH, OPEN),
            now: 0,
            pairs: Vec::new(),
        }
    }

    fn run(&mut self, ticks: u64) {
        let mut from = self.now;
        self.now += ticks;
        let pairs = &mut self.pairs;
        // The end of sample n is its time, and n makes its level.
        let ends = |from: u64, until: u64, length: u64| {
            (from / length + 1..=until / length).map(move |n| (n, n * length))
        };
        self.mixer.advance(
            self.now,
            |until, sources| {
                for (n, time) in ends(from, until, PCM_SAMPLE) {
                    sources.pcm(time, [(n * 7919 % 60_000) as i16, n as i16]);
                }
                for (n, time) in ends(from, until, FM_SAMPLE) {
                    sources.fm(time, [(n * 97 % 4_000) as i16, -((n * 31 % 4_000) as i16)]);
                }
                for (n, time) in ends(from, until, 777_777) {
                    sources.cd(time, [(n * 4099 % 30_000) as i16, 5]);
                }
                for (n, time) in ends(from, until, 12_345_678) {
                    sources.buzzer(time, Some(n % 2 == 0));
                }
                from = until;
            },
            |time, pair| pairs.push((time, pair)),
        );
    }
}

#[test]
fn a_cut_of_the_time_changes_nothing() {
    let mut whole = Board::new();
    let mut cut = Board::new();
    for step in [1, PAIR, PAIR - 1, 5, 123_456, 3 * PAIR + 7].repeat(40) {
        cut.run(step);
    }
    whole.run(cut.now);
    assert!(whole.pairs.len() > 200);
    assert_eq!(whole.pairs, cut.pairs);
    assert_eq!(whole.mixer.state(), cut.mixer.state());
    let times: Vec<u64> = whole.pairs.iter().map(|pair| pair.0).collect();
    let expected: Vec<u64> = (1..=whole.now / PAIR).map(|n| n * PAIR).collect();
    assert_eq!(times, expected);
}

#[test]
fn a_restored_mixer_goes_on_the_same() {
    let mut board = Board::new();
    board.mixer.write(0x04e3, ENABLE);
    board.mixer.write(0x04e2, 0x30);
    board.run(100 * PAIR + PAIR / 3);
    let mut copy = Board::new();
    let volumes = board.mixer.volumes().each_ref().map(|chip| {
        let mut state = VolumeState::default();
        chip.save_scalars(&mut state);
        state
    });
    copy.mixer
        .restore(&volumes, board.mixer.state(), board.now)
        .unwrap();
    copy.now = board.now;
    board.pairs.clear();
    board.run(100 * PAIR);
    copy.run(100 * PAIR);
    assert_eq!(board.pairs, copy.pairs);
    assert_eq!(board.mixer.state(), copy.mixer.state());
}

#[test]
fn states_that_cannot_happen_are_refused() {
    let mut board = Board::new();
    board.run(10 * PAIR + 100);
    let good = *board.mixer.state();
    let volumes = [VolumeState::default(); 2];
    let refused = |volumes: &[VolumeState; 2], state: &MixerState, now| {
        let mut mixer = Mixer::new();
        let failed = mixer.restore(volumes, state, now).is_err();
        assert_eq!(*mixer.state() == MixerState::default(), failed);
        failed
    };
    assert!(!refused(&volumes, &good, board.now));
    assert!(refused(&volumes, &good, board.now + 1));
    let wrong = VolumeState {
        select: 4,
        ..VolumeState::default()
    };
    assert!(refused(&[volumes[0], wrong], &good, board.now));
    let mut filter = good.low_pass;
    filter[1].output[1] = FILTER_PEAK + 1;
    for state in [
        MixerState { gates: 4, ..good },
        MixerState { buzzer: 2, ..good },
        MixerState {
            queue: Queue {
                count: 9,
                ..good.queue
            },
            ..good
        },
        MixerState {
            pcm_open: 101,
            ..good
        },
        MixerState {
            fm: [0, FM_PEAK + 1],
            ..good
        },
        MixerState {
            pcm_area: [0x8000 * 100 + 1, 0],
            ..good
        },
        MixerState {
            area: [0, -SUM_PEAK * 100 - 1],
            ..good
        },
        MixerState {
            low_pass: filter,
            ..good
        },
        MixerState {
            coupling: [i64::MIN, 0],
            ..good
        },
    ] {
        assert!(refused(&volumes, &state, board.now), "{state:?}");
    }
}

#[test]
fn an_accepted_state_leads_to_accepted_states() {
    let filter = LowPass {
        input: [FILTER_PEAK, -FILTER_PEAK],
        output: [FILTER_PEAK, -FILTER_PEAK],
    };
    let state = MixerState {
        low_pass: [filter; 2],
        coupling: [FILTER_PEAK; 2],
        output: OPEN,
        gates: BOTH,
        ..MixerState::default()
    };
    let volumes = [VolumeState::default(); 2];
    let mut mixer = Mixer::new();
    mixer.restore(&volumes, &state, 0).unwrap();
    for _ in 0..100 {
        play(&mut mixer, CD, 1);
        let state = *mixer.state();
        mixer.restore(&volumes, &state, state.now).unwrap();
    }
}

/// Let `count` converter samples of one level pass.
fn record(mixer: &mut Mixer, held: Held, count: u64) {
    let start = mixer.state().now;
    mixer.advance(
        start + count * CONVERTER_SAMPLE,
        |_, sources| {
            if sources.state.now == start {
                sources.fm(start, held.fm);
                sources.pcm(start, held.pcm);
                sources.cd(start, held.cd);
                sources.buzzer(start, held.buzzer);
            }
        },
        |_, _| {},
    );
}

/// The converter's value for `level`.
fn shown(level: i16) -> u8 {
    u8::try_from(0x80 + level).unwrap()
}

/// CD audio that the converter shows as `80h` plus `level`.
fn tone(level: i16) -> Held {
    Held {
        cd: [level * 128; 2],
        ..SILENCE
    }
}

#[test]
fn the_queue_keeps_its_order_and_its_flag() {
    let mut mixer = Mixer::new();
    let status = |mixer: &mut Mixer| mixer.read(CONVERTER_STATUS);
    // Empty at the start, up to the first sample.
    assert_eq!((status(&mut mixer), mixer.read(CONVERTER_DATA)), (0, 0x80));
    mixer.advance(CONVERTER_SAMPLE - 1, |_, _| {}, |_, _| {});
    assert_eq!(status(&mut mixer), 0);
    mixer.advance(CONVERTER_SAMPLE, |_, _| {}, |_, _| {});
    assert_eq!((status(&mut mixer), mixer.read(CONVERTER_DATA)), (1, 0x80));
    for held in 1..=12 {
        for level in 1..=held {
            record(&mut mixer, tone(level), 1);
        }
        // Never more than eight, the newest, and the oldest of them first.
        for level in (held - 7).max(1)..=held {
            assert_eq!(status(&mut mixer), 1, "{level} of {held}");
            assert_eq!(mixer.peek(CONVERTER_DATA), shown(level));
            assert_eq!(mixer.read(CONVERTER_DATA), shown(level));
        }
        assert_eq!(status(&mut mixer), 0, "{held}");
        assert_eq!(mixer.read(CONVERTER_DATA), shown(held));
        assert_eq!(status(&mut mixer), 0);
    }
    // A read between two samples makes room.
    record(&mut mixer, tone(1), 8);
    assert_eq!(mixer.read(CONVERTER_DATA), 0x81);
    record(&mut mixer, tone(2), 1);
    let rest: Vec<u8> = (0..8).map(|_| mixer.read(CONVERTER_DATA)).collect();
    assert_eq!(rest, [0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0x82]);
    // A write of any value empties it, and so does a reset.
    for clear in [
        (|mixer| mixer.write(CONVERTER_STATUS, 0xff)) as fn(&mut Mixer),
        Mixer::reset,
    ] {
        record(&mut mixer, tone(5), 3);
        clear(&mut mixer);
        assert_eq!((status(&mut mixer), mixer.read(CONVERTER_DATA)), (0, 0x80));
        record(&mut mixer, tone(6), 1);
        assert_eq!((status(&mut mixer), mixer.read(CONVERTER_DATA)), (1, 0x86));
    }
}

#[test]
fn the_converter_takes_the_mix_ahead_of_the_output_gate() {
    let sample = |gates, output, held| {
        let mut mixer = open(gates, output);
        record(&mut mixer, held, 100);
        mixer.write(CONVERTER_STATUS, 0);
        record(&mut mixer, held, 1);
        mixer.read(CONVERTER_DATA)
    };
    let fm = Held {
        fm: [300, 0],
        ..SILENCE
    };
    let pcm = Held {
        pcm: [0, -8000],
        ..SILENCE
    };
    for output in [0, OPEN] {
        // 1600, half of −8000, and twice 4096, in units of 256.
        assert_eq!(sample(GATE_FM, output, fm), 0x86);
        assert_eq!(sample(GATE_PCM, output, fm), 0x80);
        assert_eq!(sample(GATE_PCM, output, pcm), 0x70);
        assert_eq!(sample(GATE_FM, output, pcm), 0x80);
        assert_eq!(sample(0, output, tone(9)), 0x89);
        assert_eq!(sample(0, output, BUZZER), 0xa0);
        // The ends of the range are not used.
        assert_eq!(sample(0, output, tone(200)), 0xfe);
        assert_eq!(sample(0, output, tone(-200)), 0x01);
    }
    // The volume of CD audio counts.
    let mut mixer = Mixer::new();
    mixer.write(0x04e3, ENABLE | top_mb87078::CONTROL_MINUS_32_DB);
    mixer.write(0x04e3, 1);
    record(&mut mixer, tone(200), 1);
    assert_eq!(mixer.read(CONVERTER_DATA), 0x82);
}

/// Timer channel 2 as a square wave of `count` pulses.
fn buzz(timers: &mut ChannelTimers, count: u16) {
    let [low, high] = count.to_le_bytes();
    timers.write(0x0046, 0xb6);
    timers.write(0x0044, low);
    timers.write(0x0044, high);
}

#[test]
fn the_buzzer_follows_the_timer() {
    // 307.2 kHz over 256, 307 and 10 000 pulses, for half a second.
    for (count, cycles) in [(256, 600), (307, 500), (10_000, 15)] {
        let mut timers = ChannelTimers::new();
        buzz(&mut timers, count);
        timers.write(0x0060, 0x04);
        let mut mixer = open(0, OPEN);
        let mut pairs = Vec::new();
        mixer.advance(
            GRID_HZ / 2,
            |until, sources| timers.play(until, |time, level| sources.buzzer(time, level)),
            |_, pair| pairs.push(pair[0]),
        );
        let rises = pairs
            .windows(2)
            .filter(|two| two[0] < 0 && two[1] >= 0)
            .count();
        assert!(rises.abs_diff(cycles) <= 1, "{rises} of {cycles}");
        let peak = pairs[12_000..].iter().max().unwrap();
        assert!((900..=1_400).contains(peak), "{peak}");
    }
}

#[test]
fn the_buzzer_changes_at_the_edges_of_the_timer() {
    let run = |timers: &mut ChannelTimers, from: u64, pulses: u64| {
        let mut changes = Vec::new();
        timers.play((from + pulses) * TIMER, |time, level| {
            changes.push((time / TIMER - from, level));
            assert_eq!(time % TIMER, 0);
        });
        changes
    };
    let mut timers = ChannelTimers::new();
    buzz(&mut timers, 10);
    // No switch is on.
    assert_eq!(run(&mut timers, 0, 21), [(0, None)]);
    // The sound bit, and the switch, and both.
    let mut other = timers;
    timers.write(0x0060, 0x04);
    let changes = run(&mut timers, 21, 20);
    assert_eq!(changes.len(), 5);
    for two in changes[1..].windows(2) {
        assert_eq!(two[1].0 - two[0].0, 5);
        assert_eq!(two[0].1, two[1].1.map(|level| !level));
    }
    assert_eq!(other.peek(BUZZER_SWITCH), 0xff);
    assert_eq!(run(&mut other.clone(), 21, 20), [(0, None)]);
    assert_eq!(other.read(BUZZER_SWITCH), 0xff);
    assert_eq!(run(&mut other, 21, 20), changes);
    // The level at the start comes first, with the time of the start.
    assert_eq!(changes[0], (0, changes[1].1.map(|level| !level)));
    // Port 60h does not turn the switch off, and a write to the switch does.
    other.write(0x0060, 0);
    assert_eq!(run(&mut other, 41, 20).len(), 5);
    other.write(BUZZER_SWITCH, 0xff);
    assert_eq!(run(&mut other, 61, 20), [(0, None)]);
}

#[test]
fn a_cut_near_an_edge_of_the_buzzer_changes_nothing() {
    // An edge every 16 pulses, each at the time of a converter sample.
    assert_eq!(16 * TIMER, CONVERTER_SAMPLE);
    let run = |cuts: &[u64]| {
        let mut timers = ChannelTimers::new();
        buzz(&mut timers, 32);
        timers.write(0x0060, 0x04);
        let mut mixer = open(0, OPEN);
        let mut pairs = Vec::new();
        for &cut in cuts.iter().chain([&(10 * CONVERTER_SAMPLE)]) {
            mixer.advance(
                cut,
                |until, sources| timers.play(until, |time, level| sources.buzzer(time, level)),
                |time, pair| pairs.push((time, pair)),
            );
        }
        (timers, *mixer.state(), pairs)
    };
    let whole = run(&[]);
    let samples = whole.1.queue.samples;
    assert!(samples.contains(&0xa0) && samples.contains(&0x60));
    for edge in 1..9 {
        let at = edge * CONVERTER_SAMPLE;
        assert!(run(&[at - 1, at, at, at + 1]) == whole, "{edge}");
        assert!(run(&[at - 1, at + 1]) == whole, "{edge}");
    }
}
