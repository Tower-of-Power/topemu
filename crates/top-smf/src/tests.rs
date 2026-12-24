// SPDX-License-Identifier: MPL-2.0
//! The two example files and the quantity examples are those of \[1] (crate header). The
//! other files are written here.

use alloc::vec::Vec;

use super::{Division, Error, File, Message, Timed, Track};

fn chunk(kind: [u8; 4], content: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend(u32::try_from(content.len()).unwrap().to_be_bytes());
    out.extend(content);
    out
}

fn header(format: u16, tracks: u16, division: u16) -> Vec<u8> {
    let content: Vec<u8> = [format, tracks, division]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    chunk(*b"MThd", &content)
}

fn file(format: u16, division: u16, tracks: &[&[u8]]) -> Vec<u8> {
    let mut out = header(format, u16::try_from(tracks.len()).unwrap(), division);
    for track in tracks {
        out.extend(chunk(*b"MTrk", track));
    }
    out
}

const fn on(channel: u8, key: u8, velocity: u8) -> Message<'static> {
    Message::Channel {
        status: 0x90 | channel,
        data: [key, velocity],
    }
}

const fn off(channel: u8, key: u8) -> Message<'static> {
    Message::Channel {
        status: 0x80 | channel,
        data: [key, 0x40],
    }
}

const fn program(channel: u8, program: u8) -> Message<'static> {
    Message::Channel {
        status: 0xC0 | channel,
        data: [program, 0],
    }
}

/// The time and tempo events both example files start with.
const START: [u8; 15] = [
    0x00, 0xFF, 0x58, 0x04, 0x04, 0x02, 0x18, 0x08, 0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20,
];
const TIME_SIGNATURE: Message<'static> = Message::Meta {
    kind: 0x58,
    data: &[4, 2, 0x18, 8],
};
const END: [u8; 4] = [0x00, 0xFF, 0x2F, 0x00];

fn play(bytes: &[u8]) -> Vec<(u64, u64, Message<'_>)> {
    File::parse(bytes)
        .unwrap()
        .sequence()
        .map(|event| {
            let Timed {
                tick,
                microseconds,
                message,
                ..
            } = event.unwrap();
            (tick, microseconds, message)
        })
        .collect()
}

#[test]
fn the_format_0_example() {
    let mut track = START.to_vec();
    track.extend([
        0x00, 0xC0, 0x05, 0x00, 0xC1, 0x2E, 0x00, 0xC2, 0x46, 0x00, 0x92, 0x30, 0x60, 0x00, 0x3C,
        0x60, 0x60, 0x91, 0x43, 0x40, 0x60, 0x90, 0x4C, 0x20, 0x81, 0x40, 0x82, 0x30, 0x40, 0x00,
        0x3C, 0x40, 0x00, 0x81, 0x43, 0x40, 0x00, 0x80, 0x4C, 0x40,
    ]);
    track.extend(END);
    // The chunk length printed in the specification.
    assert_eq!(track.len(), 0x3B);
    // 96 ticks are a quarter note of half a second.
    assert_eq!(
        play(&file(0, 96, &[&track])),
        [
            (0, 0, TIME_SIGNATURE),
            (0, 0, Message::Tempo(500_000)),
            (0, 0, program(0, 5)),
            (0, 0, program(1, 0x2E)),
            (0, 0, program(2, 0x46)),
            (0, 0, on(2, 0x30, 0x60)),
            (0, 0, on(2, 0x3C, 0x60)),
            (96, 500_000, on(1, 0x43, 0x40)),
            (192, 1_000_000, on(0, 0x4C, 0x20)),
            (384, 2_000_000, off(2, 0x30)),
            (384, 2_000_000, off(2, 0x3C)),
            (384, 2_000_000, off(1, 0x43)),
            (384, 2_000_000, off(0, 0x4C)),
        ]
    );
}

#[test]
fn the_format_1_example() {
    let mut tempo = START.to_vec();
    tempo.extend([0x83, 0x00, 0xFF, 0x2F, 0x00]);
    let first = [
        0x00, 0xC0, 0x05, 0x81, 0x40, 0x90, 0x4C, 0x20, 0x81, 0x40, 0x4C, 0x00, 0x00, 0xFF, 0x2F,
        0x00,
    ];
    let second = [
        0x00, 0xC1, 0x2E, 0x60, 0x91, 0x43, 0x40, 0x82, 0x20, 0x43, 0x00, 0x00, 0xFF, 0x2F, 0x00,
    ];
    let third = [
        0x00, 0xC2, 0x46, 0x00, 0x92, 0x30, 0x60, 0x00, 0x3C, 0x60, 0x83, 0x00, 0x30, 0x00, 0x00,
        0x3C, 0x00, 0x00, 0xFF, 0x2F, 0x00,
    ];
    let tracks: [&[u8]; 4] = [&tempo, &first, &second, &third];
    assert_eq!(tracks.map(<[u8]>::len), [0x14, 0x10, 0x0F, 0x15]);
    assert_eq!(
        play(&file(1, 96, &tracks)),
        [
            (0, 0, TIME_SIGNATURE),
            (0, 0, Message::Tempo(500_000)),
            (0, 0, program(0, 5)),
            (0, 0, program(1, 0x2E)),
            (0, 0, program(2, 0x46)),
            (0, 0, on(2, 0x30, 0x60)),
            (0, 0, on(2, 0x3C, 0x60)),
            (96, 500_000, on(1, 0x43, 0x40)),
            (192, 1_000_000, on(0, 0x4C, 0x20)),
            (384, 2_000_000, on(0, 0x4C, 0)),
            (384, 2_000_000, on(1, 0x43, 0)),
            (384, 2_000_000, on(2, 0x30, 0)),
            (384, 2_000_000, on(2, 0x3C, 0)),
        ]
    );
}

#[test]
fn quantities() {
    for (value, bytes) in [
        (0, &[0x00][..]),
        (0x40, &[0x40]),
        (0x7F, &[0x7F]),
        (0x80, &[0x81, 0x00]),
        (0x2000, &[0xC0, 0x00]),
        (0x3FFF, &[0xFF, 0x7F]),
        (0x4000, &[0x81, 0x80, 0x00]),
        (0x10_0000, &[0xC0, 0x80, 0x00]),
        (0x1F_FFFF, &[0xFF, 0xFF, 0x7F]),
        (0x20_0000, &[0x81, 0x80, 0x80, 0x00]),
        (0x800_0000, &[0xC0, 0x80, 0x80, 0x00]),
        (0xFFF_FFFF, &[0xFF, 0xFF, 0xFF, 0x7F]),
    ] {
        let mut track = bytes.to_vec();
        track.extend([0xC0, 0x00]);
        let event = Track::new(&track).next().unwrap().unwrap();
        assert_eq!(event.delay, value);
    }
    let long = [0x81, 0x80, 0x80, 0x80, 0x00, 0xC0, 0x00];
    assert_eq!(Track::new(&long).next(), Some(Err(Error::Quantity)));
}

#[test]
fn exclusive_escape_and_unknown_meta_events() {
    let track = [
        0, 0xF0, 5, 0x43, 0x12, 0x00, 0x07, 0xF7, 1, 0xF7, 1, 0xFC, 2, 0xFF, 0x60, 2, 0xAA, 0xBB,
        3, 0xFF, 0x51, 4, 0x01, 0x02, 0x03, 0x99, 0, 0xFF, 0x2F, 0, 0xEE,
    ];
    let messages: Vec<_> = Track::new(&track)
        .map(|event| {
            let event = event.unwrap();
            (event.delay, event.message)
        })
        .collect();
    assert_eq!(
        messages,
        [
            (0, Message::Exclusive(&[0x43, 0x12, 0x00, 0x07, 0xF7])),
            (1, Message::Escape(&[0xFC])),
            (
                2,
                Message::Meta {
                    kind: 0x60,
                    data: &[0xAA, 0xBB]
                }
            ),
            (3, Message::Tempo(0x01_0203)),
        ]
    );
}

// 1 tick at tempo 10 and division 3 is 3 1/3 microseconds. Three ticks in different events
// make 10 exactly, also when a tempo change falls between them.
#[test]
fn time_keeps_its_fraction() {
    let tempo = |delay: u8, value: u8| [delay, 0xFF, 0x51, 3, 0, 0, value];
    let mut track = tempo(0, 10).to_vec();
    track.extend(tempo(1, 10));
    track.extend(tempo(1, 20));
    track.extend(tempo(1, 10));
    track.extend(tempo(2, 10));
    let bytes = file(0, 3, &[&track]);
    let times: Vec<_> = play(&bytes).iter().map(|event| event.1).collect();
    // 0, 3.33, 6.67, 13.33, 20.
    assert_eq!(times, [0, 3, 6, 13, 20]);
}

#[test]
fn frame_based_time_ignores_the_tempo() {
    // 25 frames of 40 ticks: 1 ms per tick (the example of [1]).
    let track = [0, 0xFF, 0x51, 3, 0, 0, 1, 100, 0xC0, 0];
    assert_eq!(
        play(&file(0, 0xE728, &[&track]))[1],
        (100, 100_000, program(0, 0))
    );
    // Bit resolution of 30 frames is E250 ([1]): 2400 ticks per second.
    let track = [0x92, 0x60, 0xC0, 0];
    let bytes = file(0, 0xE250, &[&track]);
    let parsed = File::parse(&bytes).unwrap();
    assert_eq!(
        parsed.division(),
        Division::Frames {
            rate: 30,
            ticks: 80
        }
    );
    assert_eq!(play(&bytes), [(2400, 1_000_000, program(0, 0))]);
    // Drop frame, written as -29: 30 frames take 1.001 seconds.
    assert_eq!(
        play(&file(0, 0xE350, &[&track])),
        [(2400, 1_001_000, program(0, 0))]
    );
}

#[test]
fn chunks_of_other_types_and_long_headers_are_accepted() {
    let mut bytes = chunk(*b"MThd", &[0, 1, 0, 2, 0, 96, 1, 2, 3]);
    bytes.extend(chunk(*b"XYZW", &[1, 2, 3]));
    bytes.extend(chunk(*b"MTrk", &[0, 0xC0, 1]));
    bytes.extend(chunk(*b"MTrx", &[]));
    bytes.extend(chunk(*b"MTrk", &[0, 0xC1, 2]));
    // Past the declared tracks nothing is read.
    bytes.extend(chunk(*b"MTrk", &[0, 0xC2, 3]));
    bytes.extend(b"MTrk");
    let parsed = File::parse(&bytes).unwrap();
    assert_eq!(parsed.tracks(), 2);
    assert!(parsed.track(2).is_none());
    assert_eq!(parsed.track(1).unwrap().count(), 1);
    assert_eq!(play(&bytes), [(0, 0, program(0, 1)), (0, 0, program(1, 2))]);
    assert!(play(&header(1, 0, 96)).is_empty());
}

#[test]
fn bad_files_are_refused() {
    let refuse = |bytes: &[u8]| File::parse(bytes).unwrap_err();
    assert_eq!(refuse(&[]), Error::Header);
    assert_eq!(refuse(&chunk(*b"RIFF", &[0; 6])), Error::Header);
    assert_eq!(refuse(&chunk(*b"MThd", &[0; 5])), Error::Header);
    assert_eq!(refuse(&header(2, 1, 96)), Error::Format);
    assert_eq!(refuse(&header(0, 2, 96)), Error::Format);
    assert_eq!(refuse(&header(0, 1, 0)), Error::Division);
    assert_eq!(refuse(&header(0, 1, 0xE200)), Error::Division);
    assert_eq!(refuse(&header(0, 1, 0xE450)), Error::Division);
    assert_eq!(refuse(&header(0, 1, 96)), Error::MissingTrack);
    let whole = file(0, 96, &[&[0, 0xC0, 1]]);
    assert_eq!(refuse(&whole[..whole.len() - 1]), Error::Truncated);
}

#[test]
fn bad_events_end_the_track() {
    let refuse = |track: &[u8]| {
        let mut events = Track::new(track);
        let error = events.find_map(Result::err).unwrap();
        assert_eq!(events.next(), None);
        error
    };
    // No status yet; running status does not pass a meta or an exclusive event.
    assert_eq!(refuse(&[0, 0x40, 0x40]), Error::MissingStatus);
    assert_eq!(
        refuse(&[0, 0xC0, 1, 0, 0xFF, 1, 0, 0, 2]),
        Error::MissingStatus
    );
    assert_eq!(
        refuse(&[0, 0xC0, 1, 0, 0xF0, 0, 0, 2]),
        Error::MissingStatus
    );
    assert_eq!(refuse(&[0, 0xF8]), Error::Status);
    assert_eq!(refuse(&[0, 0x90, 0x40, 0x80]), Error::Status);
    assert_eq!(refuse(&[0, 0xC0, 0x80]), Error::Status);
    assert_eq!(refuse(&[0, 0xFF, 0x80, 0]), Error::Meta);
    assert_eq!(refuse(&[0, 0xFF, 0x51, 2, 1, 2]), Error::Meta);
    for cut in [
        &[0x81][..],
        &[0],
        &[0, 0x90, 1],
        &[0, 0xFF],
        &[0, 0xF0, 2, 1],
    ] {
        assert_eq!(refuse(cut), Error::Truncated);
    }
}

#[test]
fn an_error_ends_the_sequence_after_the_good_events() {
    let bytes = file(1, 96, &[&[0, 0xC0, 1, 5, 0xF8], &[0, 0xC1, 2, 9, 0xC1, 3]]);
    let events: Vec<_> = File::parse(&bytes)
        .unwrap()
        .sequence()
        .map(|event| event.map(|e| e.message))
        .collect();
    assert_eq!(events, [Ok(program(0, 1)), Err(Error::Status)]);
}

// Every one-byte change and every cut of a small file is read to the end without a panic,
// and a sequence never returns more events than the file has bytes.
#[test]
fn damaged_files_never_panic() {
    let mut track = START.to_vec();
    track.extend([0, 0x90, 1, 2, 5, 3, 4, 0, 0xF0, 2, 1, 0xF7]);
    track.extend(END);
    let good = file(1, 96, &[&track, &[7, 0xC0, 1]]);
    let read = |bytes: &[u8]| {
        if let Ok(parsed) = File::parse(bytes) {
            assert!(parsed.sequence().count() <= bytes.len());
        }
    };
    for at in 0..good.len() {
        read(&good[..at]);
        for value in 0..=255 {
            let mut bad = good.clone();
            bad[at] = value;
            read(&bad);
        }
    }
    read(&[0xFF; 64]);
}
