// SPDX-License-Identifier: MPL-2.0
//! The drive with discs made here: what reaches the CDIC, a host that fails
//! to read, and discs in states.

extern crate alloc;

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicBool, Ordering},
};

use top_cdi::slave::Disc;
use top_cdic::{
    ADPCM_BUFFER_0, ADPCM_BUFFER_1, Cdic, DATA_BUFFER_0, DATA_BUFFER_1, DBUF_BUFFER, DBUF_READING,
    FLAG, Playback, ReadKind, Sector, SectorRequest, command,
};
use top_core::{Play, RunOutcome};
use top_disc::{
    CdMedia, CdSector, CdTrack, DiscSet, DiscType, Frame, FrameSource, LeadIn, MediaFault, mode2,
    subchannel::{SYMBOLS, SubQ},
};
use top_mcd212::regs::Channel;
use top_state::Stateful;
use top_time::{CdiTimebase, Time};

use super::*;
use crate::{
    drive::{Drive, DriveRead, contents, msf},
    machine_tests::{Player, hash, launch, load_file, run_to, save_file},
    tests::{
        Asm, CDIC, CLOCK, HZ50, LINE, SLAVE, Seen, iack, read, read_byte, script, settled, write,
        write_byte,
    },
};

/// A read issued before the first edge skips six edges (CDIC quirk 4).
pub(crate) const FIRST: u64 = 7;
pub(crate) const SECTOR: u64 = CdiTimebase::DISC_SECTOR;
/// First frame of the program area.
pub(crate) const PROGRAM: u32 = 150;
/// Place of the Q channel in a data buffer.
const Q: u16 = 2_340;

fn position(track: u8, frame: u32) -> SubQ {
    let [m, s, f] = msf(frame);
    SubQ::sealed([0x41, track, 1, 0, 0, 0, 0, m, s, f])
}

/// A Mode 2 Form 1 data sector of file 1, channel 0.
fn data_sector(frame: u32, fill: u8) -> [u8; 2352] {
    let mut raw = [fill; 2352];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..15].copy_from_slice(&msf(frame));
    raw[15] = mode2::MODE;
    raw[16..24].copy_from_slice(&[1, 0, 8, 0, 1, 0, 8, 0]);
    mode2::seal_form1(&mut raw);
    raw
}

/// A disc with one data track, and an audio track after it if it has frames.
pub(crate) fn disc(fill: u8, data: u32, audio: u32) -> CdMedia {
    let end = PROGRAM + data;
    let mut tracks = vec![CdTrack {
        start: 0,
        index_one: PROGRAM,
        data: true,
    }];
    if audio != 0 {
        tracks.push(CdTrack {
            start: end,
            index_one: end,
            data: false,
        });
    }
    let sectors: Box<[_]> = (0..end + audio)
        .map(|frame| {
            let raw = if frame < end {
                data_sector(frame, fill)
            } else {
                core::array::from_fn(|n| if n % 2 == 0 { 0x34 } else { 0x12 })
            };
            let mut subcode = [0; SYMBOLS];
            position(if frame < end { 1 } else { 2 }, frame).pack(&mut subcode);
            CdSector { raw, subcode }
        })
        .collect();
    pressed(&tracks, sectors)
}

/// A disc of the host with these sectors.
pub(crate) fn pressed(tracks: &[CdTrack], sectors: Box<[CdSector]>) -> CdMedia {
    let lead_out = u32::try_from(sectors.len()).unwrap();
    let disc = CdMedia::new(tracks.into(), lead_out).unwrap();
    let disc = disc.with_sectors(sectors).unwrap();
    let digest = disc.media_digest();
    disc.with_fingerprint(digest)
}

/// The same disc after a change of every sector.
pub(crate) fn changed(disc: &CdMedia, change: impl Fn(&mut CdSector)) -> CdMedia {
    let mut sectors: Vec<_> = disc.sectors().into();
    sectors.iter_mut().for_each(change);
    pressed(disc.tracks(), sectors.into())
}

pub(crate) fn set(discs: &[&CdMedia]) -> DiscSet {
    DiscSet::new(discs.iter().map(|&disc| disc.clone()).collect()).unwrap_or_default()
}

/// A program that gives the CDIC one read command and sleeps.
pub(crate) fn reads(code: u8, from: u32) -> Vec<u8> {
    let [m, s, f] = msf(from);
    Asm::default()
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(u32::from_be_bytes([m, s, f, 0]), CDIC + 0x3c02)
        .move_word(code.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom()
}

pub(crate) fn player(instance: u64, rom: Vec<u8>, discs: DiscSet) -> Player {
    let launch = Launch {
        discs,
        ..launch(HZ50, &rom.into())
    };
    let machine = Machine::new(launch).unwrap();
    Cdi::power_on(machine, NonZeroU64::new(instance).unwrap()).unwrap()
}

fn words(player: &Player, from: u16, count: u16) -> Vec<u16> {
    let chip = player.machine().board().disc_interface();
    (0..count).map(|n| chip.memory_word(from + 2 * n)).collect()
}

fn big_endian(bytes: &[u8]) -> Vec<u16> {
    let pairs = bytes.chunks_exact(2);
    pairs.map(|b| u16::from_be_bytes([b[0], b[1]])).collect()
}

fn data_buffer(player: &Player) -> u16 {
    player.machine().board().disc_interface().peek(0x3ffe)
}

// Reading

#[test]
fn a_seek_latched_on_a_sector_edge_misses_that_edge() {
    let disc = disc(0x5a, 2, 0);
    for (lead, first) in [(1, 7), (0, 8)] {
        let mut board = settled(HZ50);
        board.load_discs(set(&[&disc]));
        let setup = [
            write(CDIC + 0x3c02, 0x0002),
            write(CDIC + 0x3c00, command::SEEK.into()),
        ];
        let latch = SECTOR - lead * CLOCK;
        let from = latch - 4 * CLOCK;
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        let start = [write(CDIC + 0x3ffe, 0xc000)];
        let edge = first * SECTOR;
        let done = script(&mut board, from, edge, &start, &mut Seen::default());
        assert_eq!(done[0].end, latch);
        assert!(!board.cdic.interrupt());
        assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING);
        script(&mut board, edge, edge + 1, &[], &mut Seen::default());
        assert_eq!(board.cdic.peek(0x3ff6), 0x8000);
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_1), 0x0002);
        assert_eq!((board.wires.ipl.level, board.wires.ipl.since), (4, edge));
    }
}

#[test]
fn a_reset_code_written_on_the_sector_edge_stops_after_the_next_sector() {
    let disc = disc(0x5a, 3, 0);
    let edge = FIRST * SECTOR;
    for lead in [CLOCK, 0] {
        let mut board = settled(HZ50);
        board.load_discs(set(&[&disc]));
        let setup = [
            write(CDIC + 0x3c02, 0x0002),
            write(CDIC + 0x3c00, command::SEEK.into()),
            write(CDIC + 0x3ffe, 0xc000),
        ];
        let from = edge - lead - 4 * CLOCK;
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        // A byte write to CMD alone. The disc runs before the ending bus
        // cycle on a tie (ADR-0054 §4), so that sector still sees SEEK.
        let reset = [write_byte(CDIC + 0x3c01, command::RESET_MODE_2.into())];
        let after = edge + CLOCK;
        let done = script(&mut board, from, after, &reset, &mut Seen::default());
        assert_eq!(done[0].end, edge - lead);
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), 0x0002);
        assert_eq!(board.cdic.next_request().is_some(), lead == 0);
        let ack = [read(CDIC + 0x3ff6)];
        let end = edge + 2 * SECTOR + 1;
        let done = script(&mut board, after, end, &ack, &mut Seen::default());
        assert_eq!(done[0].data, 0x8000);
        assert_eq!(board.cdic.next_request(), None);
        assert_eq!(board.cdic.interrupt(), lead == 0);
        let second = if lead == 0 { 0x0102 } else { 0 };
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_0 + 2), second);
    }
}

#[test]
fn play_replaces_the_table_of_contents_and_stop_keeps_the_last_interrupt() {
    let disc = disc(0, 2, 3);
    let mut board = settled(HZ50);
    board.load_discs(set(&[&disc]));
    let toc = [
        write(CDIC + 0x3c00, command::READ_CONTENTS.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let first = FIRST * SECTOR + CLOCK;
    script(&mut board, LINE, first, &toc, &mut Seen::default());
    // The lead-in lists track 2, starting at 00:02:02.
    let q = DATA_BUFFER_1 + Q;
    assert_eq!(board.cdic.memory_word(q + 4), 2);
    assert_eq!(board.cdic.memory_word(q + 16), 2);
    assert_eq!(board.cdic.memory_word(q + 18), 2);
    let play = [
        read(CDIC + 0x3ff6),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0200),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc001),
    ];
    let edge = 2 * FIRST * SECTOR;
    let done = script(&mut board, first, edge, &play, &mut Seen::default());
    assert_eq!(done[0].data, 0x8000);
    assert!(!board.cdic.interrupt());
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_0), 0);
    let stop = [
        write(CDIC + 0x3c00, command::STOP.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let end = edge + 2 * SECTOR;
    script(&mut board, edge, end, &stop, &mut Seen::default());
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_0), 0x1234);
    assert_eq!(board.cdic.memory_word(q + 4), 2);
    assert_eq!(board.cdic.next_request(), None);
    assert_eq!((board.wires.ipl.level, board.wires.ipl.since), (4, edge));
    assert_eq!(board.cdic.peek(0x3ff6), 0x8000);
    assert_eq!(board.sound.state.played, 588);
}

#[test]
fn a_saved_cdda_read_delivers_packs_and_sound_before_reset_stops_it() {
    let disc = changed(&disc(0, 2, 3), |sector| {
        sector.subcode.iter_mut().for_each(|symbol| *symbol |= 9);
    });
    let rom = Asm::default()
        .move_long(0x0002_0200, CDIC + 0x3c02)
        .move_word(command::PLAY_CDDA.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .move_word(command::RESET_MODE_1.into(), CDIC + 0x3c00)
        .words(&[0x4e72, 0x2700])
        .rom();
    let boot = |id| player(id, rom.clone(), set(&[&disc]));
    let mut source = boot(1);
    let edge = FIRST * SECTOR;
    run_to(&mut source, edge);
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));
    for player in [&mut source, &mut from_slot, &mut from_file] {
        run_to(player, edge + 1);
        let board = player.machine().board();
        assert_eq!(board.cdic.next_request(), None);
        assert_eq!(board.cdic.peek(0x3ff6), 0x8000);
        assert_eq!(words(player, DATA_BUFFER_1, 96), [9; 96]);
        assert_eq!(board.sound.state.frames, 588);
        assert_eq!(&board.sound.samples.bytes()[..4], &[0x34, 0x12, 0x34, 0x12]);
        run_to(player, edge + SECTOR + 1);
        assert_eq!(data_buffer(player), DBUF_READING | DBUF_BUFFER);
        assert_eq!(words(player, DATA_BUFFER_0, 1), [0]);
    }
    let expected = hash(&mut source);
    assert_eq!(hash(&mut from_slot), expected);
    assert_eq!(hash(&mut from_file), expected);
}

#[test]
fn a_saved_seek_follows_the_sector_clock_restarted_by_the_slave() {
    // Increment a word kept across reset. On the second boot, skip the
    // SLAVE reset request and issue a seek before the first sector edge.
    let rom = Asm::default()
        .words(&[0x5279])
        .long(0x2000)
        .words(&[0x0c79, 2])
        .long(0x2000)
        .words(&[0x6708, 0x13fc, 0x8a])
        .long(SLAVE + 5)
        .move_long(0x0002_0000, CDIC + 0x3c02)
        .move_word(command::SEEK.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom();
    let disc = disc(9, 3, 0);
    let boot = |id| player(id, rom.clone(), set(&[&disc]));
    let mut source = boot(1);
    run_to(&mut source, 3 * SECTOR);
    let reset = source.machine().board().wires.reset;
    assert_eq!(reset.edge_id, 1);
    assert!((1..SECTOR).contains(&reset.since));
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let edge = reset.since + FIRST * SECTOR;
    run_to(&mut source, edge);
    assert_eq!(data_buffer(&source), DBUF_READING);
    let file = save_file(&source);
    let mut in_seek = boot(2);
    in_seek.load(&mut slot).unwrap();
    let mut on_edge = boot(3);
    assert!(load_file(&mut on_edge, &file));
    for machine in [&mut source, &mut in_seek, &mut on_edge] {
        run_to(machine, edge + 1);
        assert_eq!(data_buffer(machine), DBUF_READING | DBUF_BUFFER);
        assert_eq!(machine.machine().board().wires.ipl.since, edge);
        run_to(machine, edge + SECTOR + 1);
        assert_eq!(words(machine, DATA_BUFFER_0, 2), [2, 0x0102]);
    }
    let expected = hash(&mut source);
    assert_eq!(hash(&mut in_seek), expected);
    assert_eq!(hash(&mut on_edge), expected);
}

#[test]
fn a_data_read_brings_the_sectors_of_the_disc() {
    let disc = disc(0x5a, 4, 0);
    let mut player = player(1, reads(command::READ_MODE_2, PROGRAM), set(&[&disc]));
    // The sector comes on the tick of its period and not before.
    run_to(&mut player, FIRST * SECTOR);
    assert_eq!(data_buffer(&player), DBUF_READING);
    assert_eq!(words(&player, DATA_BUFFER_1, 4), [0; 4]);
    for (sector, buffer) in [(0, DATA_BUFFER_1), (1, DATA_BUFFER_0)] {
        run_to(&mut player, (FIRST + u64::from(sector)) * SECTOR + 1);
        let frame = PROGRAM + sector;
        let expected = big_endian(&data_sector(frame, 0x5a)[12..]);
        assert_eq!(words(&player, buffer, 1_170), expected);
        let q: Vec<_> = position(1, frame).0.map(u16::from).into();
        assert_eq!(words(&player, buffer + Q, 12), q);
    }
}

#[test]
fn a_channel_write_on_the_sector_edge_applies_to_the_following_sector() {
    // CDIC quirk 5 (single source) and the board's device-before-bus order.
    let disc = disc(0x5a, 2, 0);
    for lead in [0, CLOCK] {
        let mut board = settled(HZ50);
        board.load_discs(set(&[&disc]));
        let setup = [
            write(CDIC + 0x3c06, 0x0100),
            write(CDIC + 0x3c02, 0x0002),
            write(CDIC + 0x3c00, command::READ_MODE_2.into()),
            write(CDIC + 0x3c0a, 0),
            write(CDIC + 0x3ffe, 0xc000),
        ];
        let edge = FIRST * SECTOR;
        let from = edge - lead - 4 * CLOCK;
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        let select = [write_byte(CDIC + 0x3c0b, 1)];
        let after = edge + CLOCK;
        let done = script(&mut board, from, after, &select, &mut Seen::default());
        assert_eq!(done[0].end, edge - lead);
        assert_eq!(board.cdic.interrupt(), lead != 0);
        let next = edge + SECTOR;
        script(&mut board, after, next + 1, &[], &mut Seen::default());
        assert!(board.cdic.interrupt());
        // The first accepted sector takes buffer 1. Its frame byte says
        // whether it was the first or the second frame of the read.
        let first = if lead == 0 { 0x0102 } else { 0x0002 };
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), first);
        let other = if lead == 0 { 0 } else { 0x0102 };
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_0 + 2), other);
    }
}

#[test]
fn a_saved_update_keeps_the_mode_two_read_and_plays_from_the_data_buffer() {
    // CDIC quirk 6 (single source). The program changes CMD after the
    // read starts, before the first sector. Save just before delivery.
    let disc = changed(&disc(0, 1, 0), |sector| {
        sector.raw[16..24].copy_from_slice(&[1, 0, 0x64, 1, 1, 0, 0x64, 1]);
        sector.raw[24..].fill(0);
        sector.raw[24..40].fill(0x0c);
        sector.raw[40..152].fill(0x21);
        mode2::seal_form2(&mut sector.raw);
    });
    let rom = Asm::default()
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(0x0002_0000, CDIC + 0x3c02)
        .move_word(command::READ_MODE_2.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .move_word(command::UPDATE.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom();
    let boot = |id| player(id, rom.clone(), set(&[&disc]));
    let mut source = boot(1);
    let edge = FIRST * SECTOR;
    run_to(&mut source, edge);
    let mut restored = boot(2);
    assert!(load_file(&mut restored, &save_file(&source)));
    for machine in [&mut source, &mut restored] {
        run_to(machine, edge + 1);
        let board = machine.machine().board();
        assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 10), 0x6401);
        assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + Q), 0x41);
        assert_eq!((board.wires.ipl.level, board.wires.ipl.since), (4, edge));
        assert_eq!(board.sound.state.frames, 2016);
        assert_eq!(&board.sound.samples.bytes()[..4], &[1, 0, 2, 0]);
    }
    assert_eq!(hash(&mut restored), hash(&mut source));
}

#[test]
fn a_sector_handler_starts_dma_and_the_completion_handler_survives_restore() {
    // CDIC quirks 12 and 13 (single source), machine note 2. A stopped
    // SCC68070 takes IN4, copies a Form 1 payload and takes DMA level 3.
    let sector_handler = 0x0040_0100;
    let dma_handler = 0x0040_0180;
    let mut program = Asm::default()
        .move_long(sector_handler, 4 * 0x81)
        .move_long(dma_handler, 4 * 59)
        .move_word(0x81, CDIC + 0x3ffc)
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(0x0002_0000, CDIC + 0x3c02)
        .move_word(command::READ_MODE_2.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2000]) // STOP with all levels enabled
        .spin();
    while program.here() < sector_handler {
        program = program.words(&[0x4e71]);
    }
    program = program
        .words(&[0x33f9]) // MOVE.W XBUF to memory, releasing IN4
        .long(CDIC + 0x3ff6)
        .long(0x2000)
        .move_word(0x0090, 0x8000_4004) // burst, device to memory, word
        .move_word(1024, 0x8000_400a)
        .move_long(0x4000, 0x8000_400c)
        .move_word(0x008b, 0x8000_4006) // start, interrupt at level 3
        .move_word(DATA_BUFFER_1 + 12, CDIC + 0x3ff8)
        .words(&[0x4e73]); // RTE
    while program.here() < dma_handler {
        program = program.words(&[0x4e71]);
    }
    let rom = program
        .words(&[0x33f9]) // MOVE.W CSR and CER to memory before clearing
        .long(0x8000_4000)
        .long(0x2002)
        .move_word(0x8000, 0x8000_4000)
        .words(&[0x4e73])
        .rom();
    let media = changed(&disc(0, 1, 0), |sector| {
        for (index, byte) in sector.raw[24..2072].iter_mut().enumerate() {
            *byte = u8::try_from(index % 251 + 1).unwrap();
        }
        mode2::seal_form1(&mut sector.raw);
    });
    let boot = |id| player(id, rom.clone(), set(&[&media]));
    let mut source = boot(1);
    let arrival = FIRST * SECTOR;
    run_to(&mut source, arrival + 1);
    assert_eq!(source.machine().board().wires.ipl.level, 4);
    run_to(&mut source, arrival + 1000 * CLOCK);
    let board = source.machine().board();
    assert!(board.wires.dma_cycle.is_some());
    assert!((1..1024).contains(&board.chip.dma[0].transfer_count()));
    assert_eq!(board.wires.ipl.level, 0);
    assert_eq!(board.peek_dram(0x2000), Some(0x8000));
    assert_eq!(board.peek_dram(0x2002), Some(0));
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut from_slot = boot(2);
    from_slot.load(&mut slot).unwrap();
    let mut from_file = boot(3);
    assert!(load_file(&mut from_file, &save_file(&source)));
    for machine in [&mut source, &mut from_slot, &mut from_file] {
        run_to(machine, arrival + 12 * LINE);
        let board = machine.machine().board();
        assert_eq!(board.peek_dram(0x2002), Some(0x8000));
        assert_eq!(board.wires.ipl.level, 0);
        assert_eq!(board.wires.dma_request, None);
        assert_eq!(board.chip.dma[0].memory_address(), 0x4800);
        assert_eq!(board.chip.dma[0].transfer_count(), 0);
        assert_eq!(
            &board.dram(Channel::One)[0x4000..0x4800],
            &media.sectors()[150].raw[24..2072]
        );
    }
    let expected = hash(&mut source);
    assert_eq!(hash(&mut from_slot), expected);
    assert_eq!(hash(&mut from_file), expected);
}

#[test]
fn cdda_publishes_q_and_stereo_together_at_75_hz_until_board_reset() {
    // Track 2 begins at 00:02:74. P and R–W are present but Q is absent.
    let media = changed(&disc(0, 74, 4), |sector| sector.subcode.fill(0x89))
        .with_controls(Box::new([4, 3]))
        .unwrap();
    let mut board = settled(HZ50);
    board.load_discs(set(&[&media]));
    let setup = [
        write(CDIC + 0x3ffc, 0x81),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x7400),
        write(CDIC + 0x3c00, command::PLAY_CDDA.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let first = FIRST * SECTOR;
    let mut seen = Seen::default();
    script(&mut board, LINE, first, &setup, &mut seen);
    assert_eq!(board.cdic.peek(0x3ff6), 0);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + Q), 0);
    assert_eq!(board.sound.state.frames, 0);
    let check = |board: &Board, bank, relative, second, frame| {
        let q = SubQ::sealed([0x31, 2, 1, 0, 0, relative, 0, 0, second, frame]);
        for (n, byte) in (0..).zip(q.0) {
            assert_eq!(board.cdic.memory_word(bank + Q + 2 * n), u16::from(byte));
        }
        assert_eq!(board.cdic.memory_word(bank), 9);
        assert_eq!(board.cdic.peek(0x3ff4), 0);
        assert_eq!(board.cdic.peek(0x3ff6), 0x8000);
        assert_eq!(board.wires.ipl.level, 4);
        assert!(board.sound.state.emphasis);
        assert_eq!(board.sound.state.frames, 588);
    };
    let second = first + SECTOR;
    let ack = script(&mut board, first, second, &[iack(4)], &mut seen);
    assert_eq!(ack[0].data, 0x81);
    check(&board, DATA_BUFFER_1, 0, 2, 0x74);
    assert_eq!(board.cdic.peek(0x3ffe), 0x4001);
    assert_eq!(board.sound.state.played, 588);
    // Acknowledge alone leaves the line high through the bank switch.
    let middle = second + SECTOR / 2;
    script(&mut board, second, middle, &[], &mut seen);
    check(&board, DATA_BUFFER_0, 1, 3, 0);
    check(&board, DATA_BUFFER_1, 0, 2, 0x74);
    assert_eq!(board.cdic.peek(0x3ffe), 0x4000);
    assert_eq!(board.wires.ipl.since, first);
    assert_eq!(board.sound.state.played, 294);
    let third = second + SECTOR;
    let clear = [read(CDIC + 0x3ff6)];
    let done = script(&mut board, middle, third, &clear, &mut seen);
    assert_eq!(done[0].data, 0x8000);
    assert_eq!(board.wires.ipl.level, 0);
    let reset = third + CdiTimebase::AUDIO_SAMPLE;
    script(&mut board, third, reset, &[], &mut seen);
    check(&board, DATA_BUFFER_1, 2, 3, 1);
    assert_eq!(board.wires.ipl.since, third);
    assert_eq!(board.sound.state.played, 1);
    board.reset(reset);
    assert_eq!(board.sound.state.frames, 0);
    assert!(!board.sound.state.disc);
    assert!(!board.sound.state.emphasis);
    assert_eq!(board.wires.ipl.level, 0);
    script(&mut board, reset, reset + 2 * SECTOR, &[], &mut seen);
    assert_eq!(board.cdic.next_request(), None);
    assert_eq!(board.cdic.peek(0x3ffe), 0);
    assert_eq!(board.cdic.peek(0x3ff6), 0);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + Q + 18), 1);
    assert_eq!(seen.sound.last(), Some(&[0; 2]));
}

#[test]
fn missing_q_follows_the_pause_and_later_indices_but_supplied_q_survives() {
    use top_disc::{CdIndex, CdLayout, CdRawStatus, CdSession, CdTrackExtent};

    let end = 226;
    let track = CdTrackExtent {
        start: 0,
        stored_start: PROGRAM,
        index_one: PROGRAM,
        program_end: end,
        raw_program_end: PROGRAM,
        end,
        indices: [(1, PROGRAM), (12, 160)]
            .map(|(number, absolute)| CdIndex { number, absolute })
            .into(),
        stored_pregap: CdRawStatus::Unavailable,
        virtual_pregap: CdRawStatus::Synthesized,
    };
    let session = CdSession {
        first_track: 1,
        last_track: 1,
        start: 0,
        lead_out: end,
    };
    let layout = CdLayout::new(Box::new([session]), Box::new([track])).unwrap();
    let tracks = [CdTrack {
        start: 0,
        index_one: PROGRAM,
        data: false,
    }];
    let blank = CdSector {
        raw: [0; 2352],
        subcode: [0; SYMBOLS],
    };
    let mut sectors = vec![blank; usize::try_from(end).unwrap()];
    let mut supplied = SubQ::sealed([0x02, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    supplied.0[11] ^= 1;
    supplied.pack(&mut sectors[161].subcode);
    let disc = CdMedia::with_layout(tracks.into(), Arc::new(layout))
        .unwrap()
        .with_sectors(sectors.into())
        .unwrap();
    let drive = Drive::new(set(&[&disc]));
    let q = |frame| {
        let request = SectorRequest {
            kind: ReadKind::Cdda,
            frame,
        };
        *drive
            .read(request)
            .unwrap()
            .into_sector()
            .unwrap()
            .sector()
            .q
    };
    for (frame, index, relative, absolute) in [
        (0, 0, [0, 2, 0], [0, 0, 0]),
        (149, 0, [0, 0, 1], [0, 1, 0x74]),
        (150, 1, [0, 0, 0], [0, 2, 0]),
        (160, 0x12, [0, 0, 0x10], [0, 2, 0x10]),
        (224, 0x12, [0, 0, 0x74], [0, 2, 0x74]),
        (225, 0x12, [0, 1, 0], [0, 3, 0]),
    ] {
        let [m, s, f] = relative;
        let [am, sec, af] = absolute;
        assert_eq!(
            q(frame),
            SubQ::sealed([1, 1, index, m, s, f, 0, am, sec, af]).0
        );
    }
    assert_eq!(q(161), supplied.0);
}

#[test]
fn an_audio_frame_reaches_the_chip_as_words() {
    let disc = disc(0, 2, 4);
    let mut player = player(1, reads(command::PLAY_CDDA, PROGRAM + 2), set(&[&disc]));
    run_to(&mut player, FIRST * SECTOR + 1);
    assert_eq!(words(&player, DATA_BUFFER_1, 1_170), [0x1234; 1_170]);
    let q: Vec<_> = position(2, PROGRAM + 2).0.map(u16::from).into();
    assert_eq!(words(&player, DATA_BUFFER_1 + Q, 12), q);
}

#[test]
fn no_sector_comes_from_outside_the_disc() {
    let disc = disc(0, 4, 0);
    let last = PROGRAM + 3;
    let mut inside = player(1, reads(command::READ_MODE_1, last), set(&[&disc]));
    run_to(&mut inside, (FIRST + 3) * SECTOR);
    // One sector in buffer 1; hitting lead-out aborts cleanly, clearing
    // DBUF_READING while keeping DBUF_BUFFER, buffer 1 data and XBUF intact.
    assert_eq!(data_buffer(&inside), DBUF_BUFFER);
    assert_eq!(inside.machine().board().cdic.peek(0x3ff6), FLAG);
    assert_eq!(inside.machine().board().cdic.next_request(), None);
    assert_eq!(words(&inside, DATA_BUFFER_0, 4), [0; 4]);

    for (discs, code, from) in [
        (set(&[]), command::READ_MODE_1, PROGRAM),
        (set(&[]), command::READ_CONTENTS, 0),
        (set(&[&disc]), command::READ_MODE_1, last + 1),
    ] {
        let mut outside = player(2, reads(code, from), discs);
        run_to(&mut outside, (FIRST + 1) * SECTOR);
        assert_eq!(data_buffer(&outside), 0);
        assert_eq!(outside.machine().board().cdic.peek(0x3ff6), 0);
        assert_eq!(outside.machine().board().cdic.next_request(), None);
    }

    let mut drive = Drive::new(set(&[&disc]));
    for open in [false, true] {
        drive.tray.open = open;
        for (kind, frame) in [(ReadKind::Contents, 0), (ReadKind::Mode1, last)] {
            let read = drive.read(SectorRequest { kind, frame }).unwrap();
            assert_eq!(matches!(read, DriveRead::NoDisc), open);
        }
    }

    // A disc with a timeline but no backing sectors returns Unreadable
    // (not a host MediaFault) even when frame < lead_out.
    let sparse = listing(&[(true, [0, 2, 0])], [5, 0, 0]);
    let sparse_drive = Drive::new(set(&[&sparse]));
    let read = sparse_drive
        .read(SectorRequest {
            kind: ReadKind::Mode2,
            frame: PROGRAM,
        })
        .unwrap();
    assert!(matches!(read, DriveRead::Unreadable));
}

#[test]
fn the_other_subcode_channels_reach_the_chip_when_the_disc_has_them() {
    let disc = changed(&disc(0, 2, 4), |sector| {
        sector.subcode.iter_mut().for_each(|symbol| *symbol |= 9);
    });
    let mut player = player(1, reads(command::PLAY_CDDA, PROGRAM + 2), set(&[&disc]));
    run_to(&mut player, FIRST * SECTOR + 1);
    assert_eq!(words(&player, DATA_BUFFER_1, 96), [9; 96]);
    assert_eq!(words(&player, DATA_BUFFER_1 + 192, 100), [0x1234; 100]);
}

/// Sound that goes straight to the decoder leaves its predictors where a
/// chip that is driven by hand has them.
#[test]
fn direct_sound_moves_the_decoder() {
    let disc = changed(&disc(0x5a, 2, 0), |sector| {
        sector.raw[16..24].copy_from_slice(&[1, 0, 0x24, 0, 1, 0, 0x24, 0]);
    });
    let rom = reads(command::READ_MODE_2, PROGRAM);
    let mut player = player(1, rom, set(&[&disc]));
    run_to(&mut player, FIRST * SECTOR + 1);

    let state = |chip: &Cdic| {
        let mut state = top_cdic::State::RESET;
        chip.save_scalars(&mut state);
        state
    };
    let mut chip = Cdic::new();
    for (offset, value) in [
        (0x3c06, 0x0100),
        (0x3c02, 0x0002),
        (0x3c04, 0),
        (0x3c00, command::READ_MODE_2.into()),
        (0x3ffe, 0xc000),
    ] {
        assert_eq!(chip.write(offset, value, 0xffff), None);
    }
    for _ in 0..top_cdic::SEEK_PERIODS {
        assert!(chip.tick().request.is_none());
    }
    assert!(chip.tick().request.is_some());
    let sector = disc.sector(PROGRAM).unwrap();
    let Playback::Adpcm(audio) = chip.deliver(Sector {
        raw: &sector.raw,
        q: &position(1, PROGRAM).0,
        packs: None,
    }) else {
        panic!("the sector is not sound");
    };
    let machine = player.machine().board().disc_interface();
    assert!(state(machine) != state(&chip), "the decoder did not move");
    chip.decode(audio, &mut [[0; 2]; top_cdic::MAX_FRAMES]);
    assert!(state(machine) == state(&chip), "the decoders differ");
}

// Table of contents

/// Tracks that start at these positions, and the start of the lead-out.
fn listing(tracks: &[(bool, [u32; 3])], lead_out: [u32; 3]) -> CdMedia {
    let frame = |[m, s, f]: [u32; 3]| (m * 60 + s) * 75 + f;
    let tracks = tracks.iter().enumerate().map(|(n, &(data, at))| CdTrack {
        start: if n == 0 { 0 } else { frame(at) },
        index_one: frame(at),
        data,
    });
    CdMedia::new(tracks.collect(), frame(lead_out)).unwrap()
}

/// Control field, point and value of every entry, each seen three times.
fn entries(disc: &CdMedia, count: u32) -> Vec<(u8, u8, [u8; 3])> {
    let entry = |frame| {
        let q = contents(disc, frame);
        assert!(q.is_valid());
        let [head, track, point, m, s, f, zero, value @ ..] = q.content();
        assert_eq!((head & 15, track, zero), (1, 0, 0));
        assert_eq!([m, s, f], msf(frame));
        (head >> 4, point, value)
    };
    let all: Vec<_> = (0..count).map(|n| entry(3 * n)).collect();
    for frame in 0..6 * count {
        assert_eq!(entry(frame), all[(frame / 3 % count) as usize]);
    }
    all
}

/// The two examples of the specification, figures II.2 and II.4.
#[test]
fn the_contents_are_those_of_the_specification() {
    let four = listing(
        &[
            (true, [0, 2, 0]),
            (true, [10, 0, 0]),
            (true, [20, 0, 0]),
            (true, [30, 0, 0]),
        ],
        [52, 48, 41],
    );
    let expected = [
        (4, 0xa0, [0x05, 0x10, 0]),
        (4, 0xa1, [0x05, 0, 0]),
        (4, 0xa2, [0x52, 0x48, 0x41]),
    ];
    assert_eq!(entries(&four, 3), expected);

    let tracks = [
        (true, [0, 2, 0]),
        (false, [10, 15, 12]),
        (false, [16, 28, 63]),
    ];
    let mixed = listing(&tracks, [52, 48, 41]);
    let expected = [
        (0, 0x02, [0x10, 0x15, 0x12]),
        (0, 0x03, [0x16, 0x28, 0x63]),
        (4, 0xa0, [0x02, 0x10, 0]),
        (0, 0xa1, [0x03, 0, 0]),
        (0, 0xa2, [0x52, 0x48, 0x41]),
    ];
    assert_eq!(entries(&mixed, 5), expected);
}

#[test]
fn a_disc_of_another_type_lists_every_track() {
    let audio = [(false, [0, 2, 0]), (false, [3, 0, 0])];
    let expected = [
        (0, 0x01, [0, 0x02, 0]),
        (0, 0x02, [0x03, 0, 0]),
        (0, 0xa0, [0x01, 0, 0]),
        (0, 0xa1, [0x02, 0, 0]),
        (0, 0xa2, [0x05, 0, 0]),
    ];
    assert_eq!(entries(&listing(&audio, [5, 0, 0]), 5), expected);

    let bridge = listing(&[(true, [0, 2, 0])], [5, 0, 0]).with_lead_in(LeadIn {
        disc_type: Some(DiscType::Xa),
        wobble: None,
    });
    let expected = [
        (4, 0x01, [0, 0x02, 0]),
        (4, 0xa0, [0x01, 0x20, 0]),
        (4, 0xa1, [0x01, 0, 0]),
        (4, 0xa2, [0x05, 0, 0]),
    ];
    assert_eq!(entries(&bridge, 4), expected);
}

#[test]
fn a_read_of_the_contents_brings_an_entry_a_sector() {
    let disc = disc(0, 2, 2);
    let mut player = player(1, reads(command::READ_CONTENTS, 0), set(&[&disc]));
    for (frame, buffer) in [(0, DATA_BUFFER_1), (1, DATA_BUFFER_0)] {
        run_to(&mut player, (FIRST + u64::from(frame)) * SECTOR + 1);
        let q: Vec<_> = contents(&disc, frame).0.map(u16::from).into();
        assert_eq!(words(&player, buffer + Q, 12), q);
        assert_eq!(words(&player, buffer, 1_170), [0; 1_170]);
    }
}

// The SLAVE

#[test]
fn the_slave_reports_the_kind_of_disc() {
    let audio = listing(&[(false, [0, 2, 0])], [5, 0, 0]);
    let data = listing(&[(true, [0, 2, 0])], [5, 0, 0]);
    let asked = 3 * CdiTimebase::TICKS_PER_SECOND / 10;
    for (discs, kind, value) in [
        (set(&[]), Disc::None, 0),
        (set(&[&audio]), Disc::AudioOnly, 1),
        (set(&[&data]), Disc::WithData, 2),
    ] {
        let mut board = settled(HZ50);
        board.load_discs(discs);
        assert_eq!(board.drive.status(), kind);
        let ask = [0xb0, 0, 0, 0].map(|byte| write_byte(SLAVE + 7, byte));
        script(&mut board, LINE, asked, &ask, &mut Seen::default());
        let answer = [read_byte(SLAVE + 7); 4];
        let end = asked + 200 * CLOCK;
        let done = script(&mut board, asked, end, &answer, &mut Seen::default());
        let answer: Vec<_> = done.iter().map(|done| done.data).collect();
        assert_eq!(answer, [0xb0, 0, value, 0x15]);
    }
    let mut open = Drive::new(set(&[&data]));
    open.tray.open = true;
    assert_eq!(open.status(), Disc::None);
}

// A host that fails

/// A disc of the host whose second program sector cannot be read for a while.
struct Flaky {
    disc: CdMedia,
    broken: AtomicBool,
}

impl FrameSource for Flaky {
    fn identity(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn media_digest(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if frame == PROGRAM + 1 && self.broken.load(Ordering::Relaxed) {
            return Err(MediaFault {
                frame,
                container: String::new(),
                path: String::new(),
                code: 5,
                reason: String::from("test"),
            });
        }
        self.disc.read_normalized(frame, out)
    }
}

#[test]
fn a_failed_read_stops_the_kernel_before_its_tick_and_can_be_tried_again() {
    let good = disc(3, 6, 0);
    let source = Arc::new(Flaky {
        disc: good.clone(),
        broken: AtomicBool::new(true),
    });
    let bad = CdMedia::new(good.tracks().into(), good.lead_out())
        .and_then(|disc| disc.with_frame_source(source.clone()))
        .unwrap();
    let rom = || reads(command::READ_MODE_2, PROGRAM);
    let edge = (FIRST + 1) * SECTOR;
    let end = (FIRST + 3) * SECTOR;

    let mut whole = player(1, rom(), set(&[&good]));
    run_to(&mut whole, edge);
    let before = hash(&mut whole);
    run_to(&mut whole, end);
    let after = hash(&mut whole);
    assert_ne!(before, after);
    let mut expected = Seen::default();
    let mut watched = player(4, rom(), set(&[&good]));
    let mut slot = watched.slot();
    let outcome = watched.run_cdi_with_output(&mut Play, Time::cdi(end), &mut slot, &mut expected);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
    let mut seen = Seen::default();

    let mut plain = player(2, rom(), set(&[&bad]));
    let mut shown = player(3, rom(), set(&[&bad]));
    source.broken.store(true, Ordering::Relaxed);
    for _ in 0..2 {
        for (output, player) in [(false, &mut plain), (true, &mut shown)] {
            // The second time, the run starts at the tick that fails.
            let mut recovery = player.slot();
            let target = Time::cdi(end);
            let outcome = if output {
                player.run_cdi_with_output(&mut Play, target, &mut recovery, &mut seen)
            } else {
                player.run_until(&mut Play, target, &mut recovery)
            };
            let RunOutcome::MediaFault { cut, fault } = outcome else {
                panic!("the run did not stop: {outcome:?}");
            };
            assert_eq!((cut, fault.frame), (Time::cdi(edge), PROGRAM + 1));
            assert_eq!(player.cut(), cut);
            assert_eq!(hash(player), before, "with output: {output}");
        }
    }
    source.broken.store(false, Ordering::Relaxed);
    run_to(&mut plain, end);
    let mut recovery = shown.slot();
    let outcome = shown.run_cdi_with_output(&mut Play, Time::cdi(end), &mut recovery, &mut seen);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
    for player in [&mut plain, &mut shown] {
        assert_eq!(hash(player), after);
    }
    // Every line once, in order, although the run stopped twice.
    let same = !seen.lines.is_empty() && seen.lines == expected.lines;
    assert!(same, "the stops show in the picture");
}

#[test]
fn only_a_machine_with_a_disc_can_stop() {
    let disc = disc(0, 2, 0);
    for (discs, stops) in [(set(&[]), false), (set(&[&disc]), true)] {
        let player = player(1, reads(command::STOP, 0), discs);
        assert_eq!(
            <Cdi as top_core::Composition>::device_can_stop(player.machine()),
            stops
        );
    }
}

// States

#[test]
fn a_state_goes_on_in_the_middle_of_a_read() {
    let disc = disc(9, 8, 0);
    let rom = || reads(command::READ_MODE_2, PROGRAM);
    let end = (FIRST + 3) * SECTOR;
    let mut whole = player(1, rom(), set(&[&disc]));
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut source = player(2, rom(), set(&[&disc]));
    // In the seek, on the tick of a sector, just after it, and between two.
    for (turn, cut) in (3..).zip([
        3 * SECTOR + 5,
        FIRST * SECTOR,
        FIRST * SECTOR + 1,
        (FIRST + 1) * SECTOR + SECTOR / 2,
    ]) {
        run_to(&mut source, cut);
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let file = save_file(&source);
        for from_file in [false, true] {
            let mut other = player(2 * turn + u64::from(from_file), rom(), set(&[&disc]));
            if from_file {
                assert!(load_file(&mut other, &file));
            } else {
                other.load(&mut slot).unwrap();
            }
            run_to(&mut other, end);
            assert_eq!(hash(&mut other), expected);
        }
    }
}

/// The set of discs is part of the launch, whichever disc is in the drive.
#[test]
fn a_state_goes_with_the_whole_set() {
    let (a, b) = (disc(1, 2, 0), disc(2, 2, 0));
    let sets: [&[&CdMedia]; 5] = [&[], &[&a], &[&b], &[&a, &b], &[&b, &a]];
    let rom = || reads(command::STOP, 0);
    for (n, from) in sets.iter().enumerate() {
        let mut source = player(1, rom(), set(from));
        run_to(&mut source, CLOCK);
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let file = save_file(&source);
        for (m, into) in sets.iter().enumerate() {
            let mut other = player(2, rom(), set(into));
            assert_eq!(other.load(&mut slot).is_ok(), n == m, "{n} into {m}");
            let mut other = player(3, rom(), set(into));
            assert_eq!(load_file(&mut other, &file), n == m, "{n} into {m}");
        }
    }
}

#[test]
fn a_tray_holds_only_a_disc_of_the_set() {
    let disc = disc(1, 2, 0);
    let player = player(1, reads(command::STOP, 0), set(&[&disc, &disc]));
    let machine = player.machine();
    let check = |disc| {
        let mut scalars = machine.scalars();
        scalars.board.drive.disc = disc;
        Machine::validate(&scalars, &machine.params).is_ok()
    };
    assert_eq!(machine.scalars().board.drive.disc, Some(0));
    assert!(check(None) && check(Some(1)));
    assert!(!check(Some(2)));
}

#[test]
fn a_disc_that_no_state_can_name_is_refused() {
    let named = disc(1, 2, 0);
    let nameless = listing(&[(true, [0, 2, 0])], [5, 0, 0]);
    let launch = Launch {
        discs: set(&[&named, &nameless]),
        ..launch(HZ50, &reads(command::STOP, 0).into())
    };
    assert!(matches!(Machine::new(launch), Err(LaunchError::Disc(1))));
}

#[test]
fn lid_open_aborts_the_active_read_and_a_fresh_command_reads_the_new_disc() {
    let discs = [disc(1, 12, 0), disc(2, 12, 0)];
    let rom = reads(command::READ_MODE_2, PROGRAM);
    let mut player = player(1, rom, set(&[&discs[0], &discs[1]]));
    let to = |sector| (FIRST + sector) * SECTOR + 1;
    let sector = |frame, fill| big_endian(&data_sector(frame, fill)[12..]);
    let tray = |open, disc| Tray { open, disc };
    run_to(&mut player, to(0));
    assert_eq!(words(&player, DATA_BUFFER_1, 1_170), sector(PROGRAM, 1));
    assert_eq!(data_buffer(&player), DBUF_READING | DBUF_BUFFER);

    let before = hash(&mut player);
    assert!(player.cdi_set_tray(tray(false, Some(2))).is_err());
    assert_eq!(hash(&mut player), before);

    // Opening the tray immediately aborts the active read without disturbing
    // the already-delivered buffer or XBUF flag.
    player.cdi_set_tray(tray(true, Some(0))).unwrap();
    assert_eq!(data_buffer(&player), DBUF_BUFFER);
    assert_eq!(player.machine().board().cdic.peek(0x3ff6), FLAG);
    assert_eq!(player.machine().board().cdic.next_request(), None);
    assert_eq!(player.machine().board().drive.status(), Disc::None);
    run_to(&mut player, to(3));
    assert_eq!(words(&player, DATA_BUFFER_0, 1_170), [0; 1_170]);

    // Closing the tray with disc 1 keeps the aborted read stopped (never
    // silently injects disc 1 into disc 0's read) and saves/restores the tray.
    let closed = tray(false, Some(1));
    player.cdi_set_tray(closed).unwrap();
    assert_eq!(player.machine().board().drive.status(), Disc::WithData);
    let saved = save_file(&player);
    run_to(&mut player, to(5));
    assert_eq!(words(&player, DATA_BUFFER_0, 1_170), [0; 1_170]);

    let after = hash(&mut player);
    player.cdi_set_tray(tray(true, None)).unwrap();
    assert!(load_file(&mut player, &saved));
    assert_eq!(player.machine().board().tray(), closed);
    run_to(&mut player, to(5));
    assert_eq!(hash(&mut player), after);

    // On the board directly, opening the tray mid-SEEK aborts immediately and
    // closing with disc 1 followed by a fresh command reads disc 1 cleanly.
    let mut board = settled(HZ50);
    board.load_discs(set(&[&discs[0], &discs[1]]));
    let start_seek = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c00, command::SEEK.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    script(
        &mut board,
        LINE,
        3 * SECTOR,
        &start_seek,
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING);
    board.set_tray(tray(true, Some(0)));
    assert_eq!(board.cdic.peek(0x3ffe), 0);
    assert_eq!(board.cdic.peek(0x3ff6), 0);
    assert_eq!(board.drive.status(), Disc::None);
    script(
        &mut board,
        3 * SECTOR,
        9 * SECTOR,
        &[],
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ff6), 0);

    board.set_tray(tray(false, Some(1)));
    assert_eq!(board.drive.status(), Disc::WithData);
    let read_disc_two = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0100),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    script(
        &mut board,
        9 * SECTOR,
        (9 + FIRST) * SECTOR + 1,
        &read_disc_two,
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
    let got: Vec<u16> = (0..1_170)
        .map(|n| board.cdic.memory_word(DATA_BUFFER_1 + 2 * n))
        .collect();
    assert_eq!(got, sector(PROGRAM + 1, 2));
}

#[test]
fn cdi_ready_data_typed_pause_is_unscrambled_only_for_data_commands() {
    // At the last frame before INDEX 01 the source reports data, as in
    // a CHD with a stored Mode 2 pregap. The TOC lists only audio.
    let frame = PROGRAM - 1;
    let source = changed(&disc(0x5a, 1, 0), |sector| mode2::scramble(&mut sector.raw));
    let stored = source.sector(frame).unwrap().raw;
    let audio = CdTrack {
        start: 0,
        index_one: PROGRAM,
        data: false,
    };
    let media = CdMedia::try_new([audio].into(), source.lead_out())
        .unwrap()
        .with_frame_source(Arc::new(source))
        .unwrap();
    let drive = Drive::new(set(&[&media]));
    let read = |kind| {
        let loaded = drive
            .read(SectorRequest { kind, frame })
            .unwrap()
            .into_sector()
            .unwrap();
        *loaded.sector().raw
    };
    assert_eq!(read(ReadKind::Mode2), data_sector(frame, 0x5a));
    assert_eq!(read(ReadKind::Cdda), stored);
}

#[test]
fn a_data_command_finds_the_sectors_in_the_pause_of_an_audio_track() {
    // Of four frames, three are as rippers leave them: plain, scrambled, and
    // scrambled with the bytes of each word exchanged. The last one is of
    // samples. Every other plain one has its bytes exchanged. The sectors in
    // the second half of the pause have the address of another place, so
    // they are not taken for data.
    const FOREIGN: u32 = PROGRAM / 2;
    let sectors: Box<[_]> = (0..=PROGRAM)
        .map(|frame| {
            let mut raw = data_sector(if frame < FOREIGN { frame } else { frame + 500 }, 0x5a);
            if frame % 4 != 0 {
                mode2::scramble(&mut raw);
            }
            if frame % 4 == 2 || frame % 8 == 4 {
                raw.chunks_exact_mut(2).for_each(<[u8]>::reverse);
            }
            if frame % 4 == 3 {
                raw = core::array::from_fn(|n| if n % 2 == 0 { 0x34 } else { 0x12 });
            }
            CdSector {
                raw,
                subcode: [0; SYMBOLS],
            }
        })
        .collect();
    let track = CdTrack {
        start: 0,
        index_one: PROGRAM,
        data: false,
    };
    let disc = pressed(&[track], sectors.clone());
    let drive = Drive::new(set(&[&disc]));
    assert_eq!(drive.status(), Disc::AudioOnly);
    let read = |kind, frame| {
        let loaded = drive
            .read(SectorRequest { kind, frame })
            .unwrap()
            .into_sector()
            .unwrap();
        *loaded.sector().raw
    };
    let samples = |frame: u32| {
        let mut raw = sectors[frame as usize].raw;
        raw.chunks_exact_mut(2).for_each(<[u8]>::reverse);
        raw
    };
    for frame in 0..=PROGRAM {
        assert!(read(ReadKind::Cdda, frame) == samples(frame), "{frame}");
        let expected = if frame % 4 == 3 || frame >= FOREIGN {
            samples(frame)
        } else {
            data_sector(frame, 0x5a)
        };
        for kind in [ReadKind::Mode1, ReadKind::Mode2] {
            assert!(read(kind, frame) == expected, "{frame}");
        }
    }
}

// Error paths (E13)

#[test]
fn form_one_ecc_repairs_correctable_damage_and_aborts_uncorrectable_or_sync_loss() {
    // 6-sector data track:
    //   +0: intact Form 1
    //   +1: single-byte error in Form 1 payload (ECC repairable)
    //   +2: uncorrectable Form 1 damage
    //   +3: intact Form 1 (recovery target after ECC failure)
    //   +4: data-track sync loss
    //   +5: intact Form 1 (recovery target after sync loss)
    let clean = disc(0x5a, 6, 0);
    let mut sectors: Vec<_> = clean.sectors().into();
    // Single-byte scratch in payload of frame PROGRAM + 1.
    sectors[(PROGRAM + 1) as usize].raw[100] ^= 0xff;
    // Uncorrectable burst error across payload & ECC of frame PROGRAM + 2.
    for byte in &mut sectors[(PROGRAM + 2) as usize].raw[24..260] {
        *byte ^= 0xaa;
    }
    // Corrupt the 12-byte sync pattern on frame PROGRAM + 4.
    sectors[(PROGRAM + 4) as usize].raw[0] = 0xff;
    let damaged = pressed(clean.tracks(), sectors.into());

    let mut board = settled(HZ50);
    board.load_discs(set(&[&damaged]));
    let start = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0000),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    // Frame +0 arrives on edge FIRST, frame +1 (repaired) on FIRST + 1.
    let repaired_edge = (FIRST + 1) * SECTOR;
    script(
        &mut board,
        LINE,
        repaired_edge + 1,
        &start,
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    // Repaired frame +1 landed in DATA_BUFFER_0 with its original byte intact.
    let expected_repaired = big_endian(&data_sector(PROGRAM + 1, 0x5a)[12..]);
    let actual_repaired: Vec<u16> = (0..1_170)
        .map(|n| board.cdic.memory_word(DATA_BUFFER_0 + 2 * n))
        .collect();
    assert_eq!(actual_repaired, expected_repaired);

    // Clear XBUF, then run across frame +2 (uncorrectable Form 1 ECC).
    let ack_xbuf = [read(CDIC + 0x3ff6)];
    let bad_edge = (FIRST + 2) * SECTOR;
    script(
        &mut board,
        repaired_edge + 1,
        bad_edge + 1,
        &ack_xbuf,
        &mut Seen::default(),
    );
    // Uncorrectable sector aborted cleanly: DBUF_READING cleared, no false
    // XBUF interrupt, buffer 1 still holds frame +0 (not corrupt frame +2).
    assert_eq!(board.cdic.peek(0x3ffe), 0);
    assert_eq!(board.cdic.peek(0x3ff6), 0);
    assert!(!board.cdic.interrupt());
    assert_eq!(board.cdic.next_request(), None);
    let expected_zero = big_endian(&data_sector(PROGRAM, 0x5a)[12..]);
    let still_zero: Vec<u16> = (0..1_170)
        .map(|n| board.cdic.memory_word(DATA_BUFFER_1 + 2 * n))
        .collect();
    assert_eq!(still_zero, expected_zero);

    // Recover by seeking to frame +3; it reads +3 cleanly and then aborts on
    // frame +4's sync loss without corrupting buffer 0.
    let recover_three = [
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0300),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let three_edge = bad_edge + FIRST * SECTOR;
    script(
        &mut board,
        bad_edge + 1,
        three_edge + 1,
        &recover_three,
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), 0x0302);

    let sync_loss_edge = three_edge + SECTOR;
    script(
        &mut board,
        three_edge + 1,
        sync_loss_edge + 1,
        &[read(CDIC + 0x3ff6)],
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_BUFFER);
    assert_eq!(board.cdic.peek(0x3ff6), 0);
    assert_eq!(board.cdic.next_request(), None);

    // Recover again by seeking to frame +5.
    let recover_five = [
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0500),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];
    let five_edge = sync_loss_edge + FIRST * SECTOR;
    script(
        &mut board,
        sync_loss_edge + 1,
        five_edge + 1,
        &recover_five,
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), 0x0502);
}

#[test]
fn subheader_copy_mismatch_unsealed_and_realtime_form_one_ecc() {
    // 4 data frames:
    //   +0: unsealed Form 1 (all-zero EDC/ECC 2072..2352) with sparse payload
    //   +1: subheader copy 1 = Form 2, copy 2 = Form 1 (sealed, then burst-damaged)
    //   +2: subheader copy 1 = Form 1, copy 2 = Form 2 (nonzero tail bytes)
    //   +3: real-time Form 1 (submode 0x48), tested repairable then uncorrectable
    let base = disc(0x5a, 4, 0);
    let mut sectors: Vec<_> = base.sectors().into();

    // +0: unsealed Form 1 with sparse label bytes and all-zero EDC/ECC.
    let unsealed = &mut sectors[PROGRAM as usize].raw;
    unsealed.fill(0);
    unsealed[..12].copy_from_slice(&mode2::SYNC);
    unsealed[12..16].copy_from_slice(&[0, 2, 0, mode2::MODE]);
    unsealed[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
    unsealed[24..31].copy_from_slice(b"\x01CD-I \x01");

    // +1: copy 1 says Form 2 (0x28), copy 2 says Form 1 (0x08); sealed then damaged.
    let damaged_form1 = &mut sectors[(PROGRAM + 1) as usize].raw;
    damaged_form1[16..20].copy_from_slice(&[1, 0, 0x28, 0]);
    damaged_form1[20..24].copy_from_slice(&[1, 0, 0x08, 0]);
    mode2::seal_form1(damaged_form1);
    for byte in &mut damaged_form1[24..260] {
        *byte ^= 0xaa;
    }

    // +2: copy 1 says Form 1 (0x08), copy 2 says Form 2 (0x24); nonzero tail bytes.
    let tagged_form2 = &mut sectors[(PROGRAM + 2) as usize].raw;
    tagged_form2[16..20].copy_from_slice(&[1, 0, 0x08, 0]);
    tagged_form2[20..24].copy_from_slice(&[1, 0, 0x24, 0x11]);
    tagged_form2[2072..2352].fill(0x55);

    // +3: real-time Form 1 (submode 0x48) with a single-byte scratch.
    let rt_clean = {
        let mut raw = data_sector(PROGRAM + 3, 0x3c);
        raw[16..24].copy_from_slice(&[1, 0, 0x48, 0, 1, 0, 0x48, 0]);
        mode2::seal_form1(&mut raw);
        raw
    };
    sectors[(PROGRAM + 3) as usize].raw = rt_clean;
    sectors[(PROGRAM + 3) as usize].raw[120] ^= 0xff;

    let media = pressed(base.tracks(), sectors.clone().into());
    let drive = Drive::new(set(&[&media]));
    let req = |offset| SectorRequest {
        kind: ReadKind::Mode2,
        frame: PROGRAM + offset,
    };

    // Unsealed Form 1 keeps its sparse payload untouched.
    let got_unsealed = drive.read(req(0)).unwrap().into_sector().unwrap();
    assert_eq!(&got_unsealed.sector().raw[24..31], b"\x01CD-I \x01");

    // Copy 2 = Form 1 with uncorrectable damage is rejected as Unreadable.
    assert!(matches!(drive.read(req(1)).unwrap(), DriveRead::Unreadable));

    // Copy 2 = Form 2 bypasses Form 1 ECC even with nonzero tail bytes.
    let got_form2 = drive.read(req(2)).unwrap().into_sector().unwrap();
    assert_eq!(got_form2.sector().raw[22], 0x24);

    // Real-time Form 1 single-byte scratch is repaired in place.
    let got_rt = drive.read(req(3)).unwrap().into_sector().unwrap();
    assert_eq!(*got_rt.sector().raw, rt_clean);

    // Real-time Form 1 with uncorrectable burst damage returns Unreadable.
    for byte in &mut sectors[(PROGRAM + 3) as usize].raw[24..260] {
        *byte ^= 0xaa;
    }
    let broken_rt = pressed(base.tracks(), sectors.into());
    let broken_drive = Drive::new(set(&[&broken_rt]));
    assert!(matches!(
        broken_drive.read(req(3)).unwrap(),
        DriveRead::Unreadable
    ));
}

#[test]
fn mode_one_form_one_audio_and_audio_track_mismatches_under_mode_two_do_not_wedge() {
    // 3 data frames + 2 audio frames:
    //   +0: Mode 1 sector whose user bytes 20..23 mimic Form 2 Audio + EOF
    //   +1: Mode 2 Form 1 sector with illegal AUDIO submode bit (0x04)
    //   +2: valid Mode 2 Form 1 data sector
    //   +3..+4: Audio track whose swapped PCM bytes mimic mode=2 + Form 2 Audio + EOF
    let base = disc(0x5a, 3, 2);
    let mut sectors: Vec<_> = base.sectors().into();
    // Mode 1 sector at PROGRAM + 0.
    let m1 = &mut sectors[PROGRAM as usize].raw;
    m1[..12].copy_from_slice(&mode2::SYNC);
    m1[12..15].copy_from_slice(&msf(PROGRAM));
    m1[15] = 1;
    m1[16..24].copy_from_slice(&[1, 0, 0xa4, 0x11, 1, 0, 0xa4, 0x11]);
    // Mode 2 Form 1 with illegal AUDIO bit at PROGRAM + 1 (valid Form 1 ECC).
    let f1a = &mut sectors[(PROGRAM + 1) as usize].raw;
    f1a[16..24].copy_from_slice(&[1, 0, 0x04, 0x11, 1, 0, 0x04, 0x11]);
    mode2::seal_form1(f1a);
    // Audio frames at PROGRAM + 3 and +4 crafted so that after audio byte-swap,
    // raw[15] == 2 and raw[20..24] == [1, 0, 0xa4, 0x11].
    for offset in [3_u32, 4] {
        let pcm = &mut sectors[(PROGRAM + offset) as usize].raw;
        pcm.fill(0);
        // Byte-swapped words: byte 14 <-> 15, 20 <-> 21, 22 <-> 23.
        pcm[14] = 2;
        pcm[20] = 0;
        pcm[21] = 1;
        pcm[22] = 0x11;
        pcm[23] = 0xa4;
    }
    let mixed = pressed(base.tracks(), sectors.into());

    let mut board = settled(HZ50);
    board.load_discs(set(&[&mixed]));
    let start = [
        write(CDIC + 0x3c06, 0x0100),
        write(CDIC + 0x3c02, 0x0002),
        write(CDIC + 0x3c04, 0x0000),
        write(CDIC + 0x3c00, command::READ_MODE_2.into()),
        write(CDIC + 0x3ffe, 0xc000),
    ];

    // +0 (Mode 1): stored intact in DATA_BUFFER_1, DBUF_AUDIO clear, no ADPCM,
    // does not stop on fake EOF.
    let e0 = FIRST * SECTOR;
    script(&mut board, LINE, e0 + 1, &start, &mut Seen::default());
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), 0x0001);
    assert_eq!(board.cdic.memory_word(ADPCM_BUFFER_1 + 8), 0);
    assert_eq!(board.sound.state.frames, 0);

    // +1 (Mode 2 Form 1 with AUDIO bit): DATA_BUFFER_0, DBUF_AUDIO clear, no ADPCM.
    let e1 = e0 + SECTOR;
    script(
        &mut board,
        e0 + 1,
        e1 + 1,
        &[read(CDIC + 0x3ff6)],
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_0 + 10), 0x0411);
    assert_eq!(board.cdic.memory_word(ADPCM_BUFFER_0 + 10), 0);
    assert_eq!(board.sound.state.frames, 0);

    // +2 (valid Mode 2 Form 1): DATA_BUFFER_1.
    let e2 = e1 + SECTOR;
    script(
        &mut board,
        e1 + 1,
        e2 + 1,
        &[read(CDIC + 0x3ff6)],
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING | DBUF_BUFFER);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_1 + 2), 0x0202);

    // +3 (unsynced audio track whose bytes mimic mode=2 + Form 2 Audio + EOF):
    // lands in DATA_BUFFER_0 without splitting, ADPCM, or stopping the read.
    let e3 = e2 + SECTOR;
    script(
        &mut board,
        e2 + 1,
        e3 + 1,
        &[read(CDIC + 0x3ff6)],
        &mut Seen::default(),
    );
    assert_eq!(board.cdic.peek(0x3ffe), DBUF_READING);
    assert_eq!(board.cdic.peek(0x3ff6), FLAG);
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_0 + 10), 0xa411);
    assert_eq!(board.cdic.memory_word(ADPCM_BUFFER_0 + 10), 0);
    assert_eq!(board.sound.state.frames, 0);
    // Drive did NOT stop on accidental EOF and still requests frame +4.
    assert_eq!(
        board.cdic.next_request(),
        Some(SectorRequest {
            kind: ReadKind::Mode2,
            frame: PROGRAM + 4,
        })
    );
}

#[test]
fn lid_open_during_in_flight_dma_aborts_disc_without_wedging_dma() {
    let sector_handler = 0x0040_0100;
    let dma_handler = 0x0040_0180;
    let mut program = Asm::default()
        .move_long(sector_handler, 4 * 0x81)
        .move_long(dma_handler, 4 * 59)
        .move_word(0x81, CDIC + 0x3ffc)
        .move_word(0x0100, CDIC + 0x3c06)
        .move_long(0x0002_0000, CDIC + 0x3c02)
        .move_word(command::READ_MODE_2.into(), CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2000])
        .spin();
    while program.here() < sector_handler {
        program = program.words(&[0x4e71]);
    }
    program = program
        .words(&[0x33f9])
        .long(CDIC + 0x3ff6)
        .long(0x2000)
        .move_word(0x0090, 0x8000_4004)
        .move_word(1024, 0x8000_400a)
        .move_long(0x4000, 0x8000_400c)
        .move_word(0x008b, 0x8000_4006)
        .move_word(DATA_BUFFER_1 + 12, CDIC + 0x3ff8)
        .words(&[0x4e73]);
    while program.here() < dma_handler {
        program = program.words(&[0x4e71]);
    }
    let rom = program
        .words(&[0x33f9])
        .long(0x8000_4000)
        .long(0x2002)
        .move_word(0x8000, 0x8000_4000)
        .words(&[0x4e73])
        .rom();
    let media = changed(&disc(0, 4, 0), |sector| {
        for (index, byte) in sector.raw[24..2072].iter_mut().enumerate() {
            *byte = u8::try_from(index % 251 + 1).unwrap();
        }
        mode2::seal_form1(&mut sector.raw);
    });
    let mut machine = player(1, rom, set(&[&media]));
    let arrival = FIRST * SECTOR;
    run_to(&mut machine, arrival + 1_000 * CLOCK);
    assert!(machine.machine().board().wires.dma_cycle.is_some());
    assert!(machine.machine().board().cdic.next_request().is_some());

    // Open the tray mid-DMA: disc read aborts cleanly, active DMA completes
    // all 1024 words from CDIC RAM without wedging.
    machine
        .cdi_set_tray(Tray {
            open: true,
            disc: Some(0),
        })
        .unwrap();
    assert_eq!(data_buffer(&machine), DBUF_BUFFER);
    assert_eq!(machine.machine().board().cdic.next_request(), None);

    run_to(&mut machine, arrival + 2 * SECTOR);
    let board = machine.machine().board();
    assert_eq!(board.peek_dram(0x2002), Some(0x8000));
    assert_eq!(board.wires.dma_request, None);
    assert_eq!(board.chip.dma[0].transfer_count(), 0);
    assert_eq!(
        &board.dram(Channel::One)[0x4000..0x4800],
        &media.sectors()[150].raw[24..2072]
    );
    // No second sector was delivered while the tray stayed open.
    assert_eq!(board.cdic.memory_word(DATA_BUFFER_0), 0);
}
