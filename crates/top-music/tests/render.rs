// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use top_music::{
    RenderProfile, compiler,
    format::read_song,
    render::{Frame, MdChannel, Options, Renderer, resample_44100, wav},
};
use top_sound_rig::{EventLog, SoundRig, ticks_per_second};

const GROOVE: &str = include_str!("fixtures/groove.topsong");
const DAC: &str = include_str!("fixtures/dac.topsong");

fn hash(frames: &[Frame]) -> String {
    let mut sha = Sha256::new();
    for frame in frames {
        for sample in frame {
            sha.update(sample.to_le_bytes());
        }
    }
    format!("{:x}", sha.finalize())
}

#[test]
fn golden_pcm_at_both_rates() {
    let actual = [GROOVE, DAC].map(|fixture| {
        let song = read_song(fixture).unwrap();
        let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
        let frames = renderer.render(None).unwrap();
        assert_eq!(frames.len() as u64, renderer.frame_count());
        [hash(&frames), hash(&resample_44100(&frames))]
    });
    let hashes = actual
        .each_ref()
        .map(|row| row.each_ref().map(String::as_str));
    assert_eq!(
        hashes,
        [
            [
                "bb2cf2dca5c3ee9dc11fef6ac8bf4de321f0e83c8e6735fd3a7d8c18404804ab",
                "6c1f670f037151e1bdb2225d2c6547e60952ed6bd954eb0400ec8f8f94af1cd6",
            ],
            [
                "792b2cbdfbeb47409954948e10b0d7d72fd9d96c619783df506fffba9d86fcf3",
                "2d3f5a34d2341153bc2960a1f40772f068a83971fbda98ee87ef55016f5d59fb",
            ],
        ]
    );
}

#[test]
fn loops_preserve_feed_history_and_fade_is_applied_to_the_tail() {
    let song = read_song(GROOVE).unwrap();
    let options = Options {
        loops: 3.try_into().unwrap(),
        tail_samples: 61,
        ..Options::default()
    };
    let compiler::Compiled { events, driver, .. } =
        compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    let end = driver.end_time();
    let loop_start = driver.loop_tick().unwrap() as u64 * song.render_profile.field_mclk() * 3;
    let duration = end - loop_start;
    let music_end = end + 2 * duration;
    let hz = ticks_per_second(false);
    let music_frames = (music_end * 48_000).div_ceil(hz);
    let cut = (music_frames + options.tail_samples) * hz / 48_000;
    let mut expanded = events.window(0..end).to_vec();
    for pass in 1..3 {
        expanded.extend(events.window(loop_start..end).iter().map(|event| {
            let mut shifted = *event;
            shifted.tick += pass * duration;
            shifted
        }));
    }
    let expanded = EventLog::new(expanded).unwrap();
    let mut reference = SoundRig::new(&expanded, false);
    let mut expected = Vec::new();
    for cut in (1..cut).step_by(115_001).chain([cut]) {
        reference.render_until(cut, |_, frame| expected.push(frame));
    }
    let raw = Renderer::new(&song, 0, options)
        .unwrap()
        .render(None)
        .unwrap();
    assert_eq!(raw, expected);
    assert_eq!(raw.len() as u64, music_frames + options.tail_samples);

    let fade_samples = 137;
    let faded = Renderer::new(
        &song,
        0,
        Options {
            fade_samples,
            ..options
        },
    )
    .unwrap();
    let got = faded.render(None).unwrap();
    assert_eq!(got, faded.render(None).unwrap());
    assert_eq!(got.last(), Some(&[0, 0]));
    let fade_at = got.len() - usize::try_from(fade_samples).unwrap();
    assert_eq!(got[..=fade_at], expected[..=fade_at]);
    for (index, frame) in got.iter().enumerate().skip(fade_at) {
        let gain = i32::try_from(got.len() - index - 1).unwrap();
        assert_eq!(
            *frame,
            expected[index]
                .map(|sample| { i16::try_from(i32::from(sample) * gain / 136).unwrap() })
        );
    }
}

#[test]
fn pal_one_shot_ignores_loop_count_and_dac_has_its_own_stem() {
    let song = read_song(DAC).unwrap();
    let once = Renderer::new(&song, 0, Options::default()).unwrap();
    let three = Renderer::new(
        &song,
        0,
        Options {
            loops: 3.try_into().unwrap(),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(three.render(None).unwrap(), once.render(None).unwrap());
    let dac = once.render(Some(MdChannel::Dac)).unwrap();
    let fm6 = once.render(Some(MdChannel::Fm6)).unwrap();
    assert_eq!(dac.len(), fm6.len());
    assert!(dac[..1000].windows(2).any(|pair| pair[0] != pair[1]));
    assert_ne!(dac[..1000], fm6[..1000]);
    assert!(
        once.render(Some(MdChannel::Psg1))
            .unwrap()
            .iter()
            .all(|&frame| frame == [0, 0])
    );
}

#[test]
fn wav_round_trips_pcm_and_info_at_both_rates() {
    let frames = [[0x1234, -1234], [i16::MIN, i16::MAX]];
    for (rate, engine) in [(wav::Rate::Hz48000, 1), (wav::Rate::Hz44100, 23)] {
        let format = wav::Format {
            rate,
            render_profile: RenderProfile::Pal,
            engine,
        };
        let mut bytes = Vec::new();
        format.write(&mut bytes, &frames).unwrap();
        assert!(format.validate_frame_count(u64::from(u32::MAX)).is_err());

        let u32le = |bytes: &[u8]| u32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32le(&bytes[4..]) as usize + 8, bytes.len());
        assert_eq!(&bytes[8..12], b"WAVE");
        let mut reader = &bytes[12..];
        let mut parts = Vec::new();
        while !reader.is_empty() {
            let size = u32le(&reader[4..]) as usize;
            parts.push((&reader[..4], &reader[8..8 + size]));
            reader = &reader[8 + size.next_multiple_of(2)..];
        }
        let [(fmt, format), (list, info), (data, pcm)] = parts[..] else {
            panic!("expected fmt, LIST and data chunks");
        };
        assert_eq!(fmt, b"fmt ");
        assert_eq!(&format[..4], &[1, 0, 2, 0]);
        assert_eq!(u32le(&format[4..]), rate.hz());
        assert_eq!(u32le(&format[8..]), rate.hz() * 4);
        assert_eq!(&format[12..], &[4, 0, 16, 0]);
        assert_eq!(list, b"LIST");
        assert_eq!(&info[..8], b"INFOICMT");
        let size = u32le(&info[8..]) as usize;
        assert_eq!(info.len(), 12 + size.next_multiple_of(2));
        assert_eq!(
            &info[12..12 + size],
            format!("render_profile=md-va3-pal-v1\nengine={engine}\0").as_bytes()
        );
        assert_eq!(data, b"data");
        let read: Vec<_> = pcm
            .chunks_exact(4)
            .map(|p| {
                [
                    i16::from_le_bytes([p[0], p[1]]),
                    i16::from_le_bytes([p[2], p[3]]),
                ]
            })
            .collect();
        assert_eq!(read, frames);
    }
}
