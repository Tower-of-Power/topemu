// SPDX-License-Identifier: MPL-2.0
//! All music here is made for these tests.

use alloc::{vec, vec::Vec};

use top_state::Pod;

use super::{Board, BupChip, Chunk, Music, MusicError, State, TICK_FRAMES};

const TICK: usize = TICK_FRAMES as usize;
const PLAY: u8 = 0x80;
const STOP: u8 = 0x40;
const RESET: u8 = 0;
const RESUME: u8 = 2;
const PAUSE: u8 = 3;

/// A payload and what makes its directory entry from the payload's offset.
type Row<'a> = (&'a [u8], &'a dyn Fn(u32) -> Vec<u8>);

/// Header, directory and payloads. Each row's `entry` makes its directory
/// entry from the payload's offset in the chunk.
fn chunk(letters: [u8; 4], rows: &[Row]) -> Vec<u8> {
    let directory: usize = rows.iter().map(|(_, entry)| entry(0).len()).sum();
    let mut out = letters.to_vec();
    out.extend(u32::try_from(rows.len()).unwrap().to_le_bytes());
    let mut at = 8 + directory;
    for (payload, entry) in rows {
        out.extend(entry(u32::try_from(at).unwrap()));
        at += payload.len();
    }
    for (payload, _) in rows {
        out.extend(*payload);
    }
    out
}

fn sample_pack(data: &[u8], sampling_hz: u32, recorded_hz: u32) -> Vec<u8> {
    let len = u32::try_from(data.len()).unwrap();
    chunk(
        *b"CSMP",
        &[(data, &|at| {
            [at, len, sampling_hz << 16, recorded_hz << 16]
                .iter()
                .flat_map(|field| field.to_le_bytes())
                .collect()
        })],
    )
}

fn instrument_pack(scripts: &[(&[u8], u32)]) -> Vec<u8> {
    let entries: Vec<_> = scripts
        .iter()
        .map(|&(_, release)| {
            move |at: u32| -> Vec<u8> {
                [0, at, release]
                    .iter()
                    .flat_map(|field: &u32| field.to_le_bytes())
                    .collect()
            }
        })
        .collect();
    let rows: Vec<Row> = scripts
        .iter()
        .zip(&entries)
        .map(|(&(script, _), entry)| (script, entry as &dyn Fn(u32) -> Vec<u8>))
        .collect();
    chunk(*b"CINS", &rows)
}

fn song(tracks: &[&[u8]]) -> Vec<u8> {
    let entry = |at: u32| {
        let mut entry = vec![1];
        entry.extend(at.to_le_bytes());
        entry
    };
    let rows: Vec<Row> = tracks
        .iter()
        .map(|&script| (script, &entry as &dyn Fn(u32) -> Vec<u8>))
        .collect();
    chunk(*b"CMUS", &rows)
}

fn ramp() -> Vec<u8> {
    (0..64).collect()
}

/// A constant sample, whose output shows the level alone.
fn steady() -> Vec<u8> {
    vec![100; 64]
}

const ONE_SHOT: &[u8] = &[3, 127, 0, 0, 1, 0x81, 0];
/// Full level, loop of the whole 64-value sample, then wait.
const HELD: &[u8] = &[3, 127, 0, 0, 2, 0, 0, 64, 0, 0xff, 0xff, 0];
const NOTE: &[u8] = &[3, 69, 0xff, 0xff, 13];

fn device(sample: &[u8], instruments: &[(&[u8], u32)], songs: &[&[&[u8]]]) -> BupChip {
    let songs: Vec<_> = songs.iter().map(|tracks| song(tracks)).collect();
    let songs: Vec<_> = songs.iter().map(Vec::as_slice).collect();
    let music = Music::new(
        Board::Souper,
        &sample_pack(sample, 48_000, 256),
        &instrument_pack(instruments),
        &songs,
    )
    .unwrap();
    BupChip::new(music)
}

fn send(chip: &mut BupChip, command: u8) {
    chip.write(0x8007, command);
    chip.write(0x8007, command);
}

fn frames(chip: &mut BupChip, count: usize) -> Vec<[i16; 2]> {
    (0..count)
        .map(|_| {
            chip.clock();
            chip.stereo()
        })
        .collect()
}

fn left(chip: &mut BupChip, count: usize) -> Vec<i16> {
    frames(chip, count).into_iter().map(|[l, _]| l).collect()
}

fn wire(state: &State) -> Vec<u8> {
    struct Sink<'a>(&'a mut Vec<u8>);
    impl top_state::Put for Sink<'_> {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend(bytes);
        }
    }
    let mut wire = Vec::new();
    state.put(&mut Sink(&mut wire));
    wire
}

#[test]
fn the_worked_example_plays_its_listed_values() {
    let mut chip = device(&ramp(), &[(ONE_SHOT, 0)], &[&[&[3, 69, 0x82, 13]]]);
    send(&mut chip, PLAY);
    let mut expected = vec![
        0, 186, 372, 620, 806, 1054, 1240, 1488, 1674, 1860, 2108, 2294, 2542, 2728, 2976, 3162,
        3410, 3596, 3782,
    ];
    expected.resize(TICK * 4, 0);
    let expected: Vec<[i16; 2]> = expected.into_iter().map(|value| [value; 2]).collect();
    assert_eq!(frames(&mut chip, TICK * 4), expected);

    // Play followed by Stop inside one tick still starts the song.
    send(&mut chip, PLAY);
    send(&mut chip, STOP);
    assert_eq!(frames(&mut chip, TICK * 4), expected);
    // The other order does too, and a repeated Play starts it once.
    for command in [STOP, PLAY, PLAY] {
        send(&mut chip, command);
    }
    assert_eq!(frames(&mut chip, TICK * 4), expected);
}

#[test]
fn a_command_acts_at_the_next_tick() {
    let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
    frames(&mut chip, 1);
    send(&mut chip, PLAY);
    assert_eq!(left(&mut chip, TICK - 1), vec![0; TICK - 1]);
    assert_ne!(left(&mut chip, 1), [0]);
    send(&mut chip, STOP);
    assert!(left(&mut chip, TICK - 1).iter().all(|&value| value != 0));
    assert_eq!(left(&mut chip, TICK), vec![0; TICK]);
}

#[test]
fn the_falling_request_line_delivers_the_byte() {
    let playing = |writes: &[u8]| {
        let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
        for &byte in writes {
            chip.write(0x8007, byte);
        }
        left(&mut chip, 1) != [0]
    };
    assert!(playing(&[PLAY]));
    assert!(playing(&[PLAY, PLAY]));
    // Of two different bytes the first one counts.
    assert!(playing(&[PLAY, PAUSE]));
    assert!(!playing(&[PAUSE, PLAY]));
    // After an unpaired write the second of each pair delivers.
    assert!(playing(&[4, PLAY, PLAY]));
}

#[test]
fn each_board_decodes_its_own_port_mirrors() {
    for address in 0..=0xffff_u16 {
        let low = address & 7 == 7;
        assert_eq!(Board::Souper.selects(address), low && address >= 0x8000);
        assert_eq!(
            Board::Sublet.selects(address),
            low && (0x8000..0xc000).contains(&address) && address & 0x80 == 0,
            "{address:04x}"
        );
    }
    let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
    chip.write(0x8006, PLAY);
    assert_eq!(wire(&chip.snapshot()), wire(&State::default()));
}

#[test]
fn bit_5_is_ignored_and_undefined_codes_do_nothing() {
    let after = |byte: u8| {
        let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
        send(&mut chip, PAUSE);
        send(&mut chip, 0xc3);
        chip.write(0x8007, byte);
        // Leave the same byte in the port.
        chip.write(0x8007, 0);
        wire(&chip.snapshot())
    };
    for byte in 0..=0xff {
        assert_eq!(after(byte), after(byte ^ 0x20), "{byte:02x}");
    }
    for byte in 4..0x20 {
        assert_eq!(after(byte), after(1), "{byte:02x}");
    }
    let distinct = [RESET, RESUME, PAUSE, STOP, PLAY, PLAY + 31, 0xc0, 0xdf].map(after);
    for (i, state) in distinct.iter().enumerate() {
        // Pause was already set, so it changes nothing.
        assert_eq!(*state == after(1), i == 2);
        assert!(!distinct[..i].contains(state));
    }
}

#[test]
fn volume_belongs_to_the_player() {
    let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
    send(&mut chip, PLAY);
    for volume in 0..32_u8 {
        send(&mut chip, 0xc0 | volume);
        let amplitude = i32::from(volume) * 4 + if volume % 2 == 1 { 3 } else { 0 };
        let scale = (127 * ((amplitude * 127 * 2) >> 8)) >> 8;
        let expected = i16::try_from(scale * 100).unwrap();
        assert_eq!(left(&mut chip, TICK)[0], expected, "{volume}");
    }
    send(&mut chip, 0xc4);
    left(&mut chip, TICK);
    let quiet = left(&mut chip, 1);
    send(&mut chip, STOP);
    left(&mut chip, TICK);
    send(&mut chip, PLAY);
    left(&mut chip, TICK);
    assert_eq!(left(&mut chip, 1), quiet);
    send(&mut chip, RESET);
    send(&mut chip, PLAY);
    left(&mut chip, TICK);
    assert_eq!(left(&mut chip, 1), [6200]);
}

#[test]
fn pause_freezes_the_song_and_a_song_started_in_it_waits() {
    let mut straight = device(&ramp(), &[(HELD, 0)], &[&[NOTE]]);
    let mut paused = device(&ramp(), &[(HELD, 0)], &[&[NOTE]]);
    send(&mut straight, PLAY);
    send(&mut paused, PLAY);
    assert_eq!(left(&mut paused, TICK), left(&mut straight, TICK));
    send(&mut paused, PAUSE);
    assert_eq!(left(&mut paused, TICK * 1000), vec![0; TICK * 1000]);
    send(&mut paused, RESUME);
    assert_eq!(left(&mut paused, TICK * 3), left(&mut straight, TICK * 3));

    send(&mut paused, PAUSE);
    send(&mut paused, PLAY);
    assert_eq!(left(&mut paused, TICK * 5), vec![0; TICK * 5]);
    send(&mut paused, RESUME);
    let mut fresh = device(&ramp(), &[(HELD, 0)], &[&[NOTE]]);
    send(&mut fresh, PLAY);
    assert_eq!(left(&mut paused, TICK * 2), left(&mut fresh, TICK * 2));

    // Pause and Resume inside a tick are not heard.
    left(&mut paused, 50);
    left(&mut fresh, 50);
    send(&mut paused, PAUSE);
    assert_eq!(left(&mut paused, 50), left(&mut fresh, 50));
    send(&mut paused, RESUME);
    assert_eq!(left(&mut paused, TICK * 2), left(&mut fresh, TICK * 2));
}

#[test]
fn an_absent_song_stops_the_current_one() {
    let mut chip = device(&steady(), &[(HELD, 0)], &[&[NOTE]]);
    for missing in [1, 31] {
        send(&mut chip, PLAY);
        left(&mut chip, TICK);
        assert_ne!(left(&mut chip, TICK), vec![0; TICK]);
        send(&mut chip, PLAY | missing);
        assert_eq!(left(&mut chip, TICK * 2), vec![0; TICK * 2]);
    }
}

/// Levels at the start of the first `ticks` ticks of a song of one track.
fn levels(track: &[u8], instruments: &[(&[u8], u32)], ticks: usize) -> Vec<[i16; 2]> {
    let mut chip = device(&steady(), instruments, &[&[track]]);
    send(&mut chip, PLAY);
    (0..ticks).map(|_| frames(&mut chip, TICK)[0]).collect()
}

#[test]
fn level_slides_include_the_first_tick_and_pan_inverts() {
    // Level 64, falling by 16 a tick.
    let script = [3, 64, 0, 0xf0, 2, 0, 0, 64, 0, 0xff, 0xff];
    let track = [1, 127, 0x81, 3, 69, 0x82, 1, 0, 64, 0xff];
    let played = levels(&track, &[(&script, 0)], 4);
    let at = |level: i32, pan: i32| {
        let side = (127 * pan * 2) >> 8;
        i16::try_from(((level * side) >> 8) * 100).unwrap()
    };
    let expected = [
        [at(48, 127), at(48, -127)],
        [at(32, 127), at(32, -127)],
        [at(16, 0), at(16, 64)],
        [0, 0],
    ];
    assert_eq!(played, expected);
}

#[test]
fn delays_join_up_to_four_bytes() {
    // 0x80 0x81 is a count of 128. The fifth byte starts a new count.
    let long = [3, 69, 0x80, 0x81, 13];
    let played = levels(&long, &[(HELD, 0)], 130);
    assert!(played[..128].iter().all(|&frame| frame != [0; 2]));
    assert_eq!(played[128..], [[0; 2]; 2]);
    let five = [3, 69, 0x81, 0x80, 0x80, 0x80, 0x82, 13];
    let played = levels(&five, &[(HELD, 0)], 5);
    assert!(played[..3].iter().all(|&frame| frame != [0; 2]));
    assert_eq!(played[3..], [[0; 2]; 2]);
}

/// Ticks for which a track holds its note before it ends.
fn length(track: &[u8]) -> usize {
    levels(track, &[(HELD, 0)], 40)
        .iter()
        .take_while(|&&frame| frame != [0; 2])
        .count()
}

#[test]
fn loops_calls_and_break_share_one_stack() {
    let looped = |count| length(&[3, 69, 6, count, 0x81, 7, 13]);
    assert_eq!([0, 1, 2, 5].map(looped), [1, 1, 2, 5]);
    assert_eq!(looped(0xff), 40);
    // Nested, with a stray loop end.
    assert_eq!(length(&[7, 3, 69, 6, 3, 6, 2, 0x81, 7, 7, 13]), 6);
    // Two calls of a body behind the end of the track.
    let call = [
        3, 69, 8, 7, 0, 0, 0, 8, 2, 0, 0, 0, 13, 13, 0x83, 9, // body at 14
    ];
    assert_eq!(length(&call), 6);
    // A loop end in the called part goes back but leaves the call open, so the
    // return behind it goes back once more (U-3865).
    let open = [3, 69, 8, 3, 0, 0, 0, 0x81, 9, 13, 0x82, 7]; // body at 10
    assert_eq!(length(&open), 4);
    // A return without a call, and inside a loop, does nothing.
    assert_eq!(length(&[9, 3, 69, 6, 2, 9, 0x81, 7, 13]), 2);
    // A loop start on a full stack leaves its count to be read as a command.
    let mut full = vec![3, 69];
    full.extend([6, 1].repeat(16));
    full.extend([6, 11, 0x81, 13]);
    assert_eq!(length(&full), 1);
    *full.iter_mut().rev().nth(2).unwrap() = 13;
    assert_eq!(length(&full), 0);
}

#[test]
fn break_leaves_the_outermost_call_of_every_track() {
    // Each track plays, calls a body that calls a body that waits.
    let waiting = [
        3, 69, 8, 2, 0, 0, 0, 0x81, 13, 6, 1, 8, 0, 0, 0, 0, 0xff, 0xff, 13,
    ];
    let breaker = [0x82, 10, 0xff];
    let ticks = |tracks: &[&[u8]]| {
        let mut chip = device(&steady(), &[(HELD, 0)], &[tracks]);
        send(&mut chip, PLAY);
        (0..20)
            .take_while(|_| left(&mut chip, TICK)[0] != 0)
            .count()
    };
    // A later track goes on in the same tick, an earlier one in the next.
    assert_eq!(ticks(&[&breaker, &waiting]), 3);
    assert_eq!(ticks(&[&waiting, &breaker]), 4);
    assert_eq!(ticks(&[&[0x82, 11, 0xff], &waiting]), 20);
}

#[test]
fn note_off_runs_the_release_and_keeps_the_sound() {
    // Held at 127. The release at offset 12 slides the level away.
    let script = [
        3, 127, 0, 0, 2, 0, 0, 64, 0, 0xff, 0xff, 0, 7, 0x82, 3, 64, 0, 0, 0x81, 0,
    ];
    let track = [3, 69, 0x81, 4, 0x8a, 4, 0xff];
    let played = levels(&track, &[(&script, 12)], 6);
    assert_eq!(played[0], played[1]);
    assert_eq!(played[1], played[2]);
    assert!(played[3][0] > 0 && played[3][0] < played[2][0]);
    assert_eq!(played[4..], [[0; 2]; 2]);
    // A release point outside the pack ends the instrument.
    let played = levels(&track, &[(&script, u32::MAX)], 2);
    assert_eq!(played[1], [0; 2]);
}

#[test]
fn a_note_without_an_instrument_ends_the_sounding_one() {
    let track = [3, 69, 0x81, 3, 200, 0x81, 2, 9, 3, 69, 0xff];
    let played = levels(&track, &[(HELD, 0)], 4);
    assert_eq!(played[0], played[1]);
    assert_eq!(played[2..], [[0; 2]; 2]);
}

/// Sample positions of the first `count` frames, read through the ramp.
fn positions(script: &[u8], track: &[u8], count: usize) -> Vec<i16> {
    let mut chip = device(&ramp(), &[(script, 0)], &[&[track]]);
    send(&mut chip, PLAY);
    left(&mut chip, count)
        .iter()
        .map(|value| value / 62)
        .collect()
}

/// Both pitch operands of a command.
fn pitch(command: u8, offset: i32, slide: i32) -> Vec<u8> {
    let mut out = vec![command];
    out.extend(offset.to_le_bytes());
    out.extend(slide.to_le_bytes());
    out
}

const STEP_69: i32 = 0x0003_7000;

#[test]
fn loops_wrap_in_both_directions() {
    let script = |step: i32, start: u8, end: u8| {
        let mut script = pitch(4, (step << 16) - STEP_69, 0);
        script.extend([3, 127, 0, 0, 2, start, 0, end, 0, 0xff]);
        script
    };
    let up = positions(&script(3, 10, 14), NOTE, 9);
    assert_eq!(up, [0, 3, 6, 9, 12, 11, 10, 13, 12]);
    // A step longer than the loop goes round more than once.
    assert_eq!(positions(&script(9, 2, 4), NOTE, 5), [0, 3, 2, 3, 2]);
    // Backwards from 0 the position wraps above the loop, and then every
    // read is outside the 64-byte sample.
    assert_eq!(positions(&script(-1, 0, 8), NOTE, 4), [0; 4]);
    // An inverted region is silent.
    assert_eq!(positions(&script(1, 8, 8), NOTE, 4), [0; 4]);
}

#[test]
fn backward_loops_return_to_the_end() {
    // Forward for one tick (to 200 mod 8 inside 8..16), then backward.
    let mut script = pitch(4, (1 << 16) - STEP_69, 0);
    script.extend([3, 127, 0, 0, 2, 8, 0, 16, 0, 0x81]);
    script.extend(pitch(4, (-3 << 16) - STEP_69, 0));
    script.push(0xff);
    let played = positions(&script, NOTE, TICK + 6);
    assert_eq!(played[TICK - 1..], [15, 8, 13, 10, 15, 12, 9]);
}

#[test]
fn pitch_slides_add_once_a_tick() {
    // The track's offset cancels the note; its slide gives 1, 2, 3 ... steps.
    let mut track = pitch(5, -STEP_69, 1 << 16);
    track.extend(NOTE);
    let played = positions(HELD, &track, TICK * 2 + 2);
    assert_eq!(played[..4], [0, 1, 2, 3]);
    let base = 200 % 64;
    assert_eq!(played[TICK..TICK + 3], [base, base + 2, base + 4]);
    let base = (200 + 400) % 64;
    assert_eq!(played[TICK * 2..], [base, base + 3]);
}

#[test]
fn a_finished_single_shot_restarts_where_it_stopped() {
    // Command 1 again a tick later: one frame, past the end of the sample.
    let script = [3, 127, 0, 0, 1, 0x81, 1, 0xff];
    let mut data = ramp();
    data.extend([99; 8]);
    let mut pack = sample_pack(&data, 48_000, 256);
    // The directory says 64 samples; other bytes follow them.
    pack[12] = 64;
    let song = song(&[NOTE]);
    let instruments = instrument_pack(&[(&script, 0)]);
    let music = Music::new(Board::Souper, &pack, &instruments, &[&song]).unwrap();
    let mut chip = BupChip::new(music);
    send(&mut chip, PLAY);
    left(&mut chip, TICK);
    // 19 steps of 3.4375 stopped at 65.
    let mut expected = vec![0; TICK * 2];
    expected[0] = 99 * 62;
    assert_eq!(left(&mut chip, TICK * 2), expected);
}

#[test]
fn a_negative_priority_takes_no_free_voice() {
    // The note number 11 is then read as a command without effect.
    let track = |priority| [0, priority, 3, 11, 0x81, 0xff, 0xff];
    assert_eq!(levels(&track(0xff), &[(HELD, 0)], 1), [[0; 2]]);
    assert_ne!(levels(&track(1), &[(HELD, 0)], 1), [[0; 2]]);
}

#[test]
fn sixteen_voices_wrap_at_16_bits() {
    let tracks: Vec<&[u8]> = vec![NOTE; 20];
    let mut chip = device(&steady(), &[(HELD, 0)], &[&tracks]);
    send(&mut chip, PLAY);
    // Tracks after the 16th are ignored.
    let sum = 6200 * 16_i32;
    let wrapped = i16::try_from((sum + 0x8000).rem_euclid(0x1_0000) - 0x8000).unwrap();
    assert_eq!(frames(&mut chip, 1), [[wrapped; 2]]);
    assert_eq!(chip.level(), i32::from(wrapped) * 2);
}

#[test]
fn every_frame_of_a_tick_restores_mid_song() {
    let mut body = pitch(5, 0x1000, 0x123);
    // Loop in a call, two notes with a delay each.
    body.extend([6, 0xff, 3, 60, 0x83, 3, 67, 0x82, 4, 0x81, 7, 9]);
    let mut track = vec![8, 0, 0, 0, 0];
    track.extend(&body);
    let mut instrument = pitch(4, -0x800, -0x21);
    instrument.extend([
        3, 100, 0xf0, 0xff, 2, 5, 0, 60, 0, 5, 0xff, 0x81, 6, 0, 3, 90, 0, 0xfe, 0xff,
    ]);
    let instruments: &[(&[u8], u32)] = &[(&instrument, 23)];
    let make = || device(&ramp(), instruments, &[&[NOTE], &[&track, NOTE]]);
    let mut chip = make();
    send(&mut chip, PLAY | 1);
    frames(&mut chip, TICK * 7);
    let mut other = make();
    for offset in 0..TICK {
        let state = chip.snapshot();
        assert!(state.valid() && state.valid_clock(u64::try_from(TICK * 7 + offset).unwrap()));
        assert!(!state.valid_clock(u64::try_from(TICK * 7 + offset + 1).unwrap()));
        other.restore(&state);
        let expected = frames(&mut chip, TICK * 5);
        assert!(expected.iter().any(|&frame| frame != [0; 2]));
        assert_eq!(frames(&mut other, TICK * 5), expected);
        assert_eq!(wire(&other.snapshot()), wire(&chip.snapshot()));
        chip.restore(&state);
        chip.clock();
    }
}

#[test]
fn damaged_chunks_are_refused() {
    let samples = sample_pack(&ramp(), 48_000, 256);
    let instruments = instrument_pack(&[(HELD, 0)]);
    let song = song(&[NOTE]);
    let check = |samples: &[u8], instruments: &[u8], song: &[u8]| {
        Music::new(Board::Sublet, samples, instruments, &[&[], song]).err()
    };
    assert_eq!(check(&samples, &instruments, &song), None);
    assert_eq!(check(&samples, &instruments, &[]), None);
    let (packs, number) = ([Chunk::Samples, Chunk::Instruments], Chunk::Song(1));
    assert_eq!(
        check(&instruments, &instruments, &song),
        Some(MusicError::Signature(packs[0]))
    );
    assert_eq!(
        check(&samples, &[], &song),
        Some(MusicError::Signature(packs[1]))
    );
    assert_eq!(
        check(&samples, &instruments, b"CMUS"),
        Some(MusicError::Truncated(number))
    );
    for len in 4..20 {
        assert_eq!(
            check(&samples, &instruments[..len], &song),
            Some(MusicError::Truncated(packs[1]))
        );
    }
    for (chunk, cut) in [(packs[0], &samples), (packs[1], &instruments)] {
        let mut bad = cut.clone();
        bad[4..8].copy_from_slice(&[0xff; 4]);
        let error = if chunk == packs[0] {
            check(&bad, &instruments, &song)
        } else {
            check(&samples, &bad, &song)
        };
        let expected = if chunk == packs[0] {
            MusicError::TooManySamples(u32::MAX)
        } else {
            MusicError::Truncated(chunk)
        };
        assert_eq!(error, Some(expected));
    }
    // The last sample byte, the script offset of the instrument and the song.
    assert_eq!(
        check(&samples[..samples.len() - 1], &instruments, &song),
        Some(MusicError::Entry {
            chunk: packs[0],
            entry: 0
        })
    );
    let mut bad = instruments.clone();
    bad[15] = 0x80;
    assert_eq!(
        check(&samples, &bad, &song),
        Some(MusicError::Entry {
            chunk: packs[1],
            entry: 0
        })
    );
    let mut bad = song.clone();
    bad[12] = 0x80;
    let expected = MusicError::Entry {
        chunk: number,
        entry: 0,
    };
    assert_eq!(check(&samples, &instruments, &bad), Some(expected));
    // An inactive track may hold anything.
    bad[8] = 0;
    assert_eq!(check(&samples, &instruments, &bad), None);
    let many: Vec<&[u8]> = vec![&song; 33];
    assert_eq!(
        Music::new(Board::Souper, &samples, &instruments, &many).err(),
        Some(MusicError::TooManySongs(33))
    );
}

#[test]
fn endless_scripts_end_and_random_music_is_bounded() {
    // Loops without a delay, in the song and in the instrument.
    assert_eq!(levels(&[3, 69, 6, 0xff, 7], &[(HELD, 0)], 1), [[0; 2]]);
    let endless = [3, 127, 0, 0, 1, 5, 0xff, 6];
    assert_eq!(levels(NOTE, &[(&endless, 0)], 1), [[0; 2]]);

    let mut seed = 0x2545_f491_u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed.to_le_bytes()[1]
    };
    for _ in 0..200 {
        let mut bytes = |len: usize, limit: u8| -> Vec<u8> {
            (0..len)
                .map(|_| {
                    let byte = random();
                    // Mostly commands, some delays and operands.
                    if byte & 0x70 == 0 {
                        random()
                    } else {
                        byte % limit
                    }
                })
                .collect()
        };
        let scripts: Vec<_> = (0..4).map(|_| bytes(48, 8)).collect();
        let tracks: Vec<_> = (0..4).map(|_| bytes(64, 13)).collect();
        let instruments: Vec<_> = scripts.iter().map(|s| (s.as_slice(), 20)).collect();
        let tracks: Vec<_> = tracks.iter().map(Vec::as_slice).collect();
        let mut chip = device(&ramp(), &instruments, &[&tracks]);
        send(&mut chip, PLAY);
        for index in 0..20 {
            frames(&mut chip, 77);
            let state = chip.snapshot();
            assert!(state.valid() && state.valid_clock((index + 1) * 77));
        }
    }
}

#[test]
fn the_identity_covers_the_board_and_every_chunk() {
    let build = |board, sample: &[u8], note: u8, songs: usize| {
        let song = song(&[&[3, note, 13]]);
        let songs: Vec<&[u8]> = vec![&song; songs];
        Music::new(
            board,
            &sample_pack(sample, 48_000, 256),
            &instrument_pack(&[(HELD, 0)]),
            &songs,
        )
        .unwrap()
        .identity()
    };
    let base = build(Board::Souper, &ramp(), 69, 1);
    assert_eq!(base, build(Board::Souper, &ramp(), 69, 1));
    for other in [
        build(Board::Sublet, &ramp(), 69, 1),
        build(Board::Souper, &steady(), 69, 1),
        build(Board::Souper, &ramp(), 70, 1),
        build(Board::Souper, &ramp(), 69, 2),
    ] {
        assert_ne!(base.0, other.0);
    }
}

#[test]
fn chunk_layout_is_locked() {
    top_state::file::assert_locked_layout(
        super::CHUNK.tag,
        super::CHUNK.version,
        top_state::file::layout::<State>(),
    );
}

#[test]
fn the_inspector_shows_the_song_and_its_voices() {
    let mut chip = device(&ramp(), &[(HELD, 0)], &[&[NOTE]]);
    assert_eq!(chip.player().song(), None);
    assert!(chip.player().voices().iter().all(|voice| !voice.active));
    send(&mut chip, PLAY);
    frames(&mut chip, 3);
    let player = chip.player();
    assert_eq!((player.song(), player.amplitude()), (Some(0), 127));
    let voices = player.voices();
    assert!(voices[0].active && voices[0].sounding);
    assert_eq!((voices[0].instrument, voices[0].level), (0, 127));
    assert_eq!((voices[0].pan, voices[1].active), ([127; 2], false));
    send(&mut chip, PAUSE);
    frames(&mut chip, TICK);
    assert!(chip.player().paused());
}
