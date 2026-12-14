// SPDX-License-Identifier: MPL-2.0
//! End-to-end tests for the ADPCM-A encoder/packer. Playback checks feed
//! packed PCM RAM plus Bank B registers into
//! `top_sound_rig::ngcd::NgcdRig`, the independent hardware-model oracle.

extern crate alloc;

use alloc::vec::Vec;

use top_music::{
    Sample,
    adpcm_a::{
        Encoder, Error, MAX_PAGES, PAGE_SIZE, Packer, decode, decode_nibble, encode_pcm_i12,
        encode_u8, output_nibbles, pack_sample, pack_samples, resample_to_adpcm_a, u8_to_i12,
    },
};
use top_sound_rig::{
    BoardRig, EventLog, MdWrite, TimedWrite,
    ngcd::{
        ADPCM_PERIOD, FIELD_TICKS, NgcdChannel, NgcdRig, NgcdWrite, OpnbBank, TICKS_PER_SECOND,
    },
    sms::SmsWrite,
};

type Frames = Vec<(u64, [i16; 2])>;

const SINE64: [i32; 64] = [
    0, 147, 293, 435, 574, 707, 833, 952, 1061, 1160, 1247, 1323, 1386, 1435, 1471, 1493, 1500,
    1493, 1471, 1435, 1386, 1323, 1247, 1160, 1061, 952, 833, 707, 574, 435, 293, 147, 0, -147,
    -293, -435, -574, -707, -833, -952, -1061, -1160, -1247, -1323, -1386, -1435, -1471, -1493,
    -1500, -1493, -1471, -1435, -1386, -1323, -1247, -1160, -1061, -952, -833, -707, -574, -435,
    -293, -147,
];

fn sample(rate: u32, pcm: Vec<u8>) -> Sample {
    Sample {
        rate,
        pcm,
        loop_bounds: None,
    }
}

fn sine_u8(count: usize, amplitude: i32, phase: usize) -> Vec<u8> {
    (0..count)
        .map(|i| {
            let value = amplitude * SINE64[(i + phase) % 64] / 1500;
            u8::try_from(128 + value / 16).unwrap_or(128)
        })
        .collect()
}

fn push_reg(
    events: &mut Vec<TimedWrite<NgcdWrite>>,
    tick: &mut u64,
    seq: &mut u64,
    bank: OpnbBank,
    reg: u8,
    value: u8,
) {
    events.push(TimedWrite {
        tick: *tick,
        seq: *seq,
        write: NgcdWrite::OpnbAddress { bank, reg },
    });
    *seq += 1;
    *tick += 997;
    events.push(TimedWrite {
        tick: *tick,
        seq: *seq,
        write: NgcdWrite::OpnbData { bank, value },
    });
    *seq += 1;
    *tick += 997;
}

/// Program the given ADPCM-A voices `(voice, start_page, end_page)` exactly
/// as a driver would: master `$01 = 0x3F`, per-voice pan/level `$08+i =
/// 0xDF`, start `$10/$18`, end `$20/$28`, then start mask `$00`.
fn program_voices(voices: &[(u8, u16, u16)]) -> (EventLog<NgcdWrite>, u64) {
    let mut events = Vec::new();
    let (mut tick, mut seq) = (0u64, 0u64);
    push_reg(&mut events, &mut tick, &mut seq, OpnbBank::B, 0x01, 0x3f);
    let mut mask = 0u8;
    for &(voice, start, end) in voices {
        mask |= 1 << voice;
        push_reg(
            &mut events,
            &mut tick,
            &mut seq,
            OpnbBank::B,
            0x08 + voice,
            0xdf,
        );
        push_reg(
            &mut events,
            &mut tick,
            &mut seq,
            OpnbBank::B,
            0x10 + voice,
            start.to_le_bytes()[0],
        );
        push_reg(
            &mut events,
            &mut tick,
            &mut seq,
            OpnbBank::B,
            0x18 + voice,
            start.to_le_bytes()[1],
        );
        push_reg(
            &mut events,
            &mut tick,
            &mut seq,
            OpnbBank::B,
            0x20 + voice,
            end.to_le_bytes()[0],
        );
        push_reg(
            &mut events,
            &mut tick,
            &mut seq,
            OpnbBank::B,
            0x28 + voice,
            end.to_le_bytes()[1],
        );
    }
    push_reg(&mut events, &mut tick, &mut seq, OpnbBank::B, 0x00, mask);
    (EventLog::new(events).unwrap(), tick)
}

fn render(
    pcm: &[u8],
    voices: &[(u8, u16, u16)],
    tail_ticks: u64,
    solo: Option<NgcdChannel>,
) -> Frames {
    let (log, program_end) = program_voices(voices);
    let mut rig = NgcdRig::new(&log, pcm);
    rig.solo(solo);
    let mut frames = Frames::new();
    rig.replay_window(0..program_end, |at, frame| frames.push((at, frame)));
    rig.render_tail(tail_ticks, |at, frame| frames.push((at, frame)));
    frames
}

#[test]
fn ngcd_timing_constants_are_exact() {
    assert_eq!(TICKS_PER_SECOND, 7_105_392_000);
    assert_eq!(ADPCM_PERIOD, 381_024);
    assert_eq!(FIELD_TICKS, 119_218_176);
    // 8,056,000 / 432 in tick units: exactly 18,648.148... nibbles/s.
    assert_eq!(TICKS_PER_SECOND * 432, 8_056_000 * ADPCM_PERIOD);
}

#[test]
fn decode_tracks_ramp_and_sine_within_adpcm_tolerance() {
    let ramp: Vec<i16> = (0..512).map(|i| -1000 + 4 * i).collect();
    let decoded = decode(&encode_pcm_i12(&ramp));
    let max_error = ramp
        .iter()
        .zip(&decoded)
        .skip(32)
        .map(|(&target, &got)| i32::from(got - target).abs())
        .max()
        .unwrap();
    assert!(max_error <= 64, "ramp max error {max_error}");

    let sine: Vec<i16> = (0..512)
        .map(|i| i16::try_from(SINE64[i % 64]).unwrap_or(0))
        .collect();
    let decoded = decode(&encode_pcm_i12(&sine));
    let (count, abs_sum, max_error) = sine.iter().zip(&decoded).skip(64).fold(
        (0i64, 0i64, 0i32),
        |(count, sum, max), (&target, &got)| {
            let error = i32::from(got - target).abs();
            (count + 1, sum + i64::from(error), max.max(error))
        },
    );
    assert!(
        abs_sum / count < 80,
        "sine mean abs error {}",
        abs_sum / count
    );
    assert!(max_error < 400, "sine max error {max_error}");
}

#[test]
fn step_and_impulse_targets_are_reached_and_released() {
    let mut targets = vec![0i16; 64];
    targets.extend(vec![1500i16; 32]);
    targets.extend(vec![0i16; 128]);
    let decoded = decode(&encode_pcm_i12(&targets));
    let reached = decoded[64..96]
        .iter()
        .position(|&value| value > 1200)
        .expect("step never reached");
    assert!(reached < 24, "step reached after {reached} nibbles");
    let released = decoded[96..]
        .iter()
        .position(|&value| value.abs() < 64)
        .expect("step never released");
    assert!(released < 64, "step released after {released} nibbles");

    // A rising edge rejected at the 12-bit rail must not wrap glitch:
    // holding near full scale keeps every decoded sample in range.
    let mut encoder = Encoder::new();
    for _ in 0..256 {
        encoder.encode_i12(2047);
        assert!((-2048..=2047).contains(&encoder.predictor()));
    }
    for _ in 0..256 {
        encoder.encode_i12(-2048);
        assert!((-2048..=2047).contains(&encoder.predictor()));
    }
}

#[test]
fn u8_conversion_and_encoding_round_trip_silence() {
    assert_eq!(u8_to_i12(0), -2048);
    assert_eq!(u8_to_i12(128), 0);
    assert_eq!(u8_to_i12(255), 2032);
    // Silence targets oscillate within one minimum step of zero.
    let decoded = decode(&encode_u8(&[128u8; 64]));
    assert!(decoded.iter().all(|&value| value.abs() <= 2));
}

#[test]
fn packer_aligns_pages_pads_silence_and_reports_spans() {
    let first = sample(18_648, vec![128 + 32; 10]);
    let second = sample(18_648, vec![128 - 16; 10]);
    let packed = pack_samples(&[first, second]).unwrap();
    assert_eq!(packed.bytes.len(), 2 * PAGE_SIZE);
    assert_eq!(packed.spans.len(), 2);
    assert_eq!(packed.spans[0].start_page, 0);
    assert_eq!(packed.spans[0].end_page, 0);
    assert_eq!(packed.spans[0].nibbles, 10);
    assert_eq!(packed.spans[1].start_page, 1);
    assert_eq!(packed.spans[1].end_page, 1);
    assert_eq!(packed.spans[1].nibbles, 10);

    // The silence encoded after the first sample's 10 nibbles settles its
    // page toward DC zero rather than droning upwards with 0x00 bytes.
    let page0 = decode(&packed.bytes[..PAGE_SIZE]);
    let page_tail = page0[page0.len() - 16..]
        .iter()
        .map(|&value| i32::from(value).abs())
        .max()
        .unwrap();
    assert!(page_tail <= 64, "page tail {page_tail}");
}

#[test]
fn packer_rejects_empty_bad_rate_overflow_and_4096_page_wrap() {
    assert_eq!(
        pack_sample(&sample(18_648, Vec::new())).unwrap_err(),
        Error::EmptySample
    );
    assert_eq!(
        pack_sample(&sample(0, vec![128])).unwrap_err(),
        Error::InvalidSampleRate
    );

    // Exactly 4096 pages for one sample would stop at nibble zero on the
    // hardware end compare, so it is refused even though it fits the RAM.
    let nibbles = output_nibbles(100, 11_244);
    assert!((4095 * 2 * PAGE_SIZE..=4096 * 2 * PAGE_SIZE).contains(&nibbles));
    assert_eq!(
        pack_sample(&sample(100, vec![128; 11_244])).unwrap_err(),
        Error::PcmRamFull
    );

    // 4096 one-page samples fill the RAM exactly; the 4097th is refused.
    let mut packer = top_music::adpcm_a::Packer::new();
    let tiny = sample(18_648, vec![128]);
    for _ in 0..MAX_PAGES {
        packer.pack(&tiny).unwrap();
    }
    assert_eq!(packer.bytes().len(), MAX_PAGES * PAGE_SIZE);
    assert_eq!(packer.pack(&tiny).unwrap_err(), Error::PcmRamFull);
    assert_eq!(packer.bytes().len(), MAX_PAGES * PAGE_SIZE);
}

#[test]
fn rig_plays_packed_sine_and_returns_to_silence() {
    let packed = pack_sample(&sample(18_648, sine_u8(768, 1200, 0))).unwrap();
    let span = packed.spans[0];
    let padded_nibbles = u64::from(span.end_page - span.start_page + 1) * 2 * PAGE_SIZE as u64;
    let frames = render(
        &packed.bytes,
        &[(0, span.start_page, span.end_page)],
        padded_nibbles * ADPCM_PERIOD + 8 * ADPCM_PERIOD,
        None,
    );
    assert!(frames.iter().any(|&(_, frame)| frame[0] > 3000));
    assert!(frames.iter().any(|&(_, frame)| frame[0] < -3000));
    assert!(frames.iter().all(|&(_, frame)| frame[0] == frame[1]));
    // End-of-span terminal stop and the encoded silence tail leave the
    // last frames at zero.
    assert!(
        frames[frames.len() - 8..]
            .iter()
            .all(|&(_, frame)| frame == [0; 2])
    );

    // A soloed voice nobody programmed is silent on the same rig.
    let silent = render(
        &packed.bytes,
        &[(0, span.start_page, span.end_page)],
        span.nibbles as u64 * ADPCM_PERIOD,
        Some(NgcdChannel::AdpcmA(1)),
    );
    assert!(silent.iter().all(|&(_, frame)| frame == [0; 2]));
}

#[test]
fn rig_ramp_trends_upward() {
    let pcm: Vec<u8> = (0..256u32)
        .map(|i| u8::try_from(64 + i / 2).unwrap_or(64))
        .collect();
    let packed = pack_sample(&sample(18_648, pcm)).unwrap();
    let span = packed.spans[0];
    let frames = render(
        &packed.bytes,
        &[(0, span.start_page, span.end_page)],
        span.nibbles as u64 * ADPCM_PERIOD + 4 * ADPCM_PERIOD,
        None,
    );
    let audible: Vec<i32> = frames
        .iter()
        .map(|&(_, frame)| i32::from(frame[0]))
        .filter(|&value| value != 0)
        .collect();
    assert!(audible.len() > 100);
    let quarter = audible.len() / 4;
    let mean = |slice: &[i32]| slice.iter().sum::<i32>() / i32::try_from(slice.len()).unwrap_or(1);
    assert!(mean(&audible[..quarter]) < mean(&audible[audible.len() - quarter..]));
}

#[test]
fn rig_solo_voices_sum_to_full_mix() {
    let voice0 = sample(18_648, sine_u8(512, 1100, 0));
    let voice1 = sample(18_648, sine_u8(512, 700, 32));
    let packed = pack_samples(&[voice0, voice1]).unwrap();
    let spans = packed.spans;
    let program = [
        (0u8, spans[0].start_page, spans[0].end_page),
        (1u8, spans[1].start_page, spans[1].end_page),
    ];
    let tail = spans[0].nibbles as u64 * ADPCM_PERIOD + 4 * ADPCM_PERIOD;
    let full = render(&packed.bytes, &program, tail, None);
    let solo0 = render(&packed.bytes, &program, tail, Some(NgcdChannel::AdpcmA(0)));
    let solo1 = render(&packed.bytes, &program, tail, Some(NgcdChannel::AdpcmA(1)));
    assert_eq!(full.len(), solo0.len());
    assert_eq!(full.len(), solo1.len());
    assert!(solo0.iter().any(|&(_, frame)| frame != [0; 2]));
    assert!(solo1.iter().any(|&(_, frame)| frame != [0; 2]));
    for index in 0..full.len() {
        let full_frame = full[index].1;
        let solo0_frame = solo0[index].1;
        let solo1_frame = solo1[index].1;
        for side in 0..2 {
            let sum = i32::from(solo0_frame[side]) + i32::from(solo1_frame[side]);
            assert!(
                (i32::from(full_frame[side]) - sum).abs() <= 2,
                "full {full_frame:?} solo sum {sum}"
            );
        }
    }
}

#[test]
fn board_rig_ngcd_dispatches_replay() {
    let packed = pack_sample(&sample(18_648, sine_u8(256, 1100, 0))).unwrap();
    let span = packed.spans[0];
    let (log, program_end) = program_voices(&[(0, span.start_page, span.end_page)]);
    let tail = span.nibbles as u64 * ADPCM_PERIOD;

    let mut board: BoardRig<EventLog<MdWrite>, EventLog<SmsWrite>, &EventLog<NgcdWrite>> =
        BoardRig::Ngcd(Box::new(NgcdRig::new(&log, &packed.bytes)));
    let mut via_board = Frames::new();
    board.replay_window(0..program_end, |at, frame| via_board.push((at, frame)));
    board.render_tail(tail, |at, frame| via_board.push((at, frame)));
    assert!(via_board.iter().any(|&(_, frame)| frame != [0; 2]));

    let direct = render(
        &packed.bytes,
        &[(0, span.start_page, span.end_page)],
        tail,
        None,
    );
    assert_eq!(via_board, direct);
}

#[test]
fn rig_matches_decode_bit_for_bit_across_all_512_nibbles() {
    let packed_sine = pack_sample(&sample(18_648, sine_u8(512, 1400, 0))).unwrap();
    assert_eq!(packed_sine.bytes.len(), PAGE_SIZE);

    let mut stress_page = Vec::with_capacity(PAGE_SIZE);
    stress_page.extend(core::iter::repeat_n(0x77, 16));
    stress_page.extend(core::iter::repeat_n(0xff, 16));
    let pattern = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    while stress_page.len() < PAGE_SIZE {
        stress_page.extend(pattern);
    }

    let output_pair = TICKS_PER_SECOND / 48_000;
    for page in [&packed_sine.bytes[..], &stress_page[..]] {
        let decoded = decode(page);
        assert_eq!(decoded.len(), 512);
        let frames = render(page, &[(0, 0, 0)], 514 * ADPCM_PERIOD, None);
        for (k, &sample_i12) in decoded.iter().enumerate() {
            let start = (k as u64 + 1) * ADPCM_PERIOD;
            let end = (k as u64 + 2) * ADPCM_PERIOD;
            let expected = i16::try_from(((i32::from(sample_i12) * 15) >> 1) & !3).unwrap();
            let mut matched = 0usize;
            for &(at, frame) in &frames {
                if at >= output_pair && at - output_pair >= start && at <= end {
                    assert_eq!(
                        frame,
                        [expected, expected],
                        "mismatch at nibble {k} tick {at}"
                    );
                    matched += 1;
                }
            }
            assert!(matched >= 1, "no interior frame for nibble {k}");
        }
    }
}

#[test]
fn decode_nibble_clamps_out_of_range_inputs_and_resample_caps_size() {
    assert_eq!(decode_nibble(100, -10, 0xff), decode_nibble(100, 0, 0x0f));
    assert_eq!(decode_nibble(100, 49, 0x07), decode_nibble(100, 48, 0x07));
    assert_eq!(
        decode_nibble(-2000, 127, 0x0f),
        decode_nibble(-2000, 48, 0x0f)
    );
    assert_eq!(resample_to_adpcm_a(&[128; 1024], 1), Err(Error::PcmRamFull));
}

#[test]
fn packer_accepts_4095_page_boundary_and_start_1_wrap() {
    let mut exact = Packer::new();
    let max_single = vec![0i16; 4095 * 2 * PAGE_SIZE];
    let span = exact.pack_i12(&max_single).unwrap();
    assert_eq!(span.start_page, 0);
    assert_eq!(span.end_page, 4094);

    let mut wrapped = Packer::new();
    let first = wrapped.pack_i12(&[0i16; 1]).unwrap();
    assert_eq!(first.start_page, 0);
    assert_eq!(first.end_page, 0);
    let second = wrapped.pack_i12(&max_single).unwrap();
    assert_eq!(second.start_page, 1);
    assert_eq!(second.end_page, 4095);
    assert_eq!(wrapped.bytes().len(), MAX_PAGES * PAGE_SIZE);
    assert_eq!(wrapped.pack_i12(&[0i16; 1]), Err(Error::PcmRamFull));
}
