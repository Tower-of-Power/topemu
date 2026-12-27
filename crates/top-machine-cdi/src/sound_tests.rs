// SPDX-License-Identifier: MPL-2.0
//! The audio path by itself and behind the CDIC.

extern crate alloc;

use alloc::{vec, vec::Vec};

use top_audio::{
    CdResampler, RATE,
    cdi::{CdiOutput, Deemphasis, FilterMemory, OUTPUT_PERIOD},
};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_cdi::audio::ATTENUATION_MUTE;
use top_cdic::{
    AUDCTL_FINISHED, AUDCTL_PLAYING, AudioSector, CDDA_FRAMES, FLAG, MAX_FRAMES, Sector, command,
    sector_periods,
};
use top_core::{Play, RunOutcome};
use top_disc::{mode2, subchannel::SubQ};
use top_time::{CdiTimebase, Time};
use top_xa_adpcm::Coding;

use super::*;
use crate::{
    board::Attenuator,
    drive_tests::{FIRST, PROGRAM, SECTOR, changed, disc, player, pressed, reads, set},
    machine_tests::{Player, hash, load_file, run_to, save_file},
    sound::Sound,
    tests::{
        Asm, CDIC, CLOCK, HZ50, HZ60, LINE, SLAVE, Script, Seen, read, run, script, settled, write,
        write_byte,
    },
};

const SOURCE: u64 = CdiTimebase::AUDIO_SAMPLE;
const LEVEL: i16 = 0x1234;

fn listen(player: &mut Player, to: u64, seen: &mut Seen) {
    let mut recovery = player.slot();
    let outcome = player.run_cdi_with_output(&mut Play, Time::cdi(to), &mut recovery, seen);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
}

// The path by itself

fn direct(coding: Coding) -> AudioSector {
    AudioSector {
        address: 0,
        coding,
        first_in_map: false,
    }
}

#[test]
fn the_attenuator_mixes_both_sides_in_steps_of_a_decibel() {
    let mute = ATTENUATION_MUTE;
    let with = |steps| Attenuator {
        muted: false,
        steps,
    };
    let pair = [10_000, 1_000];
    assert_eq!(with([0, mute, 0, mute]).apply(pair), [10_000, 1_000]);
    // Left to left, left to right, right to right, right to left.
    assert_eq!(with([20, mute, mute, mute]).apply(pair), [1_000, 0]);
    assert_eq!(with([mute, 20, mute, mute]).apply(pair), [0, 1_000]);
    assert_eq!(with([mute, mute, 20, mute]).apply(pair), [0, 100]);
    assert_eq!(with([mute, mute, mute, 20]).apply(pair), [100, 0]);
    assert_eq!(with([6, mute, 1, mute]).apply(pair), [5_012, 891]);
    assert_eq!(with([44, 255, 0, 0]).apply([32_767, 0]), [207, 0]);
    // Steps 45..=127 attenuate per Green Book IV.6.3; bit 7 mutes.
    assert_eq!(
        with([45, mute, 60, mute]).apply([32_767, 10_000]),
        [184, 10]
    );
    assert_eq!(with([90, mute, 127, mute]).apply([32_767, 32_767]), [1, 0]);
    let muted = Attenuator {
        muted: true,
        ..Attenuator::RESET
    };
    assert_eq!(muted.apply(pair), [0, 0]);
}

#[test]
fn adpcm_and_cdda_mix_through_the_attenuator_and_clamp_cleanly() {
    let coding = Coding::from_byte(0x01).unwrap();
    let mut cdda_raw = [0u8; CDDA_FRAMES * 4];
    for chunk in cdda_raw.chunks_exact_mut(4) {
        chunk[..2].copy_from_slice(&20_000_i16.to_be_bytes());
        chunk[2..].copy_from_slice(&10_000_i16.to_be_bytes());
    }
    let q = [0u8; 12];

    // Feed a constant ADPCM sector, then switch to CD-DA while the ADPCM
    // resampler tail is still draining so both streams overlap at 44.1 kHz.
    let mut sound = Sound::new();
    sound.state.attenuator = Attenuator::new(6, ATTENUATION_MUTE, 6, ATTENUATION_MUTE);
    sound.start_adpcm(direct(coding), &vec![[20_000, -10_000]; 1_008]);
    let handover = 1_000 * SOURCE;
    sound.advance(handover);
    sound.made.clear();
    sound.start_disc(Sector {
        raw: &cdda_raw,
        q: &q,
        packs: None,
    });
    sound.advance(handover + 80 * SOURCE);
    // During the overlap, left sums +20_000 + +20_000 = +40_000 (attenuated by
    // -6 dB to ~20_047, well above the ~16_422 that early 16-bit clipping
    // would cap it at), while right cancels -10_000 + +10_000 near 0.
    let peak_left = sound
        .made
        .iter()
        .map(|pair| pair[0])
        .max()
        .unwrap_or_default();
    assert!(peak_left > 19_000, "peak_left={peak_left}");
    assert!(
        sound.made.iter().any(|pair| pair[1].abs() < 1_000),
        "right channel did not cancel during overlap"
    );

    // At 0 dB unity, the same overlap saturates to i16::MAX without wrapping.
    let mut loud = Sound::new();
    loud.start_adpcm(direct(coding), &vec![[25_000, -25_000]; 1_008]);
    loud.advance(handover);
    loud.made.clear();
    let mut loud_cdda = [0u8; CDDA_FRAMES * 4];
    for chunk in loud_cdda.chunks_exact_mut(4) {
        chunk[..2].copy_from_slice(&25_000_i16.to_be_bytes());
        chunk[2..].copy_from_slice(&(-25_000_i16).to_be_bytes());
    }
    loud.start_disc(Sector {
        raw: &loud_cdda,
        q: &q,
        packs: None,
    });
    loud.advance(handover + 80 * SOURCE);
    assert!(loud.made.iter().any(|pair| pair[0] == i16::MAX));
    assert!(loud.made.iter().any(|pair| pair[1] == i16::MIN));
}

#[test]
fn slave_attenuator_routing_mute_and_restore_round_trip() {
    let media = changed(&disc(0, 2, 4), |sector| {
        for chunk in sector.raw.chunks_exact_mut(4) {
            chunk[..2].copy_from_slice(&10_000_i16.to_le_bytes());
            chunk[2..].copy_from_slice(&(-2_000_i16).to_le_bytes());
        }
    });
    // Program SLAVE attenuation [LL=6 dB, LR=mute, RR=20 dB, RL=0 dB] and play
    // CD-DA: L_out = 5012 - 2000 = 3012, R_out = -200.
    let [m, s, f] = crate::drive::msf(PROGRAM + 2);
    let rom = Asm::default()
        .move_byte(0xc0, SLAVE + 5)
        .move_byte(6, SLAVE + 5)
        .move_byte(ATTENUATION_MUTE, SLAVE + 5)
        .move_byte(20, SLAVE + 5)
        .move_byte(0, SLAVE + 5)
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(u32::from_be_bytes([m, s, f, 0]), CDIC + 0x3c02)
        .move_word(command::PLAY_CDDA.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom();

    let boot = |id| player(id, rom.clone(), set(&[&media]));
    let mut source = boot(1);
    let cut = FIRST * SECTOR + 300 * SOURCE;
    let mut heard = Seen::default();
    listen(&mut source, cut, &mut heard);
    assert_eq!(
        source.machine().board().attenuator(),
        Attenuator::new(6, ATTENUATION_MUTE, 20, 0)
    );

    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));

    let end = (FIRST + 4) * SECTOR;
    let split = heard.sound.len();
    listen(&mut source, end, &mut heard);
    let settled_start = usize::try_from(FIRST * 640).unwrap() + 60;
    let settled_end = usize::try_from((FIRST + 4) * 640).unwrap();
    assert!(
        heard.sound[settled_start..settled_end]
            .iter()
            .all(|pair| *pair == [3_012, -200])
    );

    let expected = hash(&mut source);
    for (name, machine) in [("slot", &mut from_slot), ("file", &mut from_file)] {
        let mut tail = Seen::default();
        listen(machine, end, &mut tail);
        assert!(
            tail.sound[split..] == heard.sound[split..],
            "{name} restore changed routed PCM"
        );
        assert_eq!(hash(machine), expected, "{name} restore changed state");
    }

    // Global mute via SLAVE 0x82 silences output while preserving path steps;
    // unmute via SLAVE 0x83 restores the stored routing; reset clears both.
    let mut board = settled(HZ50);
    let set_route = [
        write_byte(SLAVE + 5, 0xc0),
        write_byte(SLAVE + 5, 6),
        write_byte(SLAVE + 5, ATTENUATION_MUTE.into()),
        write_byte(SLAVE + 5, 20),
        write_byte(SLAVE + 5, 0),
        write_byte(SLAVE + 5, 0x82),
    ];
    script(&mut board, LINE, SECTOR, &set_route, &mut Seen::default());
    assert!(board.attenuator().muted);
    assert_eq!(board.attenuator().steps, [6, ATTENUATION_MUTE, 20, 0]);
    assert_eq!(board.attenuator().apply([10_000, -2_000]), [0, 0]);

    let unmute = [write_byte(SLAVE + 5, 0x83)];
    script(
        &mut board,
        SECTOR,
        2 * SECTOR,
        &unmute,
        &mut Seen::default(),
    );
    assert!(!board.attenuator().muted);
    assert_eq!(board.attenuator().apply([10_000, -2_000]), [3_012, -200]);

    board.reset(2 * SECTOR);
    assert_eq!(board.attenuator(), Attenuator::RESET);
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
            sound.start_adpcm(direct(coding), &vec![[LEVEL, -LEVEL]; frames]);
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

// Behind the CDIC

#[test]
fn a_coding_that_nobody_plays_leaves_the_sound_alone() {
    for code in [0x21, 0x30, 0xff] {
        let mut board = settled(HZ50);
        let ops = [
            write(CDIC + 0x280a, 0x11),
            write(CDIC + 0x320a, code),
            write(CDIC + 0x3ffa, 0x2800),
        ];
        let middle = SECTOR + SECTOR / 2;
        script(&mut board, LINE, middle, &ops, &mut Seen::default());
        // Stop and resume, fetching the other bank one period early.
        let resume = [write(CDIC + 0x3ffa, 0), write(CDIC + 0x3ffa, 0x2800)];
        let end = 2 * SECTOR + 1;
        script(&mut board, middle, end, &resume, &mut Seen::default());
        assert_eq!(board.sound.state.frames, 1008);
        assert_eq!(board.sound.state.played, 505);
    }
}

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
fn cdda_stereo_and_q_resume_mid_frame_from_a_slot_and_a_file() {
    let media = changed(&disc(0, 1, 2), |sector| {
        let frame = SubQ::unpack(&sector.subcode).0[9];
        // Two different ramps, including both signed endpoints in the
        // first three pairs and a discontinuity at the sector boundary.
        for (i, pair) in (0_i16..).zip(sector.raw.chunks_exact_mut(4)) {
            let (left, right) = match i {
                0 => (i16::MIN, i16::MAX),
                1 => (-1, 1),
                587 => (i16::MAX, i16::MIN),
                _ => (i * 31 - 9_000, 12_000 - i * 19),
            };
            let (l, r) = if frame == 1 {
                (left, right)
            } else {
                (right, left)
            };
            pair[..2].copy_from_slice(&l.to_le_bytes());
            pair[2..].copy_from_slice(&r.to_le_bytes());
        }
        // R–W replace the first 96 RAM words, never the sound.
        sector.subcode.fill(0x15);
    });
    let boot = |id| player(id, reads(command::PLAY_CDDA, PROGRAM + 1), set(&[&media]));
    let mut source = boot(1);
    let cut = FIRST * SECTOR + 371 * SOURCE + 1;
    let mut heard = Seen::default();
    listen(&mut source, cut, &mut heard);
    let board = source.machine().board();
    assert_eq!(board.sound.state.played, 372);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(0x0a00), 0x15);
    assert_eq!(
        &board.sound.samples.bytes()[..2352],
        &media.sectors()[151].raw
    );
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));

    let end = (FIRST + 3) * SECTOR;
    let split = heard.sound.len();
    listen(&mut source, end, &mut heard);
    // Independent path from the normalized PCM to the host converter.
    // The converter runs from power on, including silence on both sides.
    let mut output = CdResampler::SILENT;
    let mut next = 0_u64;
    assert_eq!(heard.sound.len(), 10 * 640);
    for (n, &actual) in (0_u64..).zip(&heard.sound) {
        while next * 160 <= n * 147 {
            let pair = next
                .checked_sub(FIRST * 588)
                .and_then(|i| media.pcm_frame(151 * 588 + i))
                .unwrap_or_default();
            output.push(pair);
            next += 1;
        }
        let expected = output.pull().map(|v| v.clamp(-32_768, 32_767));
        assert_eq!(actual.map(i32::from), expected, "host sample {n}");
    }
    let expected = hash(&mut source);
    for machine in [&mut from_slot, &mut from_file] {
        let mut tail = Seen::default();
        listen(machine, end, &mut tail);
        assert!(tail.sound[split..] == heard.sound[split..], "restored PCM");
        let board = machine.machine().board();
        assert_eq!(board.cdic.memory_word(2340 + 10), 1);
        assert_eq!(board.cdic.memory_word(2340 + 18), 2);
        assert_eq!(board.cdic.peek(0x3ff6), FLAG);
        assert_eq!(board.sound.state.played, 588);
        assert_eq!(hash(machine), expected);
    }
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
fn a_map_samples_its_next_bank_before_a_write_ending_on_the_edge() {
    // CDIC quirk 9 (single source) and the board's device-before-bus order.
    for lead in [CLOCK, 0] {
        let mut board = settled(HZ50);
        let setup = [
            write(CDIC + 0x280a, 0x11),
            write(CDIC + 0x320a, 0x11),
            write(CDIC + 0x321c, 0x1234),
            write(CDIC + 0x3ffa, 0x2800),
        ];
        let edge = 3 * SECTOR;
        let from = edge - lead - 4 * CLOCK;
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        assert_eq!(board.cdic.peek(0x3ff4), 0);
        let fill = [write_byte(CDIC + 0x321c, 0x56)];
        let done = script(&mut board, from, edge + 1, &fill, &mut Seen::default());
        assert_eq!(done[0].end, edge - lead);
        assert_eq!(board.cdic.peek(0x321c), 0x5634);
        let left = if lead == 0 { 0x12 } else { 0x56 };
        assert_eq!(&board.sound.samples.bytes()[..4], &[0, left, 0, 0x34]);
        assert_eq!(board.cdic.peek(0x3ff4), FLAG);
    }
}

#[test]
fn a_resumed_map_clears_deemphasis_but_an_active_play_write_does_not() {
    // Machine note 25, single source. The first bank ends with a pulse.
    // Its converter tail is common to both runs. Only an uninterrupted
    // sequence filters the second bank with the first bank's history.
    let play = |resume: bool| {
        let mut board = settled(HZ50);
        let setup = [
            write(CDIC + 0x280a, 0x11),
            write(CDIC + 0x310a, 0x10f0),
            write(CDIC + 0x320a, 0x51),
            write(CDIC + 0x3ffa, 0x2800),
        ];
        let mut seen = Seen::default();
        let from = 2 * SECTOR;
        script(&mut board, LINE, from, &setup, &mut seen);
        let control = [write(CDIC + 0x3ffa, 0), write(CDIC + 0x3ffa, 0x2800)];
        let ops = if resume { &control[..] } else { &control[1..] };
        script(&mut board, from, 4 * SECTOR, ops, &mut seen);
        assert!(board.sound.state.emphasis);
        assert_eq!(board.cdic.peek(0x3ff4) == FLAG, !resume);
        seen.sound
    };
    let continuous = play(false);
    let resumed = play(true);
    let edge = 3 * 640;
    assert_eq!(continuous[..edge], resumed[..edge]);
    assert!(resumed[edge..].iter().any(|pair| *pair != [0; 2]));
    assert_ne!(continuous[edge..], resumed[edge..]);
}

#[test]
fn a_selected_disc_sector_takes_over_after_the_same_edge_map_fetch() {
    // CDIC quirks 6, 14 and 16 (single source, tie inferred, U-4645).
    let media = changed(&disc(0, 1, 0), |sector| {
        sector.raw[16..24].copy_from_slice(&[1, 0, 0x64, 0x91, 1, 0, 0x64, 0x91]);
        sector.raw[24..].fill(0);
        sector.raw[28..30].fill(0x10); // filter 1, no residual
        mode2::seal_form2(&mut sector.raw);
    });
    for selected in [false, true] {
        let mut board = settled(HZ50);
        board.load_discs(set(&[&media]));
        let setup = [
            write(CDIC + 0x3c06, 0x0100),
            write(CDIC + 0x3c02, 0x0002),
            write(CDIC + 0x3c00, command::READ_MODE_2.into()),
            write(CDIC + 0x3c0c, u32::from(selected)),
            write(CDIC + 0x3ffe, 0xc000),
            write(CDIC + 0x280a, 0x11),
            write(CDIC + 0x320a, 0x11),
            write(CDIC + 0x3ffa, 0x2800),
        ];
        // The seventh edge turns onto bank 1 just as the drive wants it.
        let edge = FIRST * SECTOR;
        let from = edge - SECTOR;
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        let refill = [read(CDIC + 0x3ff4), write(CDIC + 0x3b0a, 0x10f0)];
        script(&mut board, from, edge + 1, &refill, &mut Seen::default());
        assert_eq!(board.cdic.peek(0x3ff4), FLAG);
        assert_eq!(board.cdic.peek(0x3ff6), FLAG);
        assert_eq!(board.cdic.peek(0x3ffa) & AUDCTL_PLAYING != 0, !selected);
        let pcm = board.sound.samples.bytes();
        if selected {
            assert_eq!(board.cdic.peek(0x3b0a), 0);
            // The map's last pair was +/-4096. Filter 1 keeps 15/16.
            assert_eq!(&pcm[..4], &[0, 0x0f, 0, 0xf1]);
        } else {
            assert_eq!(board.cdic.peek(0x3b0a), 0x10f0);
            assert_eq!(&pcm[1007 * 4..1008 * 4], &[0, 0x10, 0, 0xf0]);
        }
    }
}

#[test]
fn a_saved_map_keeps_its_samples_predictors_and_refill_interrupt() {
    // CDIC quirks 9, 10, 12 and 14 (single source). Start with level A
    // stereo and finish with level C stereo. The interrupt handler marks
    // the consumed bank as the end of the map.
    let handler = 0x0040_0100;
    let mut program = Asm::default()
        .move_long(handler, 4 * 0x81)
        .move_word(0x81, CDIC + 0x3ffc)
        .move_word(0x11, CDIC + 0x280a)
        .move_word(0x10f0, CDIC + 0x310a) // last pair of bank 0
        .move_word(0xc5, CDIC + 0x320a) // low rate, emphasis, bit 7 set
        .move_word(0x1010, CDIC + 0x3210) // filter 1 on both sides
        .move_word(0x2800, CDIC + 0x3ffa)
        .words(&[0x4e72, 0x2000]);
    while program.here() < handler {
        program = program.words(&[0x4e71]);
    }
    let rom = program
        .words(&[0x33f9]) // MOVE.W ABUF to DRAM, releasing IN4
        .long(CDIC + 0x3ff4)
        .long(0x2000)
        .move_word(0xff, CDIC + 0x280a)
        .words(&[0x4e72, 0x2700])
        .rom();
    let boot = |id| player(id, rom.clone(), DiscSet::default());
    let mut source = boot(1);
    run_to(&mut source, 2 * SECTOR + 5 * SOURCE);
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));

    let finish = |machine: &mut Player| {
        let mut seen = Seen::default();
        listen(machine, 3 * SECTOR + 1, &mut seen);
        let board = machine.machine().board();
        assert_eq!(board.cdic.peek(0x3ff4), FLAG);
        assert_eq!(board.sound.state.frames, 2016);
        assert!(board.sound.state.emphasis);
        assert_eq!(&board.sound.samples.bytes()[..4], &[0, 0x0f, 0, 0xf1]);
        listen(machine, 11 * SECTOR, &mut seen);
        let board = machine.machine().board();
        assert_eq!(board.peek_dram(0x2000), Some(FLAG));
        assert_eq!(board.cdic.peek(0x3ff4), 0);
        assert_eq!(board.cdic.peek(0x280a), 0xff);
        assert_eq!(board.sound.state.played, 2016);
        assert!(seen.sound.iter().any(|pair| pair[0] > 0 && pair[1] < 0));
        listen(machine, 11 * SECTOR + 1, &mut seen);
        let board = machine.machine().board();
        assert_eq!(board.cdic.peek(0x3ffa), 0x2000 | AUDCTL_FINISHED);
        assert_eq!(board.cdic.peek(0x3ff4), FLAG);
        (seen.sound, hash(machine))
    };
    let (samples, state) = finish(&mut source);
    for (name, machine) in [("slot", &mut from_slot), ("file", &mut from_file)] {
        let (heard, restored) = finish(machine);
        assert_eq!(restored, state, "{name} restore changed the state");
        assert!(heard == samples, "{name} restore changed the samples");
    }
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
    sound.start_adpcm(direct(Coding::from_byte(0).unwrap()), &[[LEVEL; 2]; 1_000]);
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
        |state| state.output = CdiOutput::POWER_ON,
        |state| {
            state
                .output
                .advance(LINE + OUTPUT_PERIOD, || [0; 2], |_, _| {});
        },
        |state| state.output.advance(LINE + SOURCE, || [0; 2], |_, _| {}),
        |state| state.played = 1,
        |state| state.frames = 5_000,
        |state| state.disc = true,
        |state| state.waiting = 4,
    ];
    for change in changes {
        let mut scalars = good;
        change(&mut scalars.audio);
        assert!(Board::validate_cut(HZ50, &scalars, Time::cdi(LINE)).is_err());
    }
}

#[test]
fn adpcm_37800_and_18900_output_through_top_audio_is_cut_invariant() {
    let atten = Attenuator::new(6, ATTENUATION_MUTE, 1, ATTENUATION_MUTE);
    for (code, expected_low_rate) in [(0x11_u8, false), (0x01, false), (0x05, true)] {
        let coding = Coding::from_byte(code).unwrap();
        assert_eq!(coding.low_rate, expected_low_rate);
        let sides = if coding.stereo { 2 } else { 1 };
        let frames = 18 * 28 * coding.width.units() / sides;
        let periods = u64::from(sector_periods(code));
        let sector_ticks = periods * SECTOR;
        let pairs: Vec<[i16; 2]> = (0..frames)
            .map(|i| {
                if i < 64 {
                    let ramp = i16::try_from(i * 100).unwrap_or(0);
                    [ramp, -ramp]
                } else {
                    [LEVEL, -LEVEL]
                }
            })
            .collect();

        // Whole run across two ADPCM sectors plus one trailing silent sector.
        let end = 2 * sector_ticks + SECTOR;
        let mut whole = Sound::new();
        whole.state.attenuator = atten;
        for turn in 0..2 {
            let start = turn * sector_ticks;
            whole.advance(start);
            whole.start_adpcm(direct(coding), &pairs);
        }
        whole.advance(end);
        let total_frames = usize::try_from((2 * periods + 1) * 640).unwrap();
        assert_eq!(whole.made.len(), total_frames, "{code:#04x}");
        assert_eq!(
            whole.state.output.next_index(),
            (2 * periods + 1) * 640,
            "{code:#04x}"
        );
        assert!(whole.state.is_valid(end), "{code:#04x}");

        let settled = atten.apply_clamped([i32::from(LEVEL), -i32::from(LEVEL)]);
        let mid = usize::try_from(sector_ticks / OUTPUT_PERIOD).unwrap();
        assert!(
            whole.made[mid - 200..mid - 20]
                .iter()
                .all(|&pair| pair == settled),
            "{code:#04x}: expected settled {settled:?}"
        );
        assert!(
            whole.made[total_frames - 100..]
                .iter()
                .all(|&pair| pair == [0; 2]),
            "{code:#04x}: tail did not drain to silence"
        );
        assert!(whole.state.output.quiescent(), "{code:#04x}");

        // Arbitrary partitioned cuts including grid boundaries and prime steps.
        let mut split = Sound::new();
        split.state.attenuator = atten;
        let mut at = 0_u64;
        let mut step = 7_919_u64;
        for turn in 0..2 {
            let start = turn * sector_ticks;
            while at < start {
                at = start.min(at + step);
                step = step * 13 % 100_000_007 + 1;
                split.advance(at);
                assert!(split.state.is_valid(at));
            }
            split.start_adpcm(direct(coding), &pairs);
        }
        let coincidence = 160 * OUTPUT_PERIOD;
        for boundary in [
            sector_ticks + 1,
            sector_ticks + OUTPUT_PERIOD - 1,
            sector_ticks + OUTPUT_PERIOD,
            sector_ticks + SOURCE,
            sector_ticks + coincidence,
            end,
        ] {
            while at < boundary {
                at = boundary.min(at + step);
                step = step * 17 % 250_000_013 + 1;
                split.advance(at);
                assert!(split.state.is_valid(at));
            }
        }
        assert!(split.made == whole.made, "{code:#04x}: cuts changed PCM");
        assert_eq!(split.state, whole.state, "{code:#04x}: cuts changed state");
    }
}

struct PcmCapture {
    batches: usize,
    next: u64,
    frames: Vec<[i16; 2]>,
}

impl FrameSink for PcmCapture {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, RATE);
        assert_eq!(batch.first, self.next);
        self.next += batch.frames.len() as u64;
        self.frames.extend_from_slice(batch.frames);
        self.batches += 1;
    }
}

fn run_pcm_script(
    board: &mut Board,
    from: u64,
    to: u64,
    ops: &[top_bus::CycleReq],
    capture: &mut PcmCapture,
) {
    let mut master = Script::new(board.align(from), ops);
    let mut sink = Output {
        frame: capture,
        fault: |_, _| panic!("unexpected fault"),
    };
    run(board, &mut master, from, to, &mut sink);
}

#[test]
fn mixed_streams_mute_silence_reset_and_pcm_batch_through_top_audio() {
    let media = changed(&disc(0, 1, 8), |sector| {
        for chunk in sector.raw.chunks_exact_mut(4) {
            chunk[..2].copy_from_slice(&12_000_i16.to_le_bytes());
            chunk[2..].copy_from_slice(&(-8_000_i16).to_le_bytes());
        }
    });
    let mut board = settled(HZ50);
    board.load_discs(set(&[&media]));

    let mut capture = PcmCapture {
        batches: 0,
        next: board.sound.state.output.next_index(),
        frames: Vec::new(),
    };

    // Start CD-DA playback at PROGRAM + 1 with unity stereo.
    let [m, s, f] = crate::drive::msf(PROGRAM + 1);
    let start_cdda = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, u32::from(u16::from_be_bytes([m, s]))),
        write(CDIC + 0x3c04, u32::from(u16::from_be_bytes([f, 0]))),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let after_cdda = (FIRST + 2) * SECTOR;
    run_pcm_script(&mut board, LINE, after_cdda, &start_cdda, &mut capture);
    assert!(capture.batches > 0);
    assert_eq!(capture.next, board.sound.state.output.next_index());
    assert_eq!(capture.frames.last(), Some(&[12_000, -8_000]));

    // Global mute via SLAVE 0x82 silences output to exact [0, 0].
    let mute_at = after_cdda + SECTOR;
    run_pcm_script(
        &mut board,
        after_cdda,
        mute_at,
        &[write_byte(SLAVE + 5, 0x82)],
        &mut capture,
    );
    assert!(
        capture.frames[capture.frames.len() - 100..]
            .iter()
            .all(|&pair| pair == [0, 0])
    );

    // Unmute via SLAVE 0x83 restores the CD-DA signal.
    let unmute_at = mute_at + SECTOR;
    run_pcm_script(
        &mut board,
        mute_at,
        unmute_at,
        &[write_byte(SLAVE + 5, 0x83)],
        &mut capture,
    );
    assert_eq!(capture.frames.last(), Some(&[12_000, -8_000]));

    // Per-path mute (all four bytes with bit 7 set) also silences output.
    let path_mute_at = unmute_at + SECTOR;
    let mute_paths = [
        write_byte(SLAVE + 5, 0xc0),
        write_byte(SLAVE + 5, ATTENUATION_MUTE.into()),
        write_byte(SLAVE + 5, ATTENUATION_MUTE.into()),
        write_byte(SLAVE + 5, ATTENUATION_MUTE.into()),
        write_byte(SLAVE + 5, ATTENUATION_MUTE.into()),
    ];
    run_pcm_script(
        &mut board,
        unmute_at,
        path_mute_at,
        &mute_paths,
        &mut capture,
    );
    assert!(
        capture.frames[capture.frames.len() - 100..]
            .iter()
            .all(|&pair| pair == [0, 0])
    );

    // Board reset keeps monotonic 48 kHz frame indices and drains cleanly.
    board.reset(path_mute_at);
    let after_reset = path_mute_at + SECTOR;
    run_pcm_script(&mut board, path_mute_at, after_reset, &[], &mut capture);
    assert_eq!(capture.next, board.sound.state.output.next_index());
    assert_eq!(capture.next, after_reset.div_ceil(OUTPUT_PERIOD));
    assert!(board.sound.state.output.quiescent());
    assert_eq!(board.attenuator(), Attenuator::RESET);
}

#[test]
fn adpcm_low_rate_and_cdda_savestate_round_trip_through_top_audio() {
    // Play a level C 18.9 kHz stereo ADPCM map with non-unity SLAVE routing
    // [LL=6 dB, LR=mute, RR=20 dB, RL=0 dB], then take over with CD-DA while
    // saving and restoring mid-sector through both positional slot and file.
    let media = changed(&disc(0, 1, 3), |sector| {
        for chunk in sector.raw.chunks_exact_mut(4) {
            chunk[..2].copy_from_slice(&10_000_i16.to_le_bytes());
            chunk[2..].copy_from_slice(&(-2_000_i16).to_le_bytes());
        }
    });
    let [m, s, f] = crate::drive::msf(PROGRAM + 1);
    let rom = Asm::default()
        .move_byte(0xc0, SLAVE + 5)
        .move_byte(6, SLAVE + 5)
        .move_byte(ATTENUATION_MUTE, SLAVE + 5)
        .move_byte(20, SLAVE + 5)
        .move_byte(0, SLAVE + 5)
        .move_word(0x05, CDIC + 0x280a) // level C stereo (18.9 kHz)
        .move_word(0x7979, CDIC + 0x281c) // non-zero left/right 4-bit nibbles at sample 0
        .move_word(0x7979, CDIC + 0x2820) // non-zero left/right 4-bit nibbles at sample 1
        .move_word(0x2800, CDIC + 0x3ffa) // start audio map
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(u32::from_be_bytes([m, s, f, 0]), CDIC + 0x3c02)
        .move_word(command::PLAY_CDDA.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom();

    let boot = |id| player(id, rom.clone(), set(&[&media]));
    let mut source = boot(1);
    // Cut off both the 44.1 kHz and 48 kHz grids while the 18.9 kHz ADPCM map
    // is actively playing and before CD-DA arrives at FIRST * SECTOR.
    let cut = 2 * SECTOR + 137 * SOURCE + 3_333_333;
    let mut heard = Seen::default();
    listen(&mut source, cut, &mut heard);
    assert_eq!(source.cdi_audio_position(), cut.div_ceil(OUTPUT_PERIOD));
    assert!(!source.machine().board().sound.state.disc);
    assert!(heard.sound.iter().any(|&pair| pair != [0, 0]));

    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));

    let end = (FIRST + 3) * SECTOR;
    let split = heard.sound.len();
    listen(&mut source, end, &mut heard);
    let settled_start = usize::try_from(FIRST * 640).unwrap() + 80;
    let settled_end = usize::try_from((FIRST + 3) * 640).unwrap();
    assert!(
        heard.sound[settled_start..settled_end]
            .iter()
            .all(|&pair| pair == [3_012, -200])
    );

    let expected = hash(&mut source);
    for (name, machine) in [("slot", &mut from_slot), ("file", &mut from_file)] {
        let mut tail = Seen::default();
        listen(machine, end, &mut tail);
        assert!(
            tail.sound[split..] == heard.sound[split..],
            "{name} restore diverged on 48 kHz output"
        );
        assert_eq!(hash(machine), expected, "{name} restore diverged on state");
    }
}

#[test]
fn cdda_mutes_on_data_tracks_and_plays_cleanly_on_audio_tracks() {
    // 2 data frames followed by 3 audio frames carrying constant stereo PCM.
    let media = changed(&disc(0x5a, 2, 3), |sector| {
        if sector.raw[..12] != mode2::SYNC {
            for chunk in sector.raw.chunks_exact_mut(4) {
                chunk[..2].copy_from_slice(&14_000_i16.to_le_bytes());
                chunk[2..].copy_from_slice(&(-9_000_i16).to_le_bytes());
            }
        }
    });
    let mut board = settled(HZ50);
    board.load_discs(set(&[&media]));

    // Start PLAY_CDDA at PROGRAM (data track 1). Q and XBUF still arrive,
    // while audio stays strictly silent across both data frames.
    let start_on_data = [
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0000),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let mut seen = Seen::default();
    let after_data = (FIRST + 2) * SECTOR;
    script(&mut board, LINE, after_data, &start_on_data, &mut seen);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert!(
        seen.sound.iter().all(|&pair| pair == [0, 0]),
        "CD-DA leaked data-track bytes to audio output"
    );

    // Crossing seamlessly into track 2 (audio) plays clean stereo PCM.
    let after_audio = after_data + 2 * SECTOR;
    script(&mut board, after_data, after_audio, &[], &mut seen);
    assert_eq!(seen.sound.last(), Some(&[14_000, -9_000]));

    // Seeking back onto track 1 (data) mutes cleanly back to exact [0, 0].
    let back_to_data = [
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0000),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let end = after_audio + (FIRST + 2) * SECTOR;
    script(&mut board, after_audio, end, &back_to_data, &mut seen);
    assert!(
        seen.sound[seen.sound.len() - 640..]
            .iter()
            .all(|&pair| pair == [0, 0])
    );
    assert!(board.sound.state.output.quiescent());
}

#[test]
fn lid_open_mutes_cdda_and_survives_savestate_round_trip() {
    let media = changed(&disc(0, 1, 4), |sector| {
        if sector.raw[..12] != mode2::SYNC {
            for chunk in sector.raw.chunks_exact_mut(4) {
                chunk[..2].copy_from_slice(&12_000_i16.to_le_bytes());
                chunk[2..].copy_from_slice(&(-12_000_i16).to_le_bytes());
            }
        }
    });
    let boot = |id| player(id, reads(command::PLAY_CDDA, PROGRAM + 1), set(&[&media]));
    let mut source = boot(1);
    let cut = FIRST * SECTOR + 250 * SOURCE;
    let mut heard = Seen::default();
    listen(&mut source, cut, &mut heard);
    assert!(source.machine().board().sound.state.disc);
    assert!(source.machine().board().sound.state.played < 588);
    assert!(heard.sound.iter().any(|&pair| pair != [0, 0]));

    // Open lid mid-CD-DA sector: stops drive, mutes remaining unplayed samples,
    // survives slot + file savestate round-trip, and drains cleanly to [0, 0].
    source
        .cdi_set_tray(Tray {
            open: true,
            disc: Some(0),
        })
        .unwrap();
    let board = source.machine().board();
    assert_eq!(board.cdic.peek(0x3ffe), top_cdic::DBUF_BUFFER);
    assert_eq!(board.cdic.next_request(), None);
    assert_eq!(board.sound.state.played, board.sound.state.frames);

    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));

    let end = (FIRST + 3) * SECTOR;
    let split = heard.sound.len();
    listen(&mut source, end, &mut heard);
    // Samples right after the resampler tail drains are already [0, 0] while
    // still inside the interrupted sector (which would otherwise run to
    // split + ~368 frames).
    assert!(
        heard.sound[split + 80..split + 340]
            .iter()
            .all(|&pair| pair == [0, 0]),
        "interrupted CD-DA sector did not mute immediately after lid open"
    );
    assert!(source.machine().board().sound.state.output.quiescent());

    let expected = hash(&mut source);
    for (name, machine) in [("slot", &mut from_slot), ("file", &mut from_file)] {
        let mut tail = Seen::default();
        listen(machine, end, &mut tail);
        assert!(
            tail.sound[split..] == heard.sound[split..],
            "{name} restore diverged after lid open"
        );
        assert_eq!(hash(machine), expected, "{name} restore diverged on state");
    }
}

#[test]
fn lid_open_mutes_direct_adpcm_while_preserving_ram_sound_maps() {
    // Fill all 18 sound groups so the 4-period level B stereo sector stays
    // loud throughout its full duration unless stop_playback mutes it.
    let adpcm_media = changed(&disc(0, 2, 0), |sector| {
        sector.raw[16..24].copy_from_slice(&[1, 0, 0x64, 0x01, 1, 0, 0x64, 0x01]);
        sector.raw[24..].fill(0);
        for group in sector.raw[24..2328].chunks_exact_mut(128) {
            group[..16].fill(0);
            group[16..].fill(0x77);
        }
        mode2::seal_form2(&mut sector.raw);
    });
    let mut board = settled(HZ50);
    board.load_discs(set(&[&adpcm_media]));
    let start_direct = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0000),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let direct_cut = FIRST * SECTOR + 100 * SOURCE;
    let mut direct_seen = Seen::default();
    script(
        &mut board,
        LINE,
        direct_cut,
        &start_direct,
        &mut direct_seen,
    );
    assert!(board.sound.state.played < board.sound.state.frames);
    board.set_tray(Tray {
        open: true,
        disc: Some(0),
    });
    assert_eq!(board.sound.state.played, board.sound.state.frames);
    assert_eq!(board.cdic.next_request(), None);
    let mute_at = direct_seen.sound.len();
    let poll = [
        write(CDIC + 0x3ffa, AUDCTL_PLAYING.into()),
        read(CDIC + 0x3ffa),
    ];
    let done = script(
        &mut board,
        direct_cut,
        direct_cut + 2 * SECTOR,
        &poll,
        &mut direct_seen,
    );
    assert_eq!(done[1].data, u32::from(AUDCTL_FINISHED));
    // All samples after the resampler tail drains are exact [0, 0], well
    // before the 4-period ADPCM sector would have ended naturally.
    assert!(
        direct_seen.sound[mute_at + 120..]
            .iter()
            .all(|&pair| pair == [0, 0]),
        "direct ADPCM did not mute immediately after lid open"
    );

    // RAM sound map alongside a Mode 2 read survives lid open untouched.
    let mut map_board = settled(HZ50);
    map_board.load_discs(set(&[&adpcm_media]));
    let start_map_and_read = [
        write(CDIC + 0x280a, 0x11),
        write(CDIC + 0x320a, 0x11),
        write(CDIC + 0x281c, 0x7979),
        write(CDIC + 0x321c, 0x7979),
        write(CDIC + 0x3ffa, 0x2800),
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let mut map_seen = Seen::default();
    script(
        &mut map_board,
        LINE,
        2 * SECTOR,
        &start_map_and_read,
        &mut map_seen,
    );
    map_board.set_tray(Tray {
        open: true,
        disc: Some(0),
    });
    assert_eq!(map_board.cdic.peek(0x3ffe), 0);
    assert_ne!(map_board.cdic.peek(0x3ffa) & AUDCTL_PLAYING, 0);
    let after_open = map_seen.sound.len();
    script(&mut map_board, 2 * SECTOR, 4 * SECTOR, &[], &mut map_seen);
    assert_eq!(map_board.cdic.peek(0x3ff4), FLAG);
    assert!(
        map_seen.sound[after_open..]
            .iter()
            .any(|&pair| pair != [0, 0]),
        "RAM sound map went silent after lid open"
    );
}

#[test]
fn cdda_hitting_lead_out_aborts_cleanly_preserves_busy_window_and_recovers() {
    let media = changed(&disc(0, 1, 2), |sector| {
        if sector.raw[..12] != mode2::SYNC {
            for chunk in sector.raw.chunks_exact_mut(4) {
                chunk[..2].copy_from_slice(&11_000_i16.to_le_bytes());
                chunk[2..].copy_from_slice(&(-7_000_i16).to_le_bytes());
            }
        }
    });
    let mut board = settled(HZ50);
    board.load_discs(set(&[&media]));
    let play_cmd = [
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0100),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let mut seen = Seen::default();
    // Frames +1 and +2 arrive at edges FIRST and FIRST+1; edge FIRST+2 hits
    // lead-out (Unreadable).
    let lead_out_edge = (FIRST + 2) * SECTOR;
    script(&mut board, LINE, lead_out_edge + 1, &play_cmd, &mut seen);
    assert_eq!(board.cdic.peek(0x3ffe), 0);
    assert_eq!(board.cdic.next_request(), None);
    assert_eq!(board.sound.state.played, 588);

    // Quirk 17's second busy period is still running right after lead-out,
    // and expires cleanly on the following sector edge.
    let poll = [
        write(CDIC + 0x3ffa, AUDCTL_PLAYING.into()),
        read(CDIC + 0x3ffa),
    ];
    let still_busy = script(
        &mut board,
        lead_out_edge + 1,
        lead_out_edge + 100 * CLOCK,
        &poll,
        &mut seen,
    );
    assert_eq!(still_busy[1].data, 0);

    let done_edge = lead_out_edge + SECTOR;
    script(
        &mut board,
        lead_out_edge + 100 * CLOCK,
        done_edge + 1,
        &[],
        &mut seen,
    );
    let finished = script(
        &mut board,
        done_edge + 1,
        done_edge + 100 * CLOCK,
        &poll,
        &mut seen,
    );
    assert_eq!(finished[1].data, u32::from(AUDCTL_FINISHED));
    assert!(board.sound.state.output.quiescent());

    // Recovery: a fresh PLAY_CDDA plays stereo PCM again cleanly.
    let recover_end = done_edge + (FIRST + 1) * SECTOR;
    script(
        &mut board,
        done_edge + 100 * CLOCK,
        recover_end,
        &play_cmd,
        &mut seen,
    );
    assert_eq!(seen.sound.last(), Some(&[11_000, -7_000]));
}

#[test]
fn invalid_coding_on_direct_adpcm_drains_cleanly_and_recovers() {
    // 3 Mode 2 Form 2 audio sectors: valid -> unsupported coding (0x30) -> valid.
    let base = disc(0, 3, 0);
    let mut sectors: Vec<_> = base.sectors().into();
    for (offset, coding) in [(0_u32, 0x11_u8), (1, 0x30), (2, 0x11)] {
        let raw = &mut sectors[(PROGRAM + offset) as usize].raw;
        raw[16..24].copy_from_slice(&[1, 0, 0x64, coding, 1, 0, 0x64, coding]);
        raw[24..].fill(0);
        raw[24..40].fill(0x00);
        raw[40..152].fill(0x79);
        mode2::seal_form2(raw);
    }
    let media = pressed(base.tracks(), sectors.into());
    let mut board = settled(HZ50);
    board.load_discs(set(&[&media]));
    let start = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let mut seen = Seen::default();
    let e0 = FIRST * SECTOR;
    script(&mut board, LINE, e0 + 1, &start, &mut seen);
    assert_eq!(board.sound.state.frames, 1_008);

    // Frame +1 has unsupported coding 0x30: sets audio_periods=0, does not
    // panic or wedge; frame +2 recovers cleanly and starts a new ADPCM sector.
    let e1 = e0 + SECTOR;
    script(
        &mut board,
        e0 + 1,
        e1 + 1,
        &[read(CDIC + 0x3ff6)],
        &mut seen,
    );
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    let poll = [
        write(CDIC + 0x3ffa, AUDCTL_PLAYING.into()),
        read(CDIC + 0x3ffa),
    ];
    let done = script(&mut board, e1 + 1, e1 + 100 * CLOCK, &poll, &mut seen);
    assert_eq!(done[1].data, u32::from(AUDCTL_FINISHED));

    let e2 = e1 + SECTOR;
    script(&mut board, e1 + 100 * CLOCK, e2 + 1, &[], &mut seen);
    assert_eq!(board.sound.state.frames, 1_008);
    assert!(board.sound.state.played <= 1);
    script(&mut board, e2 + 1, e2 + SECTOR, &[], &mut seen);
    assert!(board.sound.state.played > 100);
    assert!(
        seen.sound[seen.sound.len() - 640..]
            .iter()
            .any(|&pair| pair != [0, 0])
    );
}
