// SPDX-License-Identifier: MPL-2.0
//! Table of contents, play, stop, pause and position.
use super::*;
use crate::cd::deemphasis::Deemphasis;
use crate::clock::GRID_HZ;

const MS: u64 = 1000 * US;
const TRACK_2: u32 = 330;
pub(super) const TRACK_3: u32 = 480;
const END: u32 = 700;

/// Data, then two audio tracks. The first of them has a pregap of 30 frames.
/// The symbols are different at each place and in each frame.
pub(super) fn subcode(frame: u32) -> [u8; 96] {
    core::array::from_fn(|index| (index as u32 * 5 + frame * 29) as u8)
}

pub(super) fn mixed() -> Drive {
    tracks(&[(0, 150, true), (300, TRACK_2, false), (480, TRACK_3, false)])
}

pub(super) fn tracks(list: &[(u32, u32, bool)]) -> Drive {
    let tracks: Vec<_> = list
        .iter()
        .map(|&(start, index_one, data)| CdTrack {
            start,
            index_one,
            data,
        })
        .collect();
    let sectors: Vec<_> = (0..END)
        .map(|frame| CdSector {
            raw: raw(frame),
            subcode: subcode(frame),
        })
        .collect();
    let disc = CdMedia::new(tracks.into(), END).and_then(|disc| disc.with_sectors(sectors.into()));
    assert!(disc.is_some());
    Drive {
        cd: Cd::new(),
        disc,
    }
}

/// Advance to `until` with the sound. Equal levels in a row are one.
fn listen(cd: &mut Drive, until: u64, slice: u64) -> Vec<(u64, [i16; 2])> {
    let mut levels: Vec<(u64, [i16; 2])> = Vec::new();
    while cd.now < until {
        let event = cd.next_event().unwrap_or(until);
        let time = event.min(until).min(cd.now + slice);
        cd.cd.sound(time, |time, level| {
            if levels.last().is_none_or(|last| last.1 != level) {
                levels.push((time, level));
            }
        });
        cd.advance(time);
        assert!(cd.next_event().is_none_or(|event| event > time));
    }
    levels
}

fn sample(frame: u32, index: usize) -> [i16; 2] {
    let raw = raw(frame);
    [0, 2].map(|side| i16::from_le_bytes([raw[index * 4 + side], raw[index * 4 + side + 1]]))
}

/// Send a play of the frames from `first` to the one before `end`.
pub(super) fn send_play(cd: &mut Drive, command: u8, first: u32, end: u32, repeat: u8) {
    for value in decimal_frames(first).into_iter().chain(decimal_frames(end)) {
        cd.write(0x04c4, value);
    }
    cd.write(0x04c4, repeat);
    cd.write(0x04c4, 0);
    cd.write(0x04c2, command);
}

/// Play, and return the time when the sound starts.
pub(super) fn play(cd: &mut Drive, first: u32, end: u32, repeat: u8) -> u64 {
    send_play(cd, PLAY | WITH_ANSWER, first, end, repeat);
    finish(cd);
    packets(cd);
    cd.play.frame_at
}

fn position(cd: &mut Drive) -> Vec<[u8; 4]> {
    cd.write(0x04c4, 1);
    for _ in 1..PARAMETERS {
        cd.write(0x04c4, 0);
    }
    cd.write(0x04c2, POSITION | WITH_ANSWER);
    let Some(time) = cd.answer_at else {
        panic!("no command runs");
    };
    cd.advance(time);
    packets(cd)
}

/// Run the command that waits, whatever else happens before it.
fn ask(cd: &mut Drive, command: u8) -> Vec<[u8; 4]> {
    send(cd, command);
    let Some(time) = cd.answer_at else {
        panic!("no command runs");
    };
    cd.advance(time);
    packets(cd)
}

#[test]
fn the_table_of_contents_of_a_mixed_disc() {
    let mut cd = mixed();
    assert_eq!(
        answer(&mut cd, TABLE_OF_CONTENTS | WITH_ANSWER),
        [
            [0x00, 0x00, 0, 0],
            [0x16, 0x41, 0xa0, 0],
            [0x17, 0x01, 0, 0],
            [0x16, 0x41, 0xa1, 0],
            [0x17, 0x03, 0, 0],
            [0x16, 0x41, 0xa2, 0],
            [0x17, 0x00, 0x09, 0x25],
            [0x16, 0x41, 0x01, 0],
            [0x17, 0x00, 0x02, 0x00],
            [0x16, 0x01, 0x02, 0],
            [0x17, 0x00, 0x04, 0x30],
            [0x16, 0x01, 0x03, 0],
            [0x17, 0x00, 0x06, 0x30],
        ]
    );
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
}

/// The mixed disc with these control bits.
fn with_controls(controls: [u8; 3]) -> Drive {
    let mut cd = mixed();
    cd.disc = cd
        .disc
        .take()
        .and_then(|disc| disc.with_controls(controls.into()));
    assert!(cd.disc.is_some());
    cd
}

#[test]
fn the_control_bits_of_the_tracks() {
    let mut cd = with_controls([6, 3, 8]);
    let entries = answer(&mut cd, TABLE_OF_CONTENTS);
    let bits: Vec<_> = entries.iter().step_by(2).map(|entry| entry[1]).collect();
    assert_eq!(bits, [0x61, 0x61, 0x61, 0x61, 0x31, 0x81]);
    for (first, bits) in [(TRACK_2, 0x31), (TRACK_3, 0x81)] {
        let mut cd = with_controls([6, 3, 8]);
        let start = play(&mut cd, first, END, 0);
        cd.advance(start + MS);
        assert_eq!(position(&mut cd)[1][1], bits);
    }
}

/// What the filter makes of the frames from `first` to the one before `end`.
fn filtered(first: u32, end: u32) -> Vec<[i16; 2]> {
    let mut filter = Deemphasis::OFF;
    let frames = (first..end).flat_map(|frame| {
        let mut frame = raw(frame);
        filter.run(&mut frame);
        frame
    });
    let bytes: Vec<u8> = frames.collect();
    let pair = |bytes: &[u8]| [[bytes[0], bytes[1]], [bytes[2], bytes[3]]];
    bytes
        .chunks_exact(4)
        .map(|bytes| pair(bytes).map(i16::from_le_bytes))
        .collect()
}

/// The level at each sample from `start`.
fn heard(cd: &mut Drive, start: u64, frames: u64, slice: u64) -> Vec<[i16; 2]> {
    let levels = listen(cd, start + frames * CD_SECTOR, slice);
    let level = |sample: u64| {
        let time = start + (sample * GRID_HZ).div_ceil(44_100);
        let next = levels.partition_point(|level| level.0 <= time);
        levels[next - 1].1
    };
    (0..frames * 588).map(level).collect()
}

#[test]
fn a_track_with_pre_emphasis_goes_through_the_filter() {
    let plain = |first, end| -> Vec<_> {
        let pairs = (first..end).flat_map(|frame| (0..588).map(move |index| sample(frame, index)));
        pairs.collect()
    };
    let first = TRACK_3 - 3;
    // The filter runs on through the frames of a track, and ends with it.
    let mut expected = filtered(first, TRACK_3);
    expected.extend(plain(TRACK_3, TRACK_3 + 2));
    for slice in [u64::MAX / 2, CD_SECTOR / 7 + 11] {
        let mut cd = with_controls([4, 1, 0]);
        let start = play(&mut cd, first, END, 0);
        assert_eq!(heard(&mut cd, start, 5, slice), expected);
        // Other control bits, or none, leave each sample alone.
        for mut cd in [with_controls([6, 2, 8]), mixed()] {
            let start = play(&mut cd, first, END, 0);
            assert_eq!(heard(&mut cd, start, 5, slice), plain(first, TRACK_3 + 2));
        }
    }
}

#[test]
fn the_filter_starts_anew_in_each_round_and_goes_on_after_a_pause() {
    let mut cd = with_controls([4, 0, 1]);
    let start = play(&mut cd, TRACK_3, TRACK_3 + 2, 1);
    let round = 2 * CD_SECTOR + cd.play.back;
    let expected = filtered(TRACK_3, TRACK_3 + 2);
    assert_eq!(heard(&mut cd, start, 2, u64::MAX / 2), expected);
    listen(&mut cd, start + round - 1, u64::MAX / 2);
    assert_eq!(cd.play.deemphasis, Deemphasis::OFF);
    assert_eq!(
        heard(&mut cd, start + round, 1, u64::MAX / 2),
        expected[..588]
    );

    let mut cd = with_controls([4, 0, 1]);
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start + MS);
    ask(&mut cd, 0xa5);
    let filter = cd.play.deemphasis;
    cd.advance(start + 20 * MS);
    ask(&mut cd, 0xa7);
    assert_eq!(cd.play.deemphasis, filter);
    let next = cd.play.frame_at + CD_SECTOR;
    listen(&mut cd, next, u64::MAX / 2);
    assert_eq!(heard(&mut cd, next, 1, u64::MAX / 2), expected[588..]);
    ask(&mut cd, 0x84);
    assert_eq!(cd.play.deemphasis, Deemphasis::OFF);
}

#[test]
fn an_audio_disc_with_the_most_tracks() {
    let list: Vec<_> = (0..99)
        .map(|n| (if n == 0 { 0 } else { 150 + n * 5 }, 150 + n * 5, false))
        .collect();
    let mut cd = tracks(&list);
    // Without the answer bit the entries come alone.
    let packets = answer(&mut cd, TABLE_OF_CONTENTS);
    assert_eq!(packets.len(), 2 * 102);
    assert_eq!(packets[..2], [[0x16, 0x01, 0xa0, 0], [0x17, 0x01, 0, 0]]);
    assert_eq!(packets[3], [0x17, 0x99, 0, 0]);
    // Track 10 starts at 00:02:45, and track 99 at 00:08:40.
    assert_eq!(
        packets[24..26],
        [[0x16, 0x01, 0x10, 0], [0x17, 0, 0x02, 0x45]]
    );
    assert_eq!(
        packets[202..],
        [[0x16, 0x01, 0x99, 0], [0x17, 0, 0x08, 0x40]]
    );
}

#[test]
fn the_table_of_contents_replaces_the_answers_and_interrupts() {
    let mut cd = mixed();
    cd.write(0x04c0, REQUEST_ENABLE);
    send(&mut cd, 0xa0);
    finish(&mut cd);
    cd.read(0x04c2);
    send(&mut cd, TABLE_OF_CONTENTS | BOTH);
    finish(&mut cd);
    assert!(cd.interrupt());
    // The rest of a packet that was begun, the answer and six entries.
    assert_eq!(cd.waiting, 3 + 4 + 6 * 8);
    // A missing or changed disc comes without the interrupt.
    for inserted in [false, true] {
        let mut cd = mixed();
        cd.write(0x04c0, REQUEST_ENABLE);
        cd.set_disc(inserted);
        send(&mut cd, TABLE_OF_CONTENTS | BOTH);
        finish(&mut cd);
        assert!(!cd.interrupt());
        let packet = if inserted {
            [0x21, 0x08, 0, 0]
        } else {
            [0x00, 0x09, 0, 0]
        };
        assert_eq!(packets(&mut cd), [packet]);
    }
    // Without the answer bit nothing reports them.
    let mut cd = Drive::new(false);
    assert_eq!(answer(&mut cd, TABLE_OF_CONTENTS), [[0; 4]; 0]);
}

#[test]
fn a_disc_that_stands_turns_before_its_entries() {
    let mut cd = mixed();
    answer(&mut cd, STOP);
    settle(&mut cd);
    packets(&mut cd);
    send(&mut cd, TABLE_OF_CONTENTS | BOTH);
    finish(&mut cd);
    let start = cd.now;
    assert_eq!(packets(&mut cd), [[0x00, STANDS, 0, 0]]);
    for entry in 0..6 {
        acknowledge(&mut cd);
        finish(&mut cd);
        assert_eq!(cd.now, start + (2890 + entry * 40) * MS);
        assert!(cd.interrupt());
        assert_eq!(packets(&mut cd).len(), 2);
    }
    assert_eq!(cd.next_event(), None);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
    // The question for the state leaves the entries alone, another command
    // ends them.
    for (command, left) in [(0xa0, true), (0xa1, false)] {
        answer(&mut cd, STOP);
        settle(&mut cd);
        answer(&mut cd, TABLE_OF_CONTENTS);
        ask(&mut cd, command);
        assert_eq!(cd.next_event().is_some(), left);
        settle(&mut cd);
        packets(&mut cd);
    }
}

#[test]
fn one_second_has_44100_samples() {
    // Slices as the mixer cuts them do not change a time.
    for slice in [u64::MAX / 2, crate::mixer::PAIR] {
        let mut cd = mixed();
        let start = play(&mut cd, TRACK_3, TRACK_3 + 75, 0);
        let levels = listen(&mut cd, start + GRID_HZ + 5000 * US, slice);
        assert_eq!(levels.len(), 1 + 44_100 + 1);
        assert_eq!(levels[0].1, [0; 2]);
        for (index, level) in levels[1..=44_100].iter().enumerate() {
            let time = (index as u64 * GRID_HZ).div_ceil(44_100);
            let expected = sample(TRACK_3 + index as u32 / 588, index % 588);
            assert_eq!(*level, (start + time, expected));
        }
        assert_eq!(levels[44_101], (start + GRID_HZ, [0; 2]));
        assert_eq!(packets(&mut cd), [[0x07, HOLDS, 0, 0]]);
        assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
        assert_eq!(position(&mut cd), [[0x01, HOLDS, 0, 0]]);
    }
}

#[test]
fn a_pause_goes_on_at_the_same_sample() {
    let end = TRACK_3 + 20;
    let mut plain = mixed();
    let start = play(&mut plain, TRACK_3, end, 0);
    let plain = listen(&mut plain, start + 400 * MS, u64::MAX / 2);

    let mut cd = mixed();
    assert_eq!(play(&mut cd, TRACK_3, end, 0), start);
    let mut levels = listen(&mut cd, start + 50 * MS + 7, u64::MAX / 2);
    send(&mut cd, PAUSE | WITH_ANSWER);
    levels.extend(listen(&mut cd, start + 60 * MS, u64::MAX / 2));
    let paused = start + 50 * MS + 7 + SHORT_ANSWER_TIME;
    assert_eq!(packets(&mut cd), [[0x00, PLAYS, 0, 0]]);
    assert_eq!(cd.next_event(), Some(paused + 77 * MS));
    levels.extend(listen(&mut cd, start + 150 * MS, u64::MAX / 2));
    assert_eq!(packets(&mut cd), [[0x12, HOLDS, 0, 0]]);
    // No position in a pause, and a second pause has nothing to end.
    assert_eq!(cd.play.position(), None);
    send(&mut cd, PAUSE | WITH_ANSWER);
    levels.extend(listen(&mut cd, start + 200 * MS, u64::MAX / 2));
    assert_eq!(packets(&mut cd), [[0x00, HOLDS, 0, 0]]);
    send(&mut cd, RESUME | WITH_ANSWER);
    let resumed = cd.now + SHORT_ANSWER_TIME;
    levels.extend(listen(&mut cd, start + 700 * MS, u64::MAX / 2));
    assert_eq!(packets(&mut cd), [[0x00, HOLDS, 0, 0], [0x07, HOLDS, 0, 0]]);

    // Take the pause out: the sound is the same, each level at its time.
    levels.dedup_by(|next, last| next.1 == last.1);
    let mut joined: Vec<_> = levels
        .into_iter()
        .filter(|(time, _)| !(paused..resumed).contains(time))
        .map(|(time, level)| {
            (
                if time < resumed {
                    time
                } else {
                    time - (resumed - paused)
                },
                level,
            )
        })
        .collect();
    joined.dedup_by(|next, last| next.1 == last.1);
    assert_eq!(joined, plain);
}

#[test]
fn a_pause_without_play() {
    let mut cd = mixed();
    assert_eq!(answer(&mut cd, 0xa5), [[0x00, IDLE, 0, 0]]);
    assert_eq!(cd.next_event(), None);
    // It ends a read with the packet of a pause.
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
    packets(&mut cd);
    assert_eq!(answer(&mut cd, 0xa5), [[0x00, READS, 0, 0]]);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x12, HOLDS, 0, 0]]);
    assert_eq!(cd.next_event(), None);
    // Without the answer bit the pause works in silence.
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    acknowledge(&mut cd);
    assert_eq!(answer(&mut cd, PAUSE), [[0; 4]; 0]);
    assert_eq!(cd.next_event(), None);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
    acknowledge(&mut cd);
    assert_eq!(answer(&mut cd, RESUME), [[0; 4]; 0]);
    assert_eq!(ask(&mut cd, 0xa0), [[0x00, PLAYS, 0, 0]]);
}

#[test]
fn a_repeat_goes_back_without_a_packet() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, TRACK_3 + 3, 1);
    let turn = 3 * CD_SECTOR + cd.play.back;
    let levels = listen(&mut cd, start + 2 * turn, u64::MAX / 2);
    assert_eq!(levels.len(), 1 + 2 * (3 * 588 + 1));
    for round in [0, 1] {
        let first = 1 + round * (3 * 588 + 1);
        let time = start + round as u64 * turn;
        assert_eq!(levels[first], (time, sample(TRACK_3, 0)));
        assert_eq!(levels[first + 3 * 588], (time + 3 * CD_SECTOR, [0; 2]));
    }
    assert_eq!(packets(&mut cd).len(), 0);
    // A pause while the pickup goes back does not stop it.
    cd.advance(start + 2 * turn + 3 * CD_SECTOR + MS);
    ask(&mut cd, 0xa5);
    cd.advance(start + 3 * turn + 20 * MS);
    send(&mut cd, 0xa7);
    let resumed = cd.now + SHORT_ANSWER_TIME;
    let levels = listen(&mut cd, resumed + MS, u64::MAX / 2);
    assert_eq!(levels[1], (resumed, sample(TRACK_3, 0)));
}

#[test]
fn the_position_in_a_track() {
    for (first, frames, expected) in [
        // In the pregap the time in the track counts down.
        (
            300,
            10,
            [
                [0x18, 0x01, 0x02, 0],
                [0x19, 0, 0, 0x20],
                [0x19, 0, 0, 0x04],
                [0x20, 0x10, 0, 0],
            ],
        ),
        (
            300,
            30,
            [
                [0x18, 0x01, 0x02, 1],
                [0x19, 0, 0, 0],
                [0x19, 0, 0, 0x04],
                [0x20, 0x30, 0, 0],
            ],
        ),
        (
            TRACK_3,
            88,
            [
                [0x18, 0x01, 0x03, 1],
                [0x19, 0, 0x01, 0x13],
                [0x19, 0, 0, 0x07],
                [0x20, 0x43, 0, 0],
            ],
        ),
    ] {
        let mut cd = mixed();
        let start = play(&mut cd, first, END, 0);
        cd.advance(start + frames * CD_SECTOR - ANSWER_TIME);
        let packets = position(&mut cd);
        assert_eq!(packets[0], [0x00, PLAYS, 0, 0]);
        assert_eq!(packets[1..], expected);
    }
    // Data after audio is silent, and its packet says that it is data.
    let mut cd = tracks(&[(0, 150, false), (300, 300, true)]);
    let start = play(&mut cd, 299, END, 0);
    let levels = listen(&mut cd, start + 2 * CD_SECTOR - ANSWER_TIME, u64::MAX / 2);
    assert_eq!(levels.last(), Some(&(start + CD_SECTOR, [0; 2])));
    assert_eq!(position(&mut cd)[1], [0x18, 0x41, 0x02, 1]);
}

#[test]
fn a_position_that_is_refused() {
    let mut cd = mixed();
    // Nothing plays. The refusal comes without the answer bit too.
    assert_eq!(answer(&mut cd, POSITION), [[0x01, IDLE, 0, 0]]);
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    // The first parameter is not one.
    assert_eq!(ask(&mut cd, POSITION | WITH_ANSWER), [[0x01, PLAYS, 0, 0]]);
    acknowledge(&mut cd);
    cd.write(0x04c4, 1);
    for _ in 1..PARAMETERS {
        cd.write(0x04c4, 0);
    }
    cd.write(0x04c2, POSITION);
    cd.advance(start + 100 * MS);
    assert_eq!(packets(&mut cd).len(), 0);
    let mut cd = Drive::new(false);
    assert_eq!(answer(&mut cd, POSITION), [[0x00, NO_DISC, 0, 0]]);
}

#[test]
fn ranges_of_a_play() {
    let after = |first, end| {
        let mut cd = mixed();
        send_play(&mut cd, PLAY | WITH_ANSWER, first, end, 0);
        finish(&mut cd);
        let state = cd.state_with(cd.disc.as_ref());
        (packets(&mut cd), state, cd.play.first, cd.play.end)
    };
    let accepted = || vec![[0x00, IDLE, 0, 0]];
    assert_eq!(after(300, 400), (accepted(), PLAYS, 300, 400));
    assert_eq!(after(TRACK_3, 5000), (accepted(), PLAYS, TRACK_3, END));
    // Data does not play. An empty range plays nothing.
    assert_eq!(after(0, 400), (accepted(), HOLDS, 0, 0));
    assert_eq!(after(299, 400), (accepted(), HOLDS, 0, 0));
    assert_eq!(after(400, 400), (accepted(), IDLE, 0, 0));
    assert_eq!(after(END, END + 5), (accepted(), IDLE, 0, 0));
    // The lead-in is not on the disc.
    let mut cd = tracks(&[(0, 150, false)]);
    let start = play(&mut cd, 0, 151, 0);
    assert_eq!(cd.play.first, 150);
    // Something that is not a position leaves the play alone.
    cd.advance(start);
    for _ in 0..PARAMETERS {
        cd.write(0x04c4, 0x0a);
    }
    cd.write(0x04c2, PLAY | WITH_ANSWER);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x01, PLAYS, 0, 0]]);
    assert!(cd.play.plays());
}

#[test]
fn requests_of_a_play() {
    for (command, request, line) in [
        (PLAY, false, false),
        (PLAY | WITH_INTERRUPT, false, false),
        (PLAY | WITH_ANSWER, true, false),
        (PLAY | BOTH, true, true),
    ] {
        let mut cd = mixed();
        cd.write(0x04c0, REQUEST_ENABLE);
        send_play(&mut cd, command, TRACK_3, TRACK_3 + 1, 0);
        finish(&mut cd);
        assert_eq!(cd.read(0x04c0) & REQUEST != 0, request, "{command:02x}");
        assert_eq!(cd.interrupt(), line);
        acknowledge(&mut cd);
        settle(&mut cd);
        // The end of the play needs only the interrupt bit.
        assert_eq!(cd.interrupt(), command & WITH_INTERRUPT != 0);
        assert_eq!(packets(&mut cd).last(), Some(&[0x07, HOLDS, 0, 0]));
    }
    // A changed disc plays although the answer reports the change.
    let mut cd = mixed();
    cd.change_disc();
    send_play(&mut cd, PLAY | WITH_ANSWER, TRACK_3, END, 0);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
    assert!(cd.play.plays());
    let mut cd = Drive::new(false);
    send_play(&mut cd, PLAY | WITH_ANSWER, TRACK_3, END, 0);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x00, NO_DISC, 0, 0]]);
    assert_eq!(cd.next_event(), None);
}

#[test]
fn a_command_waits_for_the_sound_of_a_play() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    acknowledge(&mut cd);
    send(&mut cd, 0xa0);
    assert_eq!(cd.answer_at, Some(start));
    cd.advance(start - 1);
    assert_eq!(cd.read(0x04c0), 0);
    cd.advance(start);
    assert_eq!(packets(&mut cd), [[0x00, PLAYS, 0, 0]]);
}

#[test]
fn a_stop_and_what_waits_for_it() {
    let stopped = || {
        let mut cd = mixed();
        let start = play(&mut cd, TRACK_3, END, 0);
        cd.advance(start + 50 * MS);
        // It answers without the answer bit.
        assert_eq!(ask(&mut cd, STOP), [[0x00, PLAYS, 0, 0]]);
        cd
    };
    let mut cd = stopped();
    let start = cd.now;
    assert_eq!(cd.next_event(), Some(start + 850 * MS));
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x11, STANDS, 0, 0]]);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, STANDS, 0, 0]]);
    // A second one is shorter.
    answer(&mut cd, STOP);
    assert_eq!(cd.next_event(), Some(cd.now + 150 * MS));

    // A command in between waits, and answers ahead of the end.
    let mut cd = stopped();
    send(&mut cd, 0xa0);
    assert_eq!(cd.next_event(), Some(cd.now + 850 * MS));
    settle(&mut cd);
    assert_eq!(
        packets(&mut cd),
        [[0x00, STANDS, 0, 0], [0x11, STANDS, 0, 0]]
    );
    // A read, a play and a table of contents drop the end.
    let mut cd = stopped();
    let start = read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    assert_eq!(packets(&mut cd), [[0x00, STANDS, 0, 0]]);
    let wait = sector_at(&cd) - start - 1900 * MS;
    assert!(wait < drive::turn(150));
    let mut cd = stopped();
    play(&mut cd, TRACK_3, END, 0);
    let wait = cd.play.frame_at + CD_SECTOR - cd.now - 2200 * MS;
    assert!(wait < drive::turn(TRACK_3));
    let mut cd = stopped();
    send(&mut cd, TABLE_OF_CONTENTS | WITH_ANSWER);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x00, STANDS, 0, 0]]);
    // The end of a pause is not dropped.
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    ask(&mut cd, 0xa5);
    send_play(&mut cd, PLAY | WITH_ANSWER, TRACK_3, END, 0);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x00, HOLDS, 0, 0], [0x12, HOLDS, 0, 0]]);
}

#[test]
fn a_read_ends_a_play() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    assert_eq!(packets(&mut cd), [[0x00, PLAYS, 0, 0]]);
    assert_eq!(cd.play.next_event(), None);
    // It takes the end of a play out of the queue, but not a packet that
    // software began to read.
    for begun in [false, true] {
        let mut cd = mixed();
        send_play(&mut cd, PLAY | WITH_ANSWER, TRACK_3, TRACK_3 + 1, 0);
        settle(&mut cd);
        send(&mut cd, 0xa0);
        finish(&mut cd);
        if begun {
            for _ in 0..5 {
                cd.read(0x04c2);
            }
        }
        read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
        let state = [0x00, HOLDS, 0, 0];
        if begun {
            assert_eq!([(); 3].map(|()| cd.read(0x04c2)), [HOLDS, 0, 0]);
            assert_eq!(packets(&mut cd), [state, state]);
        } else {
            assert_eq!(packets(&mut cd), [[0; 4], state, state]);
        }
    }
}

#[test]
fn a_reset_or_another_disc_stops_a_play() {
    for reset in [false, true] {
        for command in [0xa1, 0xa5] {
            let mut cd = mixed();
            let start = play(&mut cd, TRACK_3, END, 0);
            cd.advance(start);
            ask(&mut cd, command);
            if reset {
                cd.write(0x04c0, RESET);
                assert_eq!(cd.next_event(), None);
            } else {
                cd.set_disc(true);
            }
            assert_eq!(cd.play.next_event(), None);
            let packet = if reset {
                [0x00, HOLDS, 0, 0]
            } else {
                [0x21, 0x08, 0, 0]
            };
            assert_eq!(ask(&mut cd, 0xa0)[0], packet);
        }
    }
    // A stop is over at once.
    let mut cd = mixed();
    answer(&mut cd, STOP);
    cd.write(0x04c0, RESET);
    assert_eq!(cd.next_event(), None);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, STANDS, 0, 0]]);
}

#[test]
fn a_host_that_cannot_read_stops_the_sound() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    let empty = CdMedia::new(vec![track].into(), END);
    assert!(cd.cd.advance(start + 5, empty.as_ref()).is_err());
    assert_eq!((cd.now, cd.next_event()), (start, Some(start)));
    assert!(cd.validate(start).is_ok());
    let levels = listen(&mut cd, start + 5, u64::MAX / 2);
    assert_eq!(levels.last(), Some(&(start, sample(TRACK_3, 0))));
}

#[test]
fn a_host_that_fails_in_the_middle_changes_nothing() {
    let run = |fails: bool| {
        let mut cd = mixed();
        let start = play(&mut cd, TRACK_3, TRACK_3 + 4, 0);
        let mut levels = listen(&mut cd, start + 2 * CD_SECTOR - 1, u64::MAX / 2);
        if fails {
            let track = CdTrack {
                start: 0,
                index_one: 150,
                data: false,
            };
            let empty = CdMedia::new(vec![track].into(), END);
            // As the owner does: the sound up to the event, then the event.
            let time = start + 2 * CD_SECTOR;
            cd.cd.sound(time, |time, level| levels.push((time, level)));
            for _ in 0..2 {
                assert!(cd.cd.advance(time, empty.as_ref()).is_err());
                assert_eq!(cd.next_event(), Some(time));
                assert!(cd.validate(time).is_ok());
            }
        }
        levels.extend(listen(&mut cd, start + 5 * CD_SECTOR, u64::MAX / 2));
        levels.dedup_by(|next, last| next.1 == last.1);
        (levels, packets(&mut cd))
    };
    let (levels, packets) = run(true);
    assert_eq!(levels.len(), 1 + 4 * 588 + 1);
    assert_eq!(packets, [[0x07, HOLDS, 0, 0]]);
    assert_eq!((levels, packets), run(false));
}

#[test]
fn another_disc_while_a_command_waits_for_the_sound() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    send(&mut cd, 0xa0);
    cd.set_disc(true);
    assert!(cd.validate(cd.now).is_ok());
    assert_eq!(cd.next_event(), Some(start));
    cd.advance(start);
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
}

#[test]
fn a_play_at_the_end_of_the_clock() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    let mut cd = cd.cd;
    let now = u64::MAX - 1;
    (cd.now, cd.play.frame_at, cd.play.heard) = (now, now, now);
    assert!(cd.validate(now).is_ok());
    let mut count = 0;
    cd.sound(u64::MAX, |_, _| count += 1);
    assert_eq!(count, 1);
}

#[test]
fn a_position_on_a_disc_without_tracks() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 0);
    cd.advance(start);
    cd.disc = Some(CdMedia::default());
    assert_eq!(position(&mut cd), [[0x01, PLAYS, 0, 0]]);
}

#[test]
fn state_validation_of_a_play() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, END, 1);
    let before = cd.cd;
    cd.advance(start + MS);
    let playing = cd.cd;
    let now = start + MS + SHORT_ANSWER_TIME;
    ask(&mut cd, 0xa5);
    let paused = cd.cd;
    let ok = |cd: Cd, change: fn(&mut Cd)| {
        let mut cd = cd;
        change(&mut cd);
        cd.validate(cd.now).is_ok()
    };
    for cd in [&before, &playing, &paused] {
        assert!(ok(*cd, |_| {}));
        for change in [
            |cd| cd.play.first = FIRST_FRAME - 1,
            |cd| cd.play.first = cd.play.frame + 1,
            |cd| cd.play.end = cd.play.frame,
            |cd| cd.play.end = FRAMES + 1,
            |cd| cd.play.loaded = !cd.play.loaded,
            |cd| cd.play.heard = cd.now + 1,
            |cd| cd.play.frame_at = cd.now + LONGEST_ACCESS + 1,
            |cd| cd.play.back = LONGEST_ACCESS + 1,
            |cd| cd.play.subcode.waiting = 3,
            |cd| cd.play.subcode.taken = 97,
            |cd| cd.play.deemphasis.samples = [0, 1],
            |cd| cd.play.frame_at = cd.now.saturating_sub(CD_SECTOR + SHORT_ANSWER_TIME),
            |cd| (cd.transfer, cd.end) = (Transfer::Ready, 1),
            |cd| cd.entry = 103,
            |cd| cd.state = 4,
        ] as [fn(&mut Cd); 15]
        {
            assert!(!ok(*cd, change));
        }
    }
    assert!(!ok(playing, |cd| cd.play.begun = false));
    for cd in [&before, &playing, &paused] {
        assert!(!ok(*cd, |cd| {
            (cd.event, cd.event_at) = (Event::Sector, Some(cd.now + CD_SECTOR));
        }));
    }
    assert_eq!(paused.now, now);
    assert!(!ok(paused, |cd| cd.play.begun = false));
    assert!(!ok(paused, |cd| cd.play.paused_at = cd.now + 1));
    assert!(!ok(paused, |cd| cd.ends_at = Some(cd.now - 1)));
    assert!(!ok(paused, |cd| cd.ends_at = Some(cd.now + STOP_TIME + 1)));
}

#[test]
fn a_play_at_the_end_of_the_clock_never_goes_back() {
    for left in [CD_SECTOR / 2, 5 * CD_SECTOR, 40 * CD_SECTOR] {
        let mut cd = mixed();
        cd.advance(u64::MAX - left);
        send_play(&mut cd, PLAY | WITH_ANSWER, TRACK_3, TRACK_3 + 2, 1);
        let mut now = cd.now;
        while let Some(time) = cd.next_event() {
            assert!(time >= now, "{left}");
            now = time;
            cd.sound(time, |at, _| assert!(at <= time));
            cd.advance(time);
        }
        cd.advance(u64::MAX);
    }
}
