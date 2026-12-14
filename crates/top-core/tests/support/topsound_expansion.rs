// SPDX-License-Identifier: MPL-2.0
//! Authored shared input for the expansion player L2 tests.
use alloc::{vec, vec::Vec};

use top_music::{
    DacInstrument, Effect, Expansion, Id, Instrument, Note, Row, Sample, SampleLoop, Song, format,
};

pub(super) fn music(expansion: Expansion) -> Song {
    let mut song = format::read_song(include_str!(
        "../../../top-music/tests/fixtures/groove.topsong"
    ))
    .unwrap();
    song.expansion = expansion;
    if expansion == Expansion::X32 {
        song.pwm_rate = Some(8_000);
    }
    let channels = song.channel_names().len();
    let patch = DacInstrument {
        sample: Id(0xf0),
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
    let wave = vec![0x34, 0x4c, 0xa2, 0xf0, 0xc0, 0x80, 0x5c, 0x22];
    song.samples.insert(
        Id(0xf0),
        Sample {
            rate: 16_000,
            pcm: wave,
            loop_bounds: Some(SampleLoop { start: 0, end: 8 }),
        },
    );
    let sub = &mut song.subsongs[0];
    sub.speed = 1;
    sub.grooves.clear();
    sub.orders = vec![vec![Id(0); channels]];
    sub.patterns = (0..channels)
        .map(|_| [(Id(0), vec![Row::default()])].into())
        .collect::<Vec<_>>();
    sub.patterns[10].insert(
        Id(0),
        vec![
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
        ],
    );
    song
}

/// Two-order expansion song: order 0 triggers channel 10 (`PCM1` / `PWM L`)
/// and order 1 triggers channel 11 (`PCM2` / `PWM R`) with a `B01` jump on
/// the last row, so the intro and loop segment differ and resetting to the
/// stream start cannot pass as a loop replay.
pub(super) fn music_looping(expansion: Expansion) -> Song {
    let mut song = music(expansion);
    let channels = song.channel_names().len();
    let sub = &mut song.subsongs[0];
    sub.orders = vec![vec![Id(0); channels], vec![Id(1); channels]];
    sub.patterns = (0..channels)
        .map(|_| {
            [
                (Id(0), vec![Row::default(); 2]),
                (Id(1), vec![Row::default(); 2]),
            ]
            .into()
        })
        .collect::<Vec<_>>();
    sub.patterns[10].insert(
        Id(0),
        vec![
            Row {
                note: Note::Pitch(48),
                instrument: Some(Id(0xf0)),
                ..Row::default()
            },
            Row {
                note: Note::Off,
                ..Row::default()
            },
        ],
    );
    let mut loop_end = Row {
        note: Note::Off,
        ..Row::default()
    };
    loop_end.effects[0] = Some(Effect {
        command: 0xb,
        value: 1,
    });
    sub.patterns[11].insert(
        Id(1),
        vec![
            Row {
                note: Note::Pitch(55),
                instrument: Some(Id(0xf0)),
                ..Row::default()
            },
            loop_end,
        ],
    );
    song
}
