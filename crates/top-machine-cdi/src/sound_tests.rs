// SPDX-License-Identifier: MPL-2.0
//! The audio path by itself and behind the CDIC.

extern crate alloc;

use alloc::{vec, vec::Vec};

use top_cdic::{MAX_FRAMES, command, sector_periods};
use top_core::{Play, RunOutcome};
use top_time::{CdiTimebase, Time};
use top_xa_adpcm::Coding;

use super::*;
use crate::{
    board::Attenuator,
    drive_tests::{FIRST, PROGRAM, SECTOR, changed, disc, player, reads, set},
    machine_tests::{Player, hash, run_to},
    sound::{Deemphasis, FilterMemory, Sound},
    tests::{CDIC, HZ50, HZ60, LINE, SLAVE, Seen, script, settled, write, write_byte},
};

const SOURCE: u64 = CdiTimebase::AUDIO_SAMPLE;
const LEVEL: i16 = 0x1234;

fn listen(player: &mut Player, to: u64, seen: &mut Seen) {
    let mut recovery = player.slot();
    let outcome = player.run_cdi_with_output(&mut Play, Time::cdi(to), &mut recovery, seen);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
}

// The path by itself

#[test]
fn the_attenuator_mixes_both_sides_in_steps_of_a_decibel() {
    let with = |steps| Attenuator {
        muted: false,
        steps,
    };
    let pair = [10_000, 1_000];
    assert_eq!(with([0, 45, 0, 45]).apply(pair), [10_000, 1_000]);
    // Left to left, left to right, right to right, right to left.
    assert_eq!(with([20, 45, 45, 45]).apply(pair), [1_000, 0]);
    assert_eq!(with([45, 20, 45, 45]).apply(pair), [0, 1_000]);
    assert_eq!(with([45, 45, 20, 45]).apply(pair), [0, 100]);
    assert_eq!(with([45, 45, 45, 20]).apply(pair), [100, 0]);
    assert_eq!(with([6, 45, 1, 45]).apply(pair), [5_012, 891]);
    assert_eq!(with([44, 255, 0, 0]).apply([32_767, 0]), [207, 0]);
    let muted = Attenuator {
        muted: true,
        ..Attenuator::RESET
    };
    assert_eq!(muted.apply(pair), [0, 0]);
}

#[test]
fn deemphasis_keeps_a_level_and_lowers_the_treble() {
    let filter = Some(&Deemphasis::DISC);
    let mut memory = FilterMemory::SILENT;
    let mut last = 0;
    for _ in 0..200 {
        last = memory.step(i16::MIN, filter);
    }
    assert_eq!(last, i16::MIN);
    // At half the sample rate only 15/50 of the level is left.
    for n in 0..200 {
        last = memory.step(if n % 2 == 0 { 10_000 } else { -10_000 }, filter);
    }
    assert!((-3_001..=-2_999).contains(&last), "{last}");
    // Without it samples pass, and turning it on makes no step.
    assert_eq!(memory.step(1_234, None), 1_234);
    assert_eq!(memory.step(1_234, filter), 1_234);
}

/// Every kind of ADPCM sector lasts exactly the periods that the chip gives
/// it, and a level comes out as it went in.
#[test]
fn an_adpcm_sector_fills_its_periods() {
    for code in [0x00, 0x01, 0x04, 0x05, 0x10, 0x11, 0x14, 0x15] {
        let coding = Coding::from_byte(code).unwrap();
        let sides = if coding.stereo { 2 } else { 1 };
        let frames = 18 * 28 * coding.width.units() / sides;
        assert!(frames <= MAX_FRAMES);
        let ticks = u64::from(sector_periods(code)) * SECTOR;
        let mut sound = Sound::new();
        for turn in 0..2 {
            let start = turn * ticks;
            sound.advance(start);
            sound.start_adpcm(code, &vec![[LEVEL, -LEVEL]; frames]);
            sound.advance(start + ticks - SECTOR);
            assert!(sound.state.played < sound.state.frames, "{code:02x}");
            sound.advance(start + ticks);
            assert_eq!(usize::from(sound.state.played), frames, "{code:02x}");
            assert_eq!(sound.state.waiting, 0, "{code:02x}");
        }
        assert!(sound.state.is_valid(2 * ticks));
        assert_eq!(sound.made.last(), Some(&[LEVEL, -LEVEL]));
        // It dies away after the end.
        sound.advance(2 * ticks + SECTOR);
        assert_eq!(sound.made.last(), Some(&[0; 2]));
    }
}

#[test]
fn a_coding_that_nobody_plays_leaves_the_sound_alone() {
    let mut sound = Sound::new();
    sound.start_adpcm(0, &[[LEVEL; 2]; 100]);
    sound.start_adpcm(0xff, &[]);
    assert_eq!(sound.state.frames, 100);
}

// Behind the CDIC

#[test]
fn a_disc_plays_on_the_grid_of_the_host() {
    let disc = disc(0, 2, 6);
    let rom = || reads(command::PLAY_CDDA, PROGRAM + 2);
    let mut whole = player(1, rom(), set(&[&disc]));
    let mut seen = Seen::default();
    let end = (FIRST + 9) * SECTOR;
    listen(&mut whole, end, &mut seen);
    // 640 samples of the host in a sector period.
    let at = |period: u64| usize::try_from(period * 640).unwrap();
    assert_eq!(seen.sound.len(), at(FIRST + 9));
    let quiet = &seen.sound[..at(FIRST)];
    assert!(quiet.iter().all(|pair| *pair == [0; 2]));
    let loud = &seen.sound[at(FIRST) + 60..at(FIRST + 6)];
    assert!(loud.iter().all(|pair| *pair == [LEVEL; 2]));
    assert_eq!(seen.sound.last(), Some(&[0; 2]));

    // Cuts change neither the sound nor the state.
    let mut parts = player(2, rom(), set(&[&disc]));
    let mut heard = Seen::default();
    let (mut from, mut length) = (0, 7_919);
    while from < end {
        from = end.min(from + length);
        length = length * 13 % 4_000_000_007;
        listen(&mut parts, from, &mut heard);
    }
    assert!(seen.sound == heard.sound, "the cuts are heard");
    let mut silent = player(3, rom(), set(&[&disc]));
    run_to(&mut silent, end);
    let expected = hash(&mut whole);
    assert_eq!(hash(&mut parts), expected);
    assert_eq!(hash(&mut silent), expected);
}

#[test]
fn the_control_field_of_a_disc_asks_for_deemphasis() {
    let plain = disc(0, 2, 2);
    for (control, asked) in [(0x01, false), (0x11, true), (0x51, false)] {
        let disc = changed(&plain, |sector| {
            let mut q = [control, 1, 1, 0, 0, 0, 0, 0, 0, 0];
            q[9] = control;
            top_disc::subchannel::SubQ::sealed(q).pack(&mut sector.subcode);
        });
        let rom = reads(command::PLAY_CDDA, PROGRAM + 2);
        let mut player = player(1, rom, set(&[&disc]));
        run_to(&mut player, FIRST * SECTOR + 1);
        let state = player.machine().board().sound.state;
        assert!(state.disc);
        assert_eq!(state.emphasis, asked);
    }
}

#[test]
fn an_audio_map_plays_and_ends_with_its_sector() {
    let mut board = settled(HZ50);
    let ops = [
        write(CDIC + 0x280a, 0),
        write(CDIC + 0x3ffa, 0x2800),
        write_byte(SLAVE + 5, 0xc0),
        write_byte(SLAVE + 5, 1),
        write_byte(SLAVE + 5, 2),
        write_byte(SLAVE + 5, 3),
        write_byte(SLAVE + 5, 4),
    ];
    script(&mut board, LINE, SECTOR, &ops, &mut Seen::default());
    assert_eq!(board.attenuator().steps, [1, 2, 3, 4]);
    assert_eq!(board.sound.state.frames, 0);
    script(&mut board, SECTOR, SECTOR + 1, &[], &mut Seen::default());
    let state = board.sound.state;
    assert_eq!((usize::from(state.frames), state.disc), (MAX_FRAMES, false));
    // The program stops the map: this sector goes on, and no other starts.
    let from = board.align(SECTOR + 1);
    let stop = [write(CDIC + 0x3ffa, 0)];
    script(&mut board, from, 2 * SECTOR, &stop, &mut Seen::default());
    let state = board.sound.state;
    assert!(state.played > 0 && state.played < state.frames);
    script(
        &mut board,
        2 * SECTOR,
        10 * SECTOR,
        &[],
        &mut Seen::default(),
    );
    let state = board.sound.state;
    assert_eq!(usize::from(state.played), MAX_FRAMES);
}

#[test]
fn an_audio_map_uses_the_board_reset_tick_before_processor_alignment() {
    let mut board = settled(HZ60);
    let line = board.line_ticks();
    let reset = SECTOR + 5;
    script(&mut board, line, reset, &[], &mut Seen::default());
    board.reset(reset);
    assert!(board.wires.reset.since > reset);
    let from = board.align(reset + line);
    script(&mut board, reset, from, &[], &mut Seen::default());
    let ops = [write(CDIC + 0x280a, 0), write(CDIC + 0x3ffa, 0x2800)];
    let edge = reset + SECTOR;
    script(&mut board, from, edge, &ops, &mut Seen::default());
    assert_eq!(board.sound.state.frames, 0);
    let cut = Time::cdi(edge);
    let saved = board.scalars();
    assert_eq!(Board::validate_cut(HZ60, &saved, cut), Ok(()));
    let mut early = saved;
    early.wires.at.sector += 1;
    assert!(Board::validate_cut(HZ60, &early, cut).is_err());
    let mut late = saved;
    late.wires.at.sector_origin -= 1;
    assert!(Board::validate_cut(HZ60, &late, cut).is_err());
    let mut future = saved;
    future.wires.at.sector_origin = u64::MAX;
    assert!(Board::validate_cut(HZ60, &future, cut).is_err());
    script(&mut board, edge, edge + 1, &[], &mut Seen::default());
    assert_eq!(usize::from(board.sound.state.frames), MAX_FRAMES);
}

#[test]
fn a_reset_ends_the_sound_and_opens_the_attenuator() {
    let mut sound = Sound::new();
    sound.start_adpcm(0, &[[LEVEL; 2]; 1_000]);
    sound.state.attenuator.muted = true;
    sound.advance(100 * SOURCE);
    sound.reset();
    assert_eq!(sound.state.attenuator, Attenuator::RESET);
    let sides = [i32::from(LEVEL), -200];
    assert_eq!(Attenuator::RESET.apply(sides), sides.map(i64::from));
    sound.advance(SECTOR);
    assert_eq!(sound.made.last(), Some(&[0; 2]));
}

#[test]
fn a_sound_state_belongs_to_its_cut() {
    let board = settled(HZ50);
    let good = board.scalars();
    assert_eq!(Board::validate_cut(HZ50, &good, Time::cdi(LINE)), Ok(()));
    let changes: Vec<fn(&mut crate::sound::SoundState)> = vec![
        |state| state.source += 1,
        |state| state.next -= 1,
        |state| state.played = 1,
        |state| state.frames = 5_000,
        |state| state.waiting = 4,
    ];
    for change in changes {
        let mut scalars = good;
        change(&mut scalars.audio);
        assert!(Board::validate_cut(HZ50, &scalars, Time::cdi(LINE)).is_err());
    }
}
