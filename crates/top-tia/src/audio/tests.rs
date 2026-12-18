// SPDX-License-Identifier: MPL-2.0
extern crate alloc;
use alloc::vec::Vec;

use super::*;

const AUDC0: u8 = 0x15;
const AUDV0: u8 = 0x19;
const AUDC1: u8 = 0x16;
const AUDV1: u8 = 0x1a;

/// One channel's divider and output phase pair, as a divider-then-output
/// walk with the line's two pairs (9 then 37, 81 then 149).
fn step_pair(channel: &mut Channel) {
    channel.divider_phase();
    channel.output_phase();
}

fn programmed(mode: u8, rate: u8) -> Channel {
    Channel {
        audc: mode,
        audf: rate,
        audv: 15,
        ..Channel::COLD
    }
}

/// Q0 observed after each output phase.
fn bits(channel: &mut Channel, count: usize) -> Vec<bool> {
    (0..count)
        .map(|_| {
            step_pair(channel);
            channel.q & 1 != 0
        })
        .collect()
}

/// Smallest period of the second half of the sequence.
fn period(sequence: &[bool]) -> Option<usize> {
    let tail = &sequence[sequence.len() / 2..];
    (1..tail.len() / 2).find(|&p| tail.windows(p + 1).all(|w| w[0] == w[p]))
}

#[test]
fn audio_reference_transfer_matches_the_published_checks() {
    for (v, level) in [
        (0, 0),
        (1, 2114),
        (10, 16383),
        (15, 21844),
        (20, 26213),
        (30, 32767),
    ] {
        assert_eq!(mono_level(v), level, "v={v}");
    }
    assert_eq!(mono_level(30), FULL_SCALE);
    assert_eq!(stereo_level(15), 32_767);
    assert_eq!(stereo_level(0), 0);
}

#[test]
fn audio_cold_state_is_silent_and_phase_zero() {
    let audio = Audio::COLD;
    assert!(audio.valid());
    assert_eq!(audio.phase(), 0);
    assert_eq!(audio.amplitudes(), [0, 0]);
    assert_eq!(audio.level(), 0);
}

#[test]
fn audio_closure_counts_a_new_volume_before_the_shift() {
    // Mode 0 settles high within the first output phase. The first closure
    // spans CC 0..=37 (38 clocks), the next CC 38..=149 (112 clocks).
    let mut audio = Audio::COLD;
    audio.clock(Some((AUDC0, 0)));
    let mut closures = Vec::new();
    for cc in 1..=149 {
        let write = (cc == 94).then_some((AUDV0, 15));
        if let Some(closure) = audio.clock(write) {
            closures.push((cc, closure));
        }
    }
    // The first closure sees silence (Q0 low, volume zero).
    assert_eq!(closures[0].0, 37);
    assert_eq!(closures[0].1.stems, [0, 0]);
    // CC 94..=149 is 56 clocks of 15, so floor(56 * 15 / 112) = 7.
    assert_eq!(closures[1].0, 149);
    assert_eq!(closures[1].1.stems, [7, 0]);
    assert_eq!(closures[1].1.level, mono_level(7));
}

#[test]
fn audio_write_on_the_closing_clock_is_counted_one_clock_later_is_not() {
    // A settled-high channel at full volume. An AUDV=0 write lands on the
    // given clock and the closure at CC 149 averages CC 38..=149.
    let stem_at_149 = |write_at: u8| {
        let mut audio = Audio::COLD;
        audio.channels[0].q = 0xf;
        audio.clock(Some((AUDV0, 15)));
        let mut last = None;
        for cc in 1..=149 {
            let write = (cc == write_at).then_some((AUDV0, 0));
            if let Some(closure) = audio.clock(write) {
                last = Some(closure.stems[0]);
            }
        }
        assert_eq!(audio.phase(), 150);
        last.unwrap()
    };
    // At CC 149 the write contributes to that clock's sample: 111 of 112.
    assert_eq!(stem_at_149(149), u8::try_from(15_u32 * 111 / 112).unwrap());
    // At CC 150 it belongs to the next interval.
    assert_eq!(stem_at_149(150), 15);
}

#[test]
fn audio_averages_truncate_each_channel_separately() {
    let mut audio = Audio::COLD;
    audio.channels[0].q = 0xf;
    audio.channels[1].q = 0xf;
    audio.clock(Some((AUDV0, 3)));
    audio.clock(Some((AUDV1, 4)));
    let closure = (2..=37).find_map(|_| audio.clock(None)).unwrap();
    // Channel 0 is 3 for 38 clocks. Channel 1 is 4 for 37 clocks, so
    // 148 / 38 truncates to 3 rather than rounding to 4.
    assert_eq!(closure.stems, [3, 3]);
    assert_eq!(closure.level, mono_level(6));
}

#[test]
fn audio_divider_enables_every_audf_plus_one_phases() {
    for audf in [0, 1, 2, 5, 31] {
        let mut channel = programmed(4, audf);
        let enables = (0..200)
            .filter(|_| {
                channel.divider_phase();
                channel.enable
            })
            .count();
        assert_eq!(enables, 200 / (usize::from(audf) + 1), "AUDF={audf}");
    }
}

#[test]
fn audio_lowering_the_frequency_below_the_count_waits_for_a_wrap() {
    let mut channel = programmed(4, 31);
    for _ in 0..10 {
        channel.divider_phase();
    }
    assert_eq!(channel.divider, 10);
    channel.audf = 2;
    let mut phases = 0;
    loop {
        channel.divider_phase();
        phases += 1;
        if channel.enable {
            break;
        }
    }
    // Counts 10..=31 never match 2. Count 31 wraps without enabling, then
    // 0, 1 and 2 match on the fourth phase after the wrap.
    assert_eq!(phases, 22 + 3);
}

#[test]
fn audio_waveform_periods() {
    let mode = |audc: u8, len: usize| {
        let mut channel = programmed(audc, 0);
        bits(&mut channel, len)
    };
    assert_eq!(period(&mode(1, 200)), Some(15), "poly4");
    assert_eq!(period(&mode(4, 64)), Some(2), "divide by 2");
    assert_eq!(period(&mode(5, 64)), Some(2), "divide by 2");
    assert_eq!(period(&mode(9, 200)), Some(31), "poly5");
    assert_eq!(period(&mode(8, 2200)), Some(511), "poly9");
    assert_eq!(period(&mode(12, 120)), Some(6), "divide by 6");
    assert_eq!(period(&mode(13, 120)), Some(6), "divide by 6");
    let asymmetric = mode(6, 250);
    assert_eq!(period(&asymmetric), Some(31), "sparse divide by 31");
    let tail = &asymmetric[155..186];
    assert_eq!(
        tail.windows(2).filter(|w| w[0] != w[1]).count() + usize::from(tail[0] != tail[30]),
        2
    );
    let settled = mode(0, 8);
    assert!(settled[3..].iter().all(|&b| b), "settle high: {settled:?}");
    let ones = mode(11, 400);
    assert!(ones[200..].iter().all(|&b| b), "ones until high");
}

#[test]
fn audio_gated_waveform_periods() {
    // The modes whose gate is not always open. AUDF 0 enables every phase, so the
    // period counts output phases. The lengths come from the gate and feedback
    // table of §10: a sparse gate (N=2 or 3) lets Q shift twice per 31-state
    // cycle of N, and the N low bit gate sixteen times.
    let mode = |audc: u8, len: usize| {
        let mut channel = programmed(audc, 0);
        bits(&mut channel, len)
    };
    assert_eq!(period(&mode(2, 3200)), Some(465), "sparse poly4: 15 x 31");
    assert_eq!(
        period(&mode(3, 3200)),
        Some(465),
        "poly5 clocks poly4: 15 x 31"
    );
    assert_eq!(period(&mode(7, 200)), Some(31), "poly5 clocks divide by 2");
    assert_eq!(
        period(&mode(10, 200)),
        Some(31),
        "sampled poly5, divide by 31"
    );
    assert_eq!(period(&mode(14, 400)), Some(93), "divide by 93");
    assert_eq!(period(&mode(15, 400)), Some(93), "poly5 clocks divide by 6");
}

#[test]
fn audio_divide_by_six_is_three_high_then_three_low() {
    let mut channel = programmed(12, 0);
    let sequence = bits(&mut channel, 60);
    let tail = &sequence[30..42];
    assert_eq!(tail[..6], tail[6..]);
    assert_eq!(tail[..6].iter().filter(|&&b| b).count(), 3);
}

#[test]
fn audio_phase_events_fall_at_the_published_clocks() {
    // Mode 4 with AUDF 0 toggles at each output phase. Closures are
    // reported at 37 and 149, 112 then 116 clocks apart across the wrap.
    let mut audio = Audio::COLD;
    audio.clock(Some((AUDC1, 4)));
    audio.clock(Some((AUDV1, 15)));
    let mut at = Vec::new();
    for cc in 2..2 * 228 {
        if audio.clock(None).is_some() {
            at.push(cc % 228);
        }
    }
    assert_eq!(at, [37, 149, 37, 149]);
}

#[test]
fn audio_run_matches_per_clock_stepping() {
    let mut seed = 0x1234_5678_u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    for _ in 0..40 {
        let mut stepped = Audio::COLD;
        let mut chunked = Audio::COLD;
        let mut expected = Vec::new();
        let mut got = Vec::new();
        let mut cc = 0_u64;
        for _ in 0..60 {
            let count = u64::from(next() % 400);
            let write = (next() % 3 == 0).then(|| {
                let register = AUDC0 + u8::try_from(next() % 6).unwrap();
                (register, u8::try_from(next() & 0xff).unwrap())
            });
            for i in 0..count {
                if let Some(closure) = stepped.clock(if i == 0 { write } else { None }) {
                    expected.push((cc + i, closure));
                }
            }
            chunked.run(count, write, |i, closure| got.push((cc + i, closure)));
            cc += count;
            assert_eq!(stepped, chunked, "after {cc} clocks");
            assert!(chunked.valid());
        }
        assert_eq!(expected, got);
    }
}

#[test]
fn audio_ignores_every_other_register() {
    let mut audio = Audio::COLD;
    for register in (0..0x40).filter(|r| !Audio::decodes(*r)) {
        audio.clock(Some((register, 0xff)));
    }
    let mut quiet = Audio::COLD;
    for _ in 0..0x40 - 6 {
        quiet.clock(None);
    }
    assert_eq!(audio.channels, quiet.channels);
}

#[test]
fn mean_cycle_table_matches_the_shift_logic() {
    const PAIRS: usize = 1_000_000;
    const WARM_UP: usize = 64;
    for audc in 0..16u8 {
        let mut channel = programmed(audc, 1);
        // Skip the cold-start transient: a holding mode shifts its register toward
        // its fixed level for a few shifts, and Q0 may toggle on the way there.
        let sequence = bits(&mut channel, PAIRS + WARM_UP);
        let sequence = &sequence[WARM_UP..];
        let rises = sequence.windows(2).filter(|w| !w[0] && w[1]).count() as u64;
        match mean_cycle(audc) {
            None => assert!(
                rises <= 1,
                "AUDC {audc:X} holds a level but rose {rises} times"
            ),
            Some(cycle) => {
                // One pair is one divider period, and AUDF=1 takes two of them
                // per shift. Allow one percent for the recurrence boundary.
                let expected = PAIRS as u64 * 128 / (u64::from(cycle) * 2);
                assert!(
                    rises.abs_diff(expected) * 100 <= expected,
                    "AUDC {audc:X}: {rises} rises, expected about {expected}"
                );
            }
        }
    }
    assert_eq!(mean_cycle(0), None);
    assert_eq!(mean_cycle(11), None);
    assert_eq!(mean_cycle(4), Some(256));
    assert_eq!(DIVIDER_CLOCKS * 2, u32::from(PERIOD));
}
