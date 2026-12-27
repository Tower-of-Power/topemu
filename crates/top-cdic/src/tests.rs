// SPDX-License-Identifier: MPL-2.0
//! Tests of the address map and the numbered quirks in the crate header.

extern crate std;

use std::boxed::Box;

use top_state::Stateful;
use top_xa_adpcm::Coding;

use crate::{
    ADPCM_BUFFER_0, ADPCM_BUFFER_1, AUDCTL_FINISHED, AUDCTL_PLAY, AUDCTL_PLAYING, AudioSector,
    BUFFER_BYTES, Cdic, DATA_BUFFER_0, DATA_BUFFER_1, DBUF_AUDIO, DBUF_BUFFER, DBUF_READING, FLAG,
    MAX_FRAMES, Playback, REGISTER_AREA, ReadKind, Region, Register, SECTOR_BYTES, SEEK_PERIODS,
    SIZE, Sector, SectorError, SectorRequest, State, Tick, command, decode, frame_of_time,
    sector_periods,
};

#[test]
fn buffers_have_the_stated_size() {
    let count = |region| {
        (0..SIZE)
            .filter(|&offset| u16::try_from(offset).is_ok_and(|offset| decode(offset) == region))
            .count()
    };
    for region in [
        Region::DataBuffer(0),
        Region::DataBuffer(1),
        Region::AdpcmBuffer(0),
        Region::AdpcmBuffer(1),
    ] {
        assert_eq!(count(region), BUFFER_BYTES, "{region:?}");
    }
}

#[test]
fn buffer_starts() {
    assert_eq!(decode(DATA_BUFFER_0), Region::DataBuffer(0));
    assert_eq!(decode(DATA_BUFFER_1), Region::DataBuffer(1));
    assert_eq!(decode(DATA_BUFFER_1 - 1), Region::DataBuffer(0));
    assert_eq!(decode(ADPCM_BUFFER_0), Region::AdpcmBuffer(0));
    assert_eq!(decode(ADPCM_BUFFER_1), Region::AdpcmBuffer(1));
    assert_eq!(decode(REGISTER_AREA - 1), Region::AdpcmBuffer(1));
    assert_eq!(decode(0x1400), Region::Undescribed);
}

#[test]
fn registers() {
    assert_eq!(decode(REGISTER_AREA), Region::Register(Register::Command));
    assert_eq!(decode(0x3c04), Region::Register(Register::TimeLow));
    assert_eq!(decode(0x3ffd), Region::Register(Register::InterruptVector));
    assert_eq!(decode(0x3ffe), Region::Register(Register::DataBuffer));
    assert_eq!(decode(0x3c0e), Region::Undescribed);
}

const CMD: u16 = 0x3c00;
const TIME: u16 = 0x3c02;
const FILE: u16 = 0x3c06;
const CHAN: u16 = 0x3c08;
const ACHAN: u16 = 0x3c0c;
const ABUF: u16 = 0x3ff4;
const XBUF: u16 = 0x3ff6;
const DMACTL: u16 = 0x3ff8;
const AUDCTL: u16 = 0x3ffa;
const IVEC: u16 = 0x3ffc;
const DBUF: u16 = 0x3ffe;

const DATA: u8 = 0x08;
const FORM_2_AUDIO: u8 = 0x24;
const END_OF_FILE: u8 = 0x80;
const Q: [u8; 12] = [0x41, 1, 1, 0, 0, 0, 0, 0, 2, 0, 0xab, 0xcd];

fn put(chip: &mut Cdic, offset: u16, value: u16) {
    assert_eq!(chip.write(offset, value, 0xffff), None);
}

/// Writes TIME and runs a command.
fn run(chip: &mut Cdic, code: u8, time: u32) {
    let [a, b, c, d] = time.to_be_bytes();
    put(chip, TIME, u16::from_be_bytes([a, b]));
    put(chip, TIME + 2, u16::from_be_bytes([c, d]));
    put(chip, CMD, u16::from(code));
    put(chip, DBUF, FLAG | DBUF_READING);
}

/// Ticks through the seek and returns the first request.
fn first_request(chip: &mut Cdic) -> Option<SectorRequest> {
    for _ in 0..SEEK_PERIODS {
        assert_eq!(chip.tick().request, None);
    }
    chip.tick().request
}

/// A mode 2 sector with the byte `n % 251` at offset `n` after the
/// subheader.
fn mode_2(file: u8, channel: u8, submode: u8, coding: u8) -> Box<[u8; SECTOR_BYTES]> {
    let mut raw = Box::new([0; SECTOR_BYTES]);
    for (n, byte) in raw.iter_mut().enumerate() {
        *byte = u8::try_from(n % 251).unwrap();
    }
    raw[12..16].copy_from_slice(&[0, 2, 0, 2]);
    for copy in [16, 20] {
        raw[copy..copy + 4].copy_from_slice(&[file, channel, submode, coding]);
    }
    raw
}

fn deliver(chip: &mut Cdic, raw: &[u8; SECTOR_BYTES]) -> Playback {
    chip.deliver(Sector {
        raw,
        q: &Q,
        packs: None,
    })
}

/// A chip that waits for its first mode 2 sector, file 1.
fn reading() -> Cdic {
    let mut chip = Cdic::new();
    put(&mut chip, FILE, 0x0100);
    run(&mut chip, command::READ_MODE_2, 0x0002_0000);
    assert_eq!(
        first_request(&mut chip),
        Some(SectorRequest {
            kind: ReadKind::Mode2,
            frame: 150
        })
    );
    chip
}

#[test]
fn reset_values() {
    let chip = Cdic::new();
    assert_eq!(chip.peek(CHAN), 0xffff);
    assert_eq!(chip.peek(CHAN + 2), 0xffff);
    assert_eq!(chip.peek(ACHAN), 0xffff);
    for offset in [CMD, TIME, FILE, ABUF, XBUF, AUDCTL, IVEC, DBUF] {
        assert_eq!(chip.peek(offset), 0, "{offset:04X}");
    }
    assert_eq!(chip.vector(), 0x0f);
    assert!(!chip.interrupt());
}

#[test]
fn memory_and_registers_keep_what_is_written() {
    let mut chip = Cdic::new();
    put(&mut chip, 0x0001, 0x1234);
    assert_eq!(chip.read(0x4000), 0x1234);
    assert_eq!(chip.write(0x0000, 0xab00, 0xff00), None);
    assert_eq!(chip.read(0x0000), 0xab34);
    put(&mut chip, 0x3c80, 0x5678);
    assert_eq!(chip.read(0x3c80), 0x5678);
    assert_eq!(chip.write(TIME + 2, 0x7700, 0xff00), None);
    assert_eq!(chip.read(TIME), 0);
    assert_eq!(chip.read(TIME + 2), 0x7700);
    put(&mut chip, CHAN, 0x8000);
    assert_eq!((chip.read(CHAN), chip.read(CHAN + 2)), (0x8000, 0xffff));
    put(&mut chip, IVEC, 0x0180);
    assert_eq!(chip.vector(), 0x80);
}

#[test]
fn only_acknowledge_supplies_the_live_vector() {
    // Single source, quirk 12. Both bytes can be written while IN4 is high.
    let mut chip = reading();
    deliver(&mut chip, &mode_2(1, 0, DATA, 0));
    assert_eq!(chip.vector(), 0x0f);
    assert_eq!(chip.write(IVEC + 1, 0x0081, 0x00ff), None);
    assert_eq!(chip.write(IVEC, 0xab00, 0xff00), None);
    assert_eq!(chip.peek(IVEC), 0);
    assert_eq!(chip.read(IVEC), 0);
    assert_eq!(chip.vector(), 0x81);
    assert_eq!(chip.peek(XBUF), FLAG);
    assert!(chip.interrupt());
    chip.reset();
    assert_eq!(chip.vector(), 0x0f);
    assert!(!chip.interrupt());
}

#[test]
fn simultaneous_map_end_and_sector_arrival_hold_independent_flags() {
    // Single source, quirks 9 and 12. Start a two-period map on edge
    // five, so it reaches the end marker at the first sector on edge seven.
    for (first, second) in [(ABUF, XBUF), (XBUF, ABUF)] {
        let mut chip = Cdic::new();
        put(&mut chip, ABUF, 0x1234);
        put(&mut chip, XBUF, 0x5678);
        run(&mut chip, command::READ_MODE_1, 0x0002_0000);
        for _ in 0..4 {
            assert_eq!(chip.tick().request, None);
        }
        put(&mut chip, ADPCM_BUFFER_0 + 10, 0x0011);
        put(&mut chip, ADPCM_BUFFER_1 + 10, 0x00ff);
        put(&mut chip, AUDCTL, ADPCM_BUFFER_0);
        assert!(chip.tick().audio.is_some());
        assert_eq!(chip.tick().audio, None);
        assert!(!chip.interrupt());
        assert!(chip.tick().request.is_some());
        deliver(&mut chip, &mode_2(1, 0, DATA, 0));
        assert_eq!(chip.read(AUDCTL) & AUDCTL_FINISHED, AUDCTL_FINISHED);
        assert_eq!(chip.peek(ABUF), 0x9234);
        assert_eq!(chip.peek(XBUF), 0xd678);
        assert!(chip.interrupt());
        assert_eq!(chip.read(first) & FLAG, FLAG);
        assert_eq!(chip.read(first) & FLAG, 0);
        assert!(chip.interrupt());
        assert_eq!(chip.read(second) & FLAG, FLAG);
        assert!(!chip.interrupt());
        assert_eq!(chip.peek(ABUF), 0x1234);
        assert_eq!(chip.peek(XBUF), 0x5678);
    }
}

#[test]
fn disc_time() {
    assert_eq!(frame_of_time(0x0002_0000), 150);
    assert_eq!(frame_of_time(0x1234_5600), (12 * 60 + 34) * 75 + 56);
    assert_eq!(frame_of_time(0x0002_8000), 150);
}

#[test]
fn a_selected_sector_is_stored_and_interrupts() {
    let mut chip = reading();
    let raw = mode_2(1, 3, DATA, 0);
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    // The first sector goes to buffer 1: the number flips first.
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    for n in (12..SECTOR_BYTES).step_by(2) {
        let at = DATA_BUFFER_1 + u16::try_from(n - 12).unwrap();
        assert_eq!(
            chip.memory_word(at),
            u16::from_be_bytes([raw[n], raw[n + 1]])
        );
    }
    for (n, value) in (0..).zip(Q) {
        assert_eq!(
            chip.memory_word(DATA_BUFFER_1 + 2340 + 2 * n),
            u16::from(value)
        );
    }
    assert!(chip.interrupt());
    assert_eq!(chip.read(XBUF), FLAG);
    assert!(!chip.interrupt());
    assert_eq!(chip.read(XBUF), 0);

    assert_eq!(chip.tick().request.map(|request| request.frame), Some(151));
    deliver(&mut chip, &raw);
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    assert_eq!(chip.memory_word(DATA_BUFFER_0), 0x0002);
}

#[test]
fn selection_by_file_channel_and_submode() {
    let cases = [
        (2, 0, DATA, false),
        (1, 0, DATA, false),
        (1, 5, DATA, true),
        (1, 5, 0x20, false),
        (1, 0, 0x01, true),
        (1, 0, 0x10, true),
        (1, 0, END_OF_FILE, true),
        (2, 5, END_OF_FILE, false),
        (1, 37, DATA, false),
    ];
    for (file, channel, submode, selected) in cases {
        let mut chip = reading();
        put(&mut chip, CHAN, 0);
        put(&mut chip, CHAN + 2, 1 << 5);
        deliver(&mut chip, &mode_2(file, channel, submode, 0));
        assert_eq!(chip.interrupt(), selected, "{file} {channel} {submode:02X}");
    }
}

#[test]
fn rejected_sectors_advance_only_the_read_position() {
    // Quirk 5, single source. The first copy would stop the drive.
    let mut chip = reading();
    put(&mut chip, CHAN, 0x8000);
    put(&mut chip, CHAN + 2, 0);
    let mut raw = mode_2(1, 31, 0x62, 0);
    raw[16..20].copy_from_slice(&[1, 0, END_OF_FILE, 0]);
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 6), 0x8000);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0x011f);
    assert_eq!(chip.read(XBUF), FLAG);

    // Neither a different file's EOF nor a masked audio sector can
    // consume the other buffer, start sound or raise another interrupt.
    for (frame, file, submode) in [(151, 2, END_OF_FILE), (152, 1, FORM_2_AUDIO)] {
        assert_eq!(chip.tick().request.unwrap().frame, frame);
        let mut rejected = mode_2(file, 15, submode, 0x01);
        rejected[16..20].copy_from_slice(&[1, 31, DATA, 0]);
        assert_eq!(deliver(&mut chip, &rejected), Playback::None);
        assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
        assert_eq!(chip.memory_word(DATA_BUFFER_0), 0);
        assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 8), 0);
        assert!(!chip.interrupt());
    }

    assert_eq!(chip.tick().request.unwrap().frame, 153);
    put(&mut chip, CHAN + 2, 0x8000);
    put(&mut chip, ACHAN, 0x8000);
    let mut audio = mode_2(1, 15, FORM_2_AUDIO, 0x11);
    audio[16..20].copy_from_slice(&[2, 0, DATA, 0]);
    assert_eq!(
        deliver(&mut chip, &audio),
        Playback::Adpcm(AudioSector {
            address: ADPCM_BUFFER_0 + 12,
            coding: Coding::from_byte(0x11).unwrap(),
            first_in_map: false,
        })
    );
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO);
    assert_eq!(chip.memory_word(DATA_BUFFER_0 + 4), 0x0200);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 8), 0x010f);
    assert_eq!(chip.read(XBUF), FLAG);
}

#[test]
fn the_audio_mask_ends_before_the_data_mask() {
    // Quirk 5, project choice for a reserved audio channel.
    let mut chip = reading();
    put(&mut chip, CHAN, 1);
    put(&mut chip, CHAN + 2, 0);
    let raw = mode_2(1, 16, FORM_2_AUDIO, 0x01);
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0x0110);
    assert_eq!(chip.read(XBUF), FLAG);
}

#[test]
fn staging_mode_two_can_split_a_buffer_without_starting_playback() {
    // Quirk 6, single source. CMD changes before DBUF starts a new read.
    let mut chip = Cdic::new();
    run(&mut chip, command::READ_MODE_1, 0x0002_0000);
    assert_eq!(first_request(&mut chip).unwrap().kind, ReadKind::Mode1);
    let raw = mode_2(1, 2, FORM_2_AUDIO, 0x01);
    // A low byte of 2A alone does not select the paired bank.
    put(&mut chip, CMD, 0x012a);
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0x0102);
    assert_eq!(chip.tick().request.unwrap().kind, ReadKind::Mode1);
    assert_eq!(chip.write(CMD, 0, 0xff00), None);
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO);
    assert_eq!(chip.memory_word(DATA_BUFFER_0 + 8), 0);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 8), 0x0102);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 2340), u16::from(Q[0]));
    assert_eq!(chip.tick().request.unwrap().kind, ReadKind::Mode1);
}

#[test]
fn end_of_file_stops_the_read() {
    let mut chip = reading();
    deliver(&mut chip, &mode_2(1, 0, DATA | END_OF_FILE, 0));
    assert!(chip.interrupt());
    assert_eq!(chip.tick().request, None);
    // A sector nobody asked for changes nothing.
    chip.read(XBUF);
    deliver(&mut chip, &mode_2(1, 0, DATA, 0));
    assert!(!chip.interrupt());
}

#[test]
fn direct_audio_goes_to_the_adpcm_buffer() {
    let mut chip = reading();
    let raw = mode_2(1, 2, FORM_2_AUDIO, 0x01);
    assert_eq!(
        deliver(&mut chip, &raw),
        Playback::Adpcm(AudioSector {
            address: ADPCM_BUFFER_1 + 12,
            coding: Coding::from_byte(0x01).unwrap(),
            first_in_map: false,
        })
    );
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1), 0x0002);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 4), 0x0102);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_1 + 8), 0x0102);
    assert_eq!(
        chip.memory_word(ADPCM_BUFFER_1 + 12),
        u16::from_be_bytes([raw[24], raw[25]])
    );

    // With the channel's ACHAN bit clear it is an ordinary sector.
    let mut chip = reading();
    put(&mut chip, ACHAN, !(1 << 2));
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.peek(DBUF) & DBUF_AUDIO, 0);
}

#[test]
fn cdda_replaces_a_map_and_stays_busy_for_two_edges_after_the_last_delivery() {
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    for _ in 0..SEEK_PERIODS {
        assert_eq!(chip.tick().request, None);
    }
    // Both sources become due on this edge. PCM happens to look like
    // an ADPCM sector, with a file number that would fail the filter.
    put(&mut chip, ADPCM_BUFFER_0 + 10, 0x11);
    put(&mut chip, AUDCTL, ADPCM_BUFFER_0);
    let tick = chip.tick();
    assert_eq!(tick.audio.unwrap().address, ADPCM_BUFFER_0 + 12);
    assert_eq!(tick.request.unwrap().kind, ReadKind::Cdda);
    let raw = mode_2(9, 0, FORM_2_AUDIO | END_OF_FILE, 0x11);
    assert_eq!(deliver(&mut chip, &raw), Playback::Cdda);
    assert_eq!(chip.peek(AUDCTL) & AUDCTL_PLAYING, 0);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.tick().request.unwrap().frame, 151);
    assert_eq!(deliver(&mut chip, &raw), Playback::Cdda);
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    run(&mut chip, command::STOP, 0);
    assert_eq!(chip.read(ABUF), 0);
    assert_eq!(chip.read(XBUF), FLAG);
    assert!(!chip.interrupt());
    for _ in 0..2 {
        put(&mut chip, AUDCTL, AUDCTL_PLAYING);
        assert_eq!(chip.read(AUDCTL), 0);
        assert_eq!(
            chip.tick(),
            Tick {
                audio: None,
                request: None,
            }
        );
    }
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), AUDCTL_FINISHED);
    assert_eq!(chip.read(AUDCTL), 0);
    // Starting the map again uses the requested bank, not the old cursor.
    put(&mut chip, AUDCTL, ADPCM_BUFFER_0);
    assert_eq!(chip.tick().audio.unwrap().address, ADPCM_BUFFER_0 + 12);
    assert!(!chip.interrupt());
}

#[test]
fn switching_from_cdda_to_mode_two_publishes_q_only_for_selected_sectors() {
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert_eq!(first_request(&mut chip).unwrap().kind, ReadKind::Cdda);
    let raw = mode_2(1, 0, FORM_2_AUDIO, 0x11);
    let q = [1, 2, 1, 0, 0, 0, 0, 0, 2, 0, 0xab, 0xcd];
    let sector = Sector {
        raw: &raw,
        q: &q,
        packs: None,
    };
    assert_eq!(chip.deliver(sector), Playback::Cdda);
    assert_eq!(chip.read(XBUF), FLAG);
    run(&mut chip, command::READ_MODE_2, 0x0002_0100);
    assert_eq!(first_request(&mut chip).unwrap().kind, ReadKind::Mode2);
    // FILE is still zero. The first rejection must leave the CD-DA Q intact.
    assert_eq!(deliver(&mut chip, &raw), Playback::None);
    assert_eq!(chip.read(XBUF), 0);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2340), 1);
    put(&mut chip, FILE, 0x0100);
    assert_eq!(chip.tick().request.unwrap().frame, 152);
    assert_eq!(deliver(&mut chip, &mode_2(1, 0, DATA, 0)), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2340), 0x41);
    assert_eq!(chip.read(XBUF), FLAG);
    assert_eq!(chip.tick().request.unwrap().frame, 153);
    assert!(matches!(deliver(&mut chip, &raw), Playback::Adpcm(_)));
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO);
    assert_eq!(chip.memory_word(DATA_BUFFER_0 + 2340), 0);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 2340), 0x41);
    assert_eq!(chip.read(XBUF), FLAG);
    assert_eq!(chip.read(ABUF), 0);
}

#[test]
fn cdda_packs_replace_the_first_words() {
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert_eq!(
        first_request(&mut chip).map(|request| request.kind),
        Some(ReadKind::Cdda)
    );
    let raw = [0x55; SECTOR_BYTES];
    let played = chip.deliver(Sector {
        raw: &raw,
        q: &Q,
        packs: Some(&[0xc9; 96]),
    });
    assert_eq!(played, Playback::Cdda);
    assert_eq!(chip.memory_word(DATA_BUFFER_1), 0x0009);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2 * 95), 0x0009);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2 * 96), 0x5555);
}

#[test]
fn each_read_command_replaces_the_request_and_captures_time() {
    let commands = [
        (command::SEEK, ReadKind::Mode1, Playback::None),
        (command::READ_MODE_2, ReadKind::Mode2, Playback::None),
        (command::READ_CONTENTS, ReadKind::Contents, Playback::None),
        (command::PLAY_CDDA, ReadKind::Cdda, Playback::Cdda),
        (command::READ_MODE_1, ReadKind::Mode1, Playback::None),
    ];
    let mut chip = reading();
    for (code, kind, expected) in commands {
        // Change TIME again after the strobe. The frame byte has bit 7
        // set, so only minutes and seconds count (quirk 4).
        run(&mut chip, code, 0x0102_9345);
        put(&mut chip, TIME, 0);
        put(&mut chip, TIME + 2, 0);
        assert_eq!(chip.peek(DBUF), DBUF_READING);
        let request = SectorRequest { kind, frame: 4650 };
        assert_eq!(first_request(&mut chip), Some(request));
        let play = deliver(&mut chip, &mode_2(1, 0, DATA, 0));
        assert_eq!(play, expected);
        assert_eq!(chip.read(XBUF), FLAG);
        assert_eq!(
            chip.tick().request,
            Some(SectorRequest { kind, frame: 4651 })
        );
    }
}

#[test]
fn stop_and_dbuf_clear_have_distinct_interrupt_effects() {
    let mut chip = reading();
    deliver(&mut chip, &mode_2(1, 0, DATA, 0));
    put(&mut chip, ABUF, FLAG);
    // Merely staging STOP has no effect. A low-byte write to DBUF
    // preserves its run control and does not issue the command.
    put(&mut chip, CMD, command::STOP.into());
    assert_eq!(chip.write(DBUF, 0, 0x00ff), None);
    assert_eq!(chip.next_request().unwrap().frame, 151);
    assert_eq!(chip.write(DBUF, FLAG | DBUF_READING, 0xff00), None);
    assert_eq!(chip.tick().request, None);
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    assert_eq!(chip.peek(XBUF), FLAG);
    // A strobe with bit 14 clear cancels even the new read.
    put(&mut chip, CMD, command::PLAY_CDDA.into());
    put(&mut chip, DBUF, FLAG);
    assert_eq!(chip.peek(DBUF), 0);
    assert_eq!(first_request(&mut chip), None);
    assert_eq!(chip.peek(XBUF), 0);
    assert!(chip.interrupt());
    assert_eq!(chip.read(ABUF), FLAG);
    assert!(!chip.interrupt());
}

#[test]
fn a_live_reset_waits_for_a_selected_sector_before_stopping() {
    for code in [command::RESET_MODE_1, command::RESET_MODE_2] {
        for strobe in [false, true] {
            let mut chip = reading();
            put(&mut chip, CMD, code.into());
            if strobe {
                put(&mut chip, DBUF, FLAG | DBUF_READING);
            }
            // Neither the Mode 2 filter nor the position is replaced.
            deliver(&mut chip, &mode_2(2, 0, END_OF_FILE, 0));
            assert!(!chip.interrupt());
            assert_eq!(
                chip.tick().request,
                Some(SectorRequest {
                    kind: ReadKind::Mode2,
                    frame: 151,
                })
            );
            let audio = mode_2(1, 0, FORM_2_AUDIO, 0x11);
            assert_eq!(
                deliver(&mut chip, &audio),
                Playback::Adpcm(AudioSector {
                    address: DATA_BUFFER_1 + 12,
                    coding: Coding::from_byte(0x11).unwrap(),
                    first_in_map: false,
                })
            );
            assert_eq!(chip.tick().request, None);
            assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
            assert_eq!(chip.memory_word(DATA_BUFFER_1 + 10), 0x2411);
            assert_eq!(chip.read(XBUF), FLAG);
        }
    }
}

#[test]
fn changing_cmd_can_extend_a_reset_read() {
    for code in [command::RESET_MODE_1, command::RESET_MODE_2] {
        let mut chip = Cdic::new();
        run(&mut chip, code, 0x0002_0000);
        run(&mut chip, command::UPDATE, 0);
        assert_eq!(
            first_request(&mut chip),
            Some(SectorRequest {
                kind: ReadKind::Mode1,
                frame: 150,
            })
        );
        // Both reset codes start an unfiltered read. A Mode 2 EOF in
        // another file is ordinary data, and UPDATE has lifted the stop.
        let raw = mode_2(9, 0, END_OF_FILE, 0);
        for frame in [151, 152] {
            deliver(&mut chip, &raw);
            assert_eq!(chip.read(XBUF), FLAG);
            assert_eq!(chip.tick().request.unwrap().frame, frame);
            // A matching low byte alone is insufficient.
            put(&mut chip, CMD, 0x0100 | u16::from(code));
        }
        assert_eq!(chip.write(CMD, 0, 0xff00), None);
        deliver(&mut chip, &raw);
        assert_eq!(chip.read(XBUF), FLAG);
        assert_eq!(chip.tick().request, None);
    }
}

#[test]
fn cdda_packs_follow_the_payload_when_mode_two_is_staged() {
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert_eq!(first_request(&mut chip).unwrap().kind, ReadKind::Cdda);
    put(&mut chip, CMD, command::READ_MODE_2.into());
    // Sample bytes happen to satisfy the audio bank test (quirk 6).
    let raw = mode_2(1, 0, FORM_2_AUDIO, 0x11);
    let sector = Sector {
        raw: &raw,
        q: &Q,
        packs: Some(&[0xca; 96]),
    };
    for (bank, bit) in [(DATA_BUFFER_1, DBUF_BUFFER), (DATA_BUFFER_0, 0)] {
        assert_eq!(chip.deliver(sector), Playback::Cdda);
        assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO | bit);
        assert_eq!(chip.memory_word(bank), 2);
        assert_eq!(chip.memory_word(bank + 6), 0x2411);
        let payload = bank + ADPCM_BUFFER_0;
        assert_eq!(chip.memory_word(payload), 10);
        assert_eq!(chip.memory_word(payload + 190), 10);
        assert_eq!(chip.memory_word(payload + 192), 0xcccd);
        assert_eq!(chip.memory_word(payload + 2340), u16::from(Q[0]));
        assert_eq!(chip.tick().request.unwrap().kind, ReadKind::Cdda);
    }
}

#[test]
fn replacement_seek_skips_six_edges_at_any_distance() {
    for (time, frame) in [(0x0002_0100, 151), (0x6400_0000, 288_000)] {
        let mut chip = Cdic::new();
        run(&mut chip, command::READ_MODE_2, 0x0002_0000);
        for _ in 0..5 {
            assert_eq!(chip.tick().request, None);
        }
        run(&mut chip, command::SEEK, time);
        // Rewrite TIME before each command. None replaces the latched seek.
        for code in [
            command::UPDATE,
            command::RESET_MODE_1,
            command::RESET_MODE_2,
        ] {
            run(&mut chip, code, 0);
            for _ in 0..2 {
                assert_eq!(chip.next_request(), None);
                assert_eq!(chip.tick().request, None);
            }
        }
        let first = SectorRequest {
            kind: ReadKind::Mode1,
            frame,
        };
        assert_eq!(chip.next_request(), Some(first));
        // The six edges and the target are independent of CMD. What
        // happens after the first delivery depends on its live value.
        let mut ready = State::RESET;
        chip.save_scalars(&mut ready);
        let raw = mode_2(1, 0, DATA, 0);
        assert_eq!(chip.tick().request, Some(first));
        deliver(&mut chip, &raw);
        assert_eq!(chip.read(XBUF), FLAG);
        assert_eq!(chip.tick().request, None);

        let mut continued = Cdic::new();
        continued.load_scalars(&ready);
        put(&mut continued, CMD, command::UPDATE.into());
        assert_eq!(continued.tick().request, Some(first));
        deliver(&mut continued, &raw);
        assert_eq!(continued.read(XBUF), FLAG);
        assert_eq!(
            continued.tick().request,
            Some(SectorRequest {
                frame: frame + 1,
                ..first
            })
        );
    }
}

#[test]
fn stopping_a_seek_cancels_the_pending_request() {
    let mut chip = Cdic::new();
    run(&mut chip, command::SEEK, 0x0002_0000);
    for _ in 0..6 {
        assert_eq!(chip.tick().request, None);
    }
    assert!(chip.next_request().is_some());
    run(&mut chip, command::STOP, 0);
    assert_eq!(chip.tick().request, None);
    run(&mut chip, command::READ_MODE_1, 0x0003_0000);
    assert_eq!(first_request(&mut chip).unwrap().frame, 225);
}

#[test]
fn reset_commands_read_one_sector_when_idle() {
    let mut chip = Cdic::new();
    run(&mut chip, command::RESET_MODE_1, 0x0002_0000);
    assert!(first_request(&mut chip).is_some());
    deliver(&mut chip, &mode_2(9, 9, 0, 0));
    assert!(chip.interrupt());
    assert_eq!(chip.tick().request, None);

    let mut chip = reading();
    run(&mut chip, command::RESET_MODE_2, 0x0009_0000);
    let request = chip.tick().request.expect("the read goes on");
    assert_eq!(request.kind, ReadKind::Mode2);
}

#[test]
fn stopping_the_drive() {
    let mut chip = reading();
    deliver(&mut chip, &mode_2(1, 0, DATA, 0));
    put(&mut chip, DBUF, 0);
    assert!(!chip.interrupt());
    assert_eq!(chip.tick().request, None);

    let mut chip = reading();
    run(&mut chip, command::STOP, 0);
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    assert_eq!(chip.tick().request, None);

    let mut chip = reading();
    run(&mut chip, command::UPDATE, 0);
    assert!(chip.tick().request.is_some());
}

#[test]
fn audio_pace() {
    // Level A, B and C, stereo then mono.
    let periods = [0x11, 0x10, 0x01, 0x00, 0x05, 0x04].map(sector_periods);
    assert_eq!(periods, [2, 4, 4, 8, 8, 16]);
    for bad in [0x30, 0x08, 0x02, 0x03, 0xff] {
        assert_eq!(sector_periods(bad), 0, "{bad:02X}");
    }
}

#[test]
fn disc_and_map_route_the_same_coding_fields_without_rewriting_ram() {
    // CDIC quirk 16 (single source). In particular, bit 7 does not make
    // a valid XA sector silent. Only a map interprets FF as a terminator.
    for byte in 0..=u8::MAX {
        let expected = Coding::from_byte(byte & 0x7f);
        let mut chip = reading();
        let raw = mode_2(1, 0, FORM_2_AUDIO, byte);
        let direct = match deliver(&mut chip, &raw) {
            Playback::Adpcm(audio) => Some(audio.coding),
            Playback::None => None,
            Playback::Cdda => panic!("Mode 2 read"),
        };
        assert_eq!(direct, expected, "disc {byte:02x}");
        assert_eq!(chip.peek(AUDCTL), 0);
        assert_eq!(chip.read(XBUF), FLAG);
        // Replay the very bank just filled by the drive.
        put(&mut chip, AUDCTL, ADPCM_BUFFER_1);
        let mapped = chip.tick().audio.map(|audio| audio.coding);
        assert_eq!(mapped, expected, "map {byte:02x}");
        assert_eq!(chip.peek(AUDCTL) & AUDCTL_FINISHED != 0, byte == 0xff);
        assert_eq!(chip.peek(ADPCM_BUFFER_1 + 10), 0x2400 | u16::from(byte));
        assert_eq!(chip.read(ABUF), 0);
    }
}

#[test]
fn timed_non_adpcm_maps_turn_over_without_feeding_the_decoder() {
    // Quirks 10, 12 and 16. The timer counts 16-bit and 44.1 kHz
    // formats (single source). Their audio is unknown (U-4645).
    for (byte, periods) in [(0x21, 2), (0x0d, 4), (0x30, 0)] {
        let mut chip = Cdic::new();
        put(&mut chip, ADPCM_BUFFER_0 + 10, byte);
        put(&mut chip, ADPCM_BUFFER_1 + 10, 0x11);
        put(&mut chip, AUDCTL, ADPCM_BUFFER_0);
        assert_eq!(chip.tick().audio, None);
        for _ in 1..periods {
            assert_eq!(chip.tick().audio, None);
            assert!(!chip.interrupt());
        }
        let next = chip.tick().audio.unwrap();
        assert_eq!(next.address, ADPCM_BUFFER_1 + 12);
        assert!(!next.first_in_map);
        assert_eq!(chip.read(ABUF), if periods == 0 { 0 } else { FLAG });
    }
}

#[test]
fn audio_map_alternates_and_ends() {
    let mut chip = Cdic::new();
    put(&mut chip, ADPCM_BUFFER_0 + 10, 0x0011);
    put(&mut chip, ADPCM_BUFFER_1 + 10, 0x0011);
    put(&mut chip, AUDCTL, AUDCTL_PLAY | ADPCM_BUFFER_0);
    let played = |buffer: u16, first_in_map| {
        Some(AudioSector {
            address: buffer + 12,
            coding: Coding::from_byte(0x11).unwrap(),
            first_in_map,
        })
    };
    assert_eq!(chip.tick().audio, played(ADPCM_BUFFER_0, true));
    assert!(!chip.interrupt());
    assert_ne!(chip.read(AUDCTL) & AUDCTL_PLAYING, 0);
    assert_eq!(chip.tick().audio, None);
    assert_eq!(chip.tick().audio, played(ADPCM_BUFFER_1, false));
    assert_eq!(chip.read(ABUF), FLAG);
    assert!(!chip.interrupt());

    put(&mut chip, ADPCM_BUFFER_0 + 10, 0x00ff);
    chip.tick();
    assert_eq!(chip.tick().audio, None);
    assert!(chip.interrupt());
    assert_eq!(chip.read(AUDCTL), 0x2001);
    assert_eq!(chip.read(AUDCTL) & AUDCTL_FINISHED, 0);
}

#[test]
fn a_stopped_map_resumes_with_the_buffer_that_was_due() {
    let mut chip = Cdic::new();
    put(&mut chip, ADPCM_BUFFER_0 + 10, 0x0011);
    put(&mut chip, ADPCM_BUFFER_1 + 10, 0x0011);
    put(&mut chip, AUDCTL, AUDCTL_PLAY | ADPCM_BUFFER_0);
    chip.tick();
    put(&mut chip, AUDCTL, 0);
    assert_eq!(chip.tick().audio, None);
    put(&mut chip, AUDCTL, AUDCTL_PLAY | ADPCM_BUFFER_0);
    let audio = chip.tick().audio.expect("plays");
    assert_eq!(audio.address, ADPCM_BUFFER_1 + 12);
    assert!(audio.first_in_map);
    assert_eq!(chip.read(ABUF), 0);
}

#[test]
fn status_request_answers_when_nothing_plays() {
    let mut chip = Cdic::new();
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), AUDCTL_FINISHED);
    assert_eq!(chip.read(AUDCTL), 0);

    let mut chip = reading();
    deliver(&mut chip, &mode_2(1, 2, FORM_2_AUDIO, 0x01));
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), 0);
}

#[test]
fn dma_start_reports_the_chip_address() {
    let mut chip = Cdic::new();
    assert_eq!(chip.write(DMACTL, 0x8a01, 0xffff), Some(0x0a00));
    assert_eq!(chip.read(DMACTL), 0);
}

#[test]
fn state_round_trip_and_checks() {
    let chip = reading();
    let mut saved = State::RESET;
    chip.save_scalars(&mut saved);
    assert_eq!(Cdic::validate(&saved, &()), Ok(()));
    let mut other = Cdic::new();
    other.load_scalars(&saved);
    assert_eq!(other.peek(FILE), 0x0100);
    assert_eq!(other.tick(), {
        let mut chip = chip;
        chip.tick()
    });

    for bad in [
        State {
            reading: command::STOP,
            ..saved
        },
        State {
            seek_periods: SEEK_PERIODS + 1,
            ..saved
        },
        State {
            map_address: 0x0100,
            ..saved
        },
        State {
            audio_periods: 17,
            ..saved
        },
    ] {
        assert!(Cdic::validate(&bad, &()).is_err());
    }
}

/// One sound group is filled; the rest of the sector is silent.
fn decoded(coding: u8, chip: &mut Cdic) -> (usize, Box<[[i16; 2]; MAX_FRAMES]>) {
    let mut raw = Box::new([0; SECTOR_BYTES]);
    raw[12..16].copy_from_slice(&[0, 2, 0, 2]);
    for copy in [16, 20] {
        raw[copy..copy + 4].copy_from_slice(&[1, 0, FORM_2_AUDIO, coding]);
    }
    let group = &mut raw[24..24 + 128];
    group[4..16].fill(0x0c); // no filter, 4-bit samples unscaled
    group[16..].fill(0x21); // even units 1, odd units 2
    let mut out = Box::new([[0; 2]; MAX_FRAMES]);
    let Playback::Adpcm(audio) = deliver(chip, &raw) else {
        panic!("the sector plays");
    };
    (chip.decode(audio, &mut out), out)
}

#[test]
fn update_keeps_playing_from_the_unsplit_data_buffer() {
    // Quirk 6, single source. Both a plain CMD write and a submitted
    // UPDATE leave the active read and hence direct audio in force.
    for submit in [false, true] {
        let mut chip = reading();
        put(&mut chip, CMD, u16::from(command::UPDATE));
        if submit {
            put(&mut chip, DBUF, FLAG | DBUF_READING);
        }
        let (frames, out) = decoded(0x01, &mut chip);
        assert_eq!(frames, 2016);
        assert!(out[..112].iter().all(|&pair| pair == [1, 2]));
        assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
        assert_eq!(chip.memory_word(DATA_BUFFER_1 + 10), 0x2401);
        assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2340), u16::from(Q[0]));
        assert_eq!(chip.memory_word(ADPCM_BUFFER_1 + 10), 0);
        assert_eq!(chip.read(XBUF), FLAG);

        // Restoring CMD alone routes the next sector to the paired bank.
        assert_eq!(chip.tick().request.unwrap().frame, 151);
        put(&mut chip, CMD, u16::from(command::READ_MODE_2));
        let (next_frames, next) = decoded(0x01, &mut chip);
        assert_eq!(next_frames, frames);
        assert_eq!(next, out);
        assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO);
        assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 10), 0x2401);
    }
}

#[test]
fn all_eighteen_groups_play_the_same_from_disc_and_processor_memory() {
    // Green Book IV.3, filter zero with range zero. Each group has a
    // different left/right pair. In mono the units follow one another.
    for (byte, frames) in [
        (0x10, 2016),
        (0x11, 1008),
        (0x00, 4032),
        (0x01, 2016),
        (0x04, 4032),
        (0x05, 2016),
    ] {
        let mut raw = mode_2(1, 0, FORM_2_AUDIO, byte);
        raw[19] = 0xff; // The first copy must never end the map.
        let mut expected = Box::new([[0; 2]; MAX_FRAMES]);
        let mut samples = expected[..frames].chunks_exact_mut(frames / 18);
        for (index, group) in raw[24..2328].chunks_exact_mut(128).enumerate() {
            let level = u8::try_from(index % 7 + 1).unwrap();
            group[..16].fill(0);
            let pair = if byte & 0x10 != 0 {
                for word in group[16..].chunks_exact_mut(2) {
                    word.copy_from_slice(&[level, level.wrapping_neg()]);
                }
                i16::from(level) * 256
            } else {
                group[16..].fill(level | (level.wrapping_neg() << 4));
                i16::from(level) * 4096
            };
            for (unit, block) in samples.next().unwrap().chunks_exact_mut(28).enumerate() {
                block.fill(if byte & 1 != 0 {
                    [pair, -pair]
                } else if unit % 2 == 0 {
                    [pair; 2]
                } else {
                    [-pair; 2]
                });
            }
        }
        let mut chip = reading();
        let Playback::Adpcm(audio) = deliver(&mut chip, &raw) else {
            panic!("direct audio {byte:02x}");
        };
        let mut out = Box::new([[0; 2]; MAX_FRAMES]);
        assert_eq!(chip.decode(audio, &mut out), frames);
        assert!(out == expected, "disc {byte:02x}");

        let mut map = Cdic::new();
        for (offset, word) in (ADPCM_BUFFER_0..).step_by(2).zip(raw[12..].chunks_exact(2)) {
            put(&mut map, offset, u16::from_be_bytes([word[0], word[1]]));
        }
        put(&mut map, AUDCTL, ADPCM_BUFFER_0);
        let audio = map.tick().audio.unwrap();
        out.fill([0; 2]);
        assert_eq!(map.decode(audio, &mut out), frames);
        assert!(out == expected, "map {byte:02x}");
    }
}

#[test]
fn a_direct_sector_decodes_from_chip_memory() {
    let (frames, out) = decoded(0x01, &mut reading());
    assert_eq!(frames, 2016);
    assert!(out[..112].iter().all(|&frame| frame == [1, 2]));
    assert!(out[112..].iter().all(|&frame| frame == [0, 0]));

    let (frames, out) = decoded(0x00, &mut reading());
    assert_eq!(frames, MAX_FRAMES);
    assert_eq!((out[27], out[28], out[56]), ([1, 1], [2, 2], [1, 1]));

    // 8-bit samples: 21h shifted right by 4.
    let (frames, out) = decoded(0x11, &mut reading());
    assert_eq!(frames, 1008);
    assert_eq!((out[55], out[56]), ([2, 2], [0, 0]));
}

#[test]
fn frames_match_the_sector_period() {
    // Level B stereo: 4 periods of 1/75 s at 37.8 kHz.
    let (frames, _) = decoded(0x01, &mut reading());
    let periods = usize::from(sector_periods(0x01));
    assert_eq!(frames * 75, periods * 37_800);
}

#[test]
fn a_map_start_clears_the_predictors() {
    let mut chip = reading();
    let mut raw = mode_2(1, 0, FORM_2_AUDIO, 0x01);
    raw[24..].fill(0x21);
    let Playback::Adpcm(audio) = deliver(&mut chip, &raw) else {
        panic!("the sector plays");
    };
    chip.decode(audio, &mut Box::new([[0; 2]; MAX_FRAMES]));
    let mut state = State::RESET;
    chip.save_scalars(&mut state);
    assert_ne!(state.predictors, State::RESET.predictors);
    put(&mut chip, AUDCTL, AUDCTL_PLAY | ADPCM_BUFFER_0);
    chip.save_scalars(&mut state);
    assert_eq!(state.predictors, State::RESET.predictors);
}

#[test]
fn abort_read_clears_reading_and_disc_audio_without_disturbing_xbuf_or_maps() {
    // Active seek aborted before first request.
    for error in [SectorError::NoDisc, SectorError::Unreadable] {
        let mut chip = Cdic::new();
        run(&mut chip, command::SEEK, 0x0002_0000);
        for _ in 0..3 {
            assert_eq!(chip.tick().request, None);
        }
        assert_eq!(chip.reading_kind(), Some(ReadKind::Mode1));
        assert!(!chip.abort_read(error));
        assert_eq!(chip.reading_kind(), None);
        assert_eq!(chip.peek(DBUF), 0);
        assert_eq!(chip.peek(XBUF), 0);
        assert!(!chip.interrupt());
        assert_eq!(chip.tick().request, None);
        // Recovery: a new command starts cleanly with full seek timing.
        run(&mut chip, command::READ_MODE_1, 0x0002_0500);
        assert_eq!(
            first_request(&mut chip),
            Some(SectorRequest {
                kind: ReadKind::Mode1,
                frame: 155,
            })
        );
    }

    // Active CD-DA aborted after one delivered sector: XBUF, buffer bit and
    // RAM stay intact, disc audio timer clears so AUDCTL reports finished.
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert_eq!(first_request(&mut chip).unwrap().kind, ReadKind::Cdda);
    assert_eq!(deliver(&mut chip, &mode_2(1, 0, DATA, 0)), Playback::Cdda);
    assert!(chip.abort_read(SectorError::NoDisc));
    assert_eq!(chip.reading_kind(), None);
    assert_eq!(chip.peek(DBUF), DBUF_BUFFER);
    assert_eq!(chip.peek(XBUF), FLAG);
    assert!(chip.interrupt());
    assert_eq!(chip.memory_word(DATA_BUFFER_1), 0x0002);
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), AUDCTL_FINISHED);
    assert_eq!(chip.tick().request, None);
    let mut saved = State::RESET;
    chip.save_scalars(&mut saved);
    assert_eq!(Cdic::validate(&saved, &()), Ok(()));

    // Active RAM sound map continues undisturbed when a concurrent data read
    // is aborted by lid open or an unreadable sector.
    let mut chip = Cdic::new();
    put(&mut chip, ADPCM_BUFFER_0 + 10, 0x0011);
    put(&mut chip, ADPCM_BUFFER_1 + 10, 0x0011);
    put(&mut chip, AUDCTL, AUDCTL_PLAY | ADPCM_BUFFER_0);
    assert!(chip.tick().audio.is_some());
    run(&mut chip, command::READ_MODE_2, 0x0002_0000);
    assert!(!chip.abort_read(SectorError::NoDisc));
    assert_eq!(chip.reading_kind(), None);
    assert_eq!(chip.peek(DBUF), 0);
    assert_ne!(chip.peek(AUDCTL) & AUDCTL_PLAYING, 0);
    assert_eq!(chip.tick().audio, None);
    let next = chip.tick().audio.expect("RAM map continues after abort");
    assert_eq!(next.address, ADPCM_BUFFER_1 + 12);
    assert_eq!(chip.read(ABUF), FLAG);

    // When the drive is already idle after a reset-mode read (quirk 15),
    // abort_read preserves DBUF_READING. After STOP during CD-DA, NoDisc
    // still clears the remaining disc audio timer.
    let mut chip = Cdic::new();
    run(&mut chip, command::RESET_MODE_1, 0x0002_0000);
    assert!(first_request(&mut chip).is_some());
    deliver(&mut chip, &mode_2(1, 0, DATA, 0));
    assert_eq!(chip.reading_kind(), None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert!(!chip.abort_read(SectorError::NoDisc));
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);

    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert!(first_request(&mut chip).is_some());
    assert_eq!(deliver(&mut chip, &mode_2(1, 0, DATA, 0)), Playback::Cdda);
    // Unreadable at end of disc stops the read but preserves quirk 17's
    // remaining busy countdown (tick decrements 2 -> 1, then 1 -> 0).
    assert!(chip.tick().request.is_some());
    assert!(chip.abort_read(SectorError::Unreadable));
    assert_eq!(chip.peek(DBUF), DBUF_BUFFER);
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), 0);
    assert_eq!(chip.tick().request, None);
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), AUDCTL_FINISHED);

    // After STOP while CD-DA is draining, NoDisc immediately clears the timer.
    let mut chip = Cdic::new();
    run(&mut chip, command::PLAY_CDDA, 0x0002_0000);
    assert!(first_request(&mut chip).is_some());
    assert_eq!(deliver(&mut chip, &mode_2(1, 0, DATA, 0)), Playback::Cdda);
    run(&mut chip, command::STOP, 0);
    assert_eq!(chip.reading_kind(), None);
    assert!(chip.abort_read(SectorError::NoDisc));
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    put(&mut chip, AUDCTL, AUDCTL_PLAYING);
    assert_eq!(chip.read(AUDCTL), AUDCTL_FINISHED);
}

#[test]
fn mode_one_and_form_one_audio_mismatches_stay_in_data_buffer_without_adpcm() {
    // Mode 1 sector during READ_MODE_2 whose payload bytes 20..23 mimic
    // Form 2 audio + END_OF_FILE must not split into ADPCM_BUFFER, play ADPCM,
    // or stop the drive.
    let mut chip = reading();
    let mut mode1 = mode_2(1, 0, FORM_2_AUDIO | END_OF_FILE, 0x11);
    mode1[15] = 1; // Mode 1
    assert_eq!(deliver(&mut chip, &mode1), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2), 0x0001);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0x0100);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_1 + 8), 0);
    assert_eq!(chip.read(XBUF), FLAG);
    assert_eq!(chip.tick().request.unwrap().frame, 151);

    // Mode 2 Form 1 sector with illegal AUDIO bit (0x04 without FORM_2) stays
    // in DATA_BUFFER with DBUF_AUDIO clear and never plays ADPCM.
    let form1_audio = mode_2(1, 0, 0x04, 0x11);
    assert_eq!(deliver(&mut chip, &form1_audio), Playback::None);
    assert_eq!(chip.peek(DBUF), DBUF_READING);
    assert_eq!(chip.memory_word(DATA_BUFFER_0 + 10), 0x0411);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_0 + 10), 0);
    assert_eq!(chip.read(XBUF), FLAG);
    assert_eq!(chip.tick().request.unwrap().frame, 152);

    // Following valid Mode 2 Form 2 audio sector still plays cleanly.
    let valid_audio = mode_2(1, 0, FORM_2_AUDIO, 0x11);
    assert!(matches!(
        deliver(&mut chip, &valid_audio),
        Playback::Adpcm(_)
    ));
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_AUDIO | DBUF_BUFFER);
}

#[test]
fn unsynced_audio_frames_during_mode_two_never_parse_subheader_or_eof() {
    let mut chip = reading();
    // Audio sample bytes happen to place mode=2 at byte 15 and
    // FORM_2 | AUDIO | END_OF_FILE at byte 22.
    let raw = mode_2(1, 0, FORM_2_AUDIO | END_OF_FILE, 0x11);
    chip.deliver_unsynced(Sector {
        raw: &raw,
        q: &Q,
        packs: None,
    });
    assert_eq!(chip.peek(DBUF), DBUF_READING | DBUF_BUFFER);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 8), 0x0100);
    assert_eq!(chip.memory_word(ADPCM_BUFFER_1 + 8), 0);
    assert_eq!(chip.memory_word(DATA_BUFFER_1 + 2340), u16::from(Q[0]));
    assert_eq!(chip.read(XBUF), FLAG);
    // Drive did NOT stop on the accidental END_OF_FILE bit.
    assert_eq!(chip.tick().request.unwrap().frame, 151);

    // Live reset command still stops after an unsynced delivery.
    put(&mut chip, CMD, u16::from(command::RESET_MODE_2));
    chip.deliver_unsynced(Sector {
        raw: &raw,
        q: &Q,
        packs: None,
    });
    assert_eq!(chip.read(XBUF), FLAG);
    assert_eq!(chip.tick().request, None);
    // Idle deliver_unsynced is ignored.
    chip.deliver_unsynced(Sector {
        raw: &raw,
        q: &Q,
        packs: None,
    });
    assert!(!chip.interrupt());
}
