// SPDX-License-Identifier: MPL-2.0
//! Canonical expansion playback and VGM projection of synthetic samples.

use std::{collections::BTreeMap, num::NonZeroU32};

use sha2::{Digest, Sha256};
use top_music::{
    DacInstrument, Expansion, Id, Instrument, Note, Row, Sample, SampleLoop, Song, compiler,
    format,
    render::{Channel, ExpansionChannel, Options, Renderer},
    vgm,
};

fn song(expansion: Expansion) -> Song {
    let mut song = format::read_song(include_str!("fixtures/groove.topsong")).unwrap();
    song.expansion = expansion;
    if expansion == Expansion::X32 {
        song.pwm_rate = Some(16_000);
    }
    let channels = song.channel_names().len();
    let sub = &mut song.subsongs[0];
    for order in &mut sub.orders {
        order.resize(channels, Id(0));
    }
    let notes = vec![
        Row {
            note: Note::Pitch(48),
            instrument: Some(Id(0xf0)),
            ..Row::default()
        },
        Row::default(),
        Row {
            note: Note::Off,
            ..Row::default()
        },
    ];
    sub.patterns.push(BTreeMap::from([(Id(0), notes)]));
    sub.patterns
        .resize_with(channels, || BTreeMap::from([(Id(0), vec![Row::default()])]));
    let patch = DacInstrument {
        sample: Id(0),
        root_note: 48,
    };
    song.instruments.insert(
        Id(0xf0),
        if expansion == Expansion::MegaCd {
            Instrument::Pcm(patch)
        } else {
            Instrument::Pwm(patch)
        },
    );
    song.samples.insert(
        Id(0),
        Sample {
            rate: 16_000,
            pcm: vec![0, 0x20, 0x60, 0xff, 0xe0, 0x80, 0x50, 0x20],
            loop_bounds: Some(SampleLoop { start: 0, end: 8 }),
        },
    );
    song
}

#[test]
fn expansion_frame_goldens_and_vgm_headers() {
    for (expansion, clock, address, stem, digest) in [
        (
            Expansion::MegaCd,
            12_500_000u32,
            0x6c,
            ExpansionChannel::Pcm(0),
            "56c24aa40813462037e93f07b58fd79236a7fd661bd2ffab1b503d6cd72d4370",
        ),
        (
            Expansion::X32,
            23_011_361,
            0x70,
            ExpansionChannel::PwmLeft,
            "59c8b2b812fca4c3d4a8b9d18a10272d8589dae6bd2f22bb2f1c4f1becec2106",
        ),
    ] {
        let song = song(expansion);
        let renderer = Renderer::new(
            &song,
            0,
            Options {
                loops: NonZeroU32::new(2).unwrap(),
                ..Options::default()
            },
        )
        .unwrap();
        let mixed = renderer.render(None).unwrap();
        let isolated = renderer
            .render_source(Some(Channel::Expansion(stem)))
            .unwrap();
        assert_eq!(mixed.len(), isolated.len());
        assert_ne!(mixed, isolated);
        assert!(isolated.iter().any(|frame| frame[0] != 0));
        if expansion == Expansion::X32 {
            assert!(isolated.iter().all(|frame| frame[1] == 0));
        }
        let mut hash = Sha256::new();
        for [left, right] in mixed {
            hash.update(left.to_le_bytes());
            hash.update(right.to_le_bytes());
        }
        let actual = format!("{:x}", hash.finalize());
        assert_eq!(actual, digest, "{expansion:?}");
        let bytes = vgm::export(&song, 0, vgm::Format::Vgm).unwrap();
        assert_eq!(bytes[address..address + 4], clock.to_le_bytes());
        let offset = u32::from_le_bytes(bytes[0x34..0x38].try_into().unwrap()) as usize + 0x34;
        if expansion == Expansion::MegaCd {
            assert_eq!(bytes[offset..offset + 3], [0x67, 0x66, 0xc1]);
            assert_eq!(bytes[offset + 7..offset + 11], [0, 0, 127, 96]);
        } else {
            assert_eq!(bytes[offset..offset + 3], [0xb2, 0x15, 0x9f]);
        }
        let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
        let projection = vgm::project(
            &compiled.events,
            song.render_profile,
            compiled.driver.end_time(),
            compiled
                .driver
                .loop_tick()
                .map(|field| field as u64 * song.render_profile.field_ticks()),
        )
        .unwrap();
        let expected = projection
            .operations
            .into_iter()
            .filter(|op| {
                matches!(
                    op.operation,
                    vgm::Operation::Pcm(_) | vgm::Operation::Pwm { .. }
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(decode_expansion(&bytes[offset..]), expected);
        let validated = format::read_song(&toml::to_string(&song).unwrap()).unwrap();
        assert_eq!(validated, song);
    }
}

#[test]
fn wave_budget_includes_marker_run_and_start_alignment() {
    let mut song = song(Expansion::MegaCd);
    let sample = song.samples.get_mut(&Id(0)).unwrap();
    sample.loop_bounds = None;
    sample.pcm.resize(65_536, 0x80);
    let error = compiler::compile(&song, 0, compiler::Options::default()).unwrap_err();
    assert!(matches!(
        error,
        compiler::Error::Budget {
            limit: compiler::Limit::WaveRam,
            required: 65_568,
            available: 65_536,
            ..
        }
    ));
}

fn decode_expansion(data: &[u8]) -> Vec<vgm::TimedOperation> {
    use top_sound_rig::expansion::{PcmWrite, PwmPort};
    let mut at = 0;
    let mut sample = 0;
    let mut decoded = Vec::new();
    loop {
        let mut emit = |operation| decoded.push(vgm::TimedOperation { sample, operation });
        match data[at] {
            0x66 => break,
            0x50 => at += 2,
            0x52 | 0x53 => at += 3,
            0x61 => {
                sample += u32::from(u16::from_le_bytes([data[at + 1], data[at + 2]]));
                at += 3;
            }
            0x62 | 0x63 => {
                sample += if data[at] == 0x62 { 735 } else { 882 };
                at += 1;
            }
            n @ 0x70..=0x7f => {
                sample += u32::from(n - 0x6f);
                at += 1;
            }
            0xb1 => {
                emit(vgm::Operation::Pcm(PcmWrite::Register {
                    reg: data[at + 1],
                    value: data[at + 2],
                }));
                at += 3;
            }
            0xb2 => {
                let hi = data[at + 1];
                let port = [
                    PwmPort::Control,
                    PwmPort::Cycle,
                    PwmPort::Left,
                    PwmPort::Right,
                    PwmPort::Mono,
                ][usize::from(hi >> 4)];
                emit(vgm::Operation::Pwm {
                    port,
                    value: u16::from_be_bytes([hi & 15, data[at + 2]]),
                });
                at += 3;
            }
            0xc2 => {
                let address = u16::from_le_bytes([data[at + 1], data[at + 2]]);
                emit(vgm::Operation::Pcm(PcmWrite::Wave {
                    address,
                    value: data[at + 3],
                }));
                at += 4;
            }
            0x67 => {
                assert_eq!(data[at + 1..at + 3], [0x66, 0xc1]);
                let len = u32::from_le_bytes(data[at + 3..at + 7].try_into().unwrap()) as usize;
                let start = u16::from_le_bytes([data[at + 7], data[at + 8]]);
                for (offset, &value) in data[at + 9..at + 7 + len].iter().enumerate() {
                    let address = start + u16::try_from(offset).unwrap();
                    emit(vgm::Operation::Pcm(PcmWrite::Wave { address, value }));
                }
                at += 7 + len;
            }
            other => panic!("unexpected VGM command {other:#x}"),
        }
    }
    decoded
}
