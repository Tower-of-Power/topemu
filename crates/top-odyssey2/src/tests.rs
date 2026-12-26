// SPDX-License-Identifier: MPL-2.0
use crate::{
    cartridge::Board,
    chess::{
        CHESS_CONSOLE_ROM_LEN, CHESS_CONSOLE_ROM_SHA1, CHESS_CRYSTAL_HZ, CHESS_RAM_LEN,
        CHESS_ROM_LEN, CHESS_ROM_SHA1, ChessBoard,
    },
    controls::{ExternalRam, Joysticks, Key, Keyboard, stick},
    ports::{ReadTarget, WriteTarget, p1, read_target, write_target},
    profile::{CHARACTER_ROM_SHA1, Clock, Firmware, Model, VideoStandard},
    voice::{
        CARTRIDGE_SPEECH_LEN, CARTRIDGE_SPEECH_MAX_LEN, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1,
        VOICE_ROM_SHA1, VoiceBoard, VoiceRoms, t0,
    },
};
use top_sp0256::Sp0256;

/// Every enable of port 1 inactive.
const IDLE: u8 = p1::KEYBOARD_N | p1::VIDEO_N | p1::RAM_N;

#[test]
fn models_choose_their_standard_and_firmware() {
    let cases = [
        (Model::Odyssey2, VideoStandard::Ntsc, Firmware::Standard),
        (Model::VideopacG7000, VideoStandard::Pal, Firmware::Standard),
        (Model::PhilipsC52, VideoStandard::Pal, Firmware::C52),
        (
            Model::OdysseyBrazil,
            VideoStandard::PalM,
            Firmware::Standard,
        ),
    ];
    for (model, standard, firmware) in cases {
        assert_eq!(model.video_standard(), standard);
        assert_eq!(model.firmware(), firmware);
    }
    assert_eq!(Model::OdysseyBrazil.clock(), Clock::NTSC);
    assert_eq!(Model::PhilipsC52.clock(), Clock::C52);
    let is_sha1 = |s: &str| {
        s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    for (i, firmware) in Firmware::ALL.iter().enumerate() {
        assert!(is_sha1(firmware.sha1()), "{firmware:?}");
        for other in &Firmware::ALL[i + 1..] {
            assert_ne!(firmware.sha1(), other.sha1(), "{firmware:?} == {other:?}");
        }
    }
    for digest in [CHARACTER_ROM_SHA1, VOICE_INTERNAL_SHA1, VOICE_ROM_SHA1] {
        assert!(is_sha1(digest), "{digest}");
    }
}

#[test]
fn frame_rates_come_out_at_60_and_50_hz() {
    for (clock, rate) in [(Clock::NTSC, 59), (Clock::PAL, 49)] {
        let per_second = clock.ticks_per_second_numerator / clock.ticks_per_second_denominator;
        // 59.8 Hz and 49.7 Hz.
        assert_eq!(per_second / u64::from(clock.frame()), rate);
    }
}

#[test]
fn external_access_decode() {
    let video = IDLE & !p1::VIDEO_N;
    let ram = IDLE & !p1::RAM_N;
    let both = video & ram;
    let cases = [
        (IDLE, ReadTarget::None, WriteTarget::None),
        (video, ReadTarget::Video, WriteTarget::Video),
        (ram, ReadTarget::Ram, WriteTarget::Ram),
        (both, ReadTarget::Both, WriteTarget::Both),
        (IDLE | p1::COPY, ReadTarget::None, WriteTarget::None),
        (video | p1::COPY, ReadTarget::None, WriteTarget::Video),
        (ram | p1::COPY, ReadTarget::Ram, WriteTarget::None),
        // Copy mode proper: read RAM, write the video chip.
        (both | p1::COPY, ReadTarget::Ram, WriteTarget::Video),
    ];
    for (port1, read, write) in cases {
        assert_eq!(read_target(port1), read, "{port1:#04x}");
        assert_eq!(write_target(port1), write, "{port1:#04x}");
    }
}

#[test]
fn keyboard_encodes_row_and_column() {
    let scan = IDLE & !p1::KEYBOARD_N;
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.port2_pins(scan, 0), 0xff);
    for key in [
        Key::Digit0,
        Key::Digit9,
        Key::T,
        Key::K,
        Key::Period,
        Key::Enter,
    ] {
        keyboard.set_key(key, true);
        assert!(keyboard.pressed(key));
        let pins = keyboard.port2_pins(scan, key.row());
        assert_eq!(pins & 0x10, 0, "{key:?} is down");
        assert_eq!(pins >> 5, 7 - key.column(), "{key:?}");
        assert_eq!(pins & 0x0f, 0x0f);
        // Another row, and a disabled scanner, see nothing.
        assert_eq!(keyboard.port2_pins(scan, (key.row() + 1) % 6), 0xff);
        assert_eq!(keyboard.port2_pins(IDLE, key.row()), 0xff);
        keyboard.set_key(key, false);
        assert_eq!(keyboard, Keyboard::new());
    }
    // Two keys of a row: the higher column wins.
    keyboard.set_key(Key::Digit1, true);
    keyboard.set_key(Key::Digit4, true);
    assert_eq!(keyboard.port2_pins(scan, 0) >> 5, 3);
    // Rows 6 and 7 do not exist.
    keyboard.set_key(Key::Digit6, true);
    assert_eq!(keyboard.port2_pins(scan, 6), 0xff);
}

#[test]
fn joysticks_answer_on_their_row() {
    let scan = IDLE & !p1::KEYBOARD_N;
    let mut sticks = Joysticks::new();
    sticks.set(0, stick::UP | stick::BUTTON);
    sticks.set(1, stick::LEFT);
    // No third joystick: ignored.
    sticks.set(2, stick::MASK);
    assert_eq!(sticks.bus(scan, 0), Some(0xee));
    assert_eq!(sticks.bus(scan, 1), Some(0xf7));
    assert_eq!(sticks.bus(scan, 2), None);
    assert_eq!(sticks.bus(IDLE, 1), None);
}

#[test]
fn external_ram_covers_the_lower_half() {
    let mut ram = ExternalRam::new();
    assert!(ram.write(0x7f, 0xa5));
    assert_eq!(ram.read(0x7f), Some(0xa5));
    assert_eq!(ram.read(0x00), Some(0));
    assert!(!ram.write(0x80, 1));
    assert_eq!(ram.read(0x80), None);
}

/// Port 1 after reset: every line high.
const RESET: u8 = 0xff;

/// The dump offset of every program address in the cartridge area, by a
/// second description of each board: chunks of 1 KiB at `$400`, `$800`
/// and `$C00`, as KiB numbers of the dump.
fn check(board: Board, len: usize, port1: u8, latch: u8, chunks: [usize; 3]) {
    for address in 0..0x1000_u16 {
        let expected = usize::from(address >> 10)
            .checked_sub(1)
            .map(|chunk| chunks[chunk] * 0x400 + usize::from(address & 0x3ff));
        assert_eq!(
            board.offset(len, port1, latch, address),
            expected,
            "{board:?} {len:#x} port 1 {port1:#04x} latch {latch:#04x} at {address:#05x}"
        );
        // The program counter has 12 bits.
        assert_eq!(board.offset(len, port1, latch, address | 0x1000), expected);
        assert!(expected.is_none_or(|offset| offset < len));
    }
}

#[test]
fn boards_are_chosen_by_length() {
    for len in 0..=0x8000 {
        let expected = match len {
            0x800 | 0x1000 | 0x2000 => Some(Board::Standard),
            0xc00 | 0x1800 => Some(Board::DecodesA10),
            0x3000 | 0x4000 => Some(Board::Latched),
            _ => None,
        };
        assert_eq!(Board::from_len(len), expected);
        assert!(expected.is_none_or(|board| board.accepts(len)));
    }
    assert_eq!(Board::Standard.offset(0x1800, 0, 0, 0x400), None);
}

#[test]
fn standard_board_ignores_a10() {
    // `$C00` mirrors `$800`; short dumps ignore the upper select bits.
    for select in 0..4_u8 {
        let port1 = 0xfc | select;
        let select = usize::from(select);
        check(Board::Standard, 0x800, port1, 0, [0, 1, 1]);
        let two = 2 * (select % 2);
        check(Board::Standard, 0x1000, port1, 0, [two, two + 1, two + 1]);
        let four = 2 * select;
        check(
            Board::Standard,
            0x2000,
            port1,
            0,
            [four, four + 1, four + 1],
        );
    }
}

#[test]
fn a10_board_maps_three_kilobytes_in_a_row() {
    for select in 0..4_u8 {
        let port1 = 0xfc | select;
        let select = usize::from(select);
        for (banks, lengths) in [
            (1, (0xc00, 0x1000)),
            (2, (0x1800, 0x2000)),
            (4, (0x3000, 0x4000)),
        ] {
            let first = 3 * (select % banks);
            let map = [first, first + 1, first + 2];
            check(Board::DecodesA10, lengths.0, port1, 0, map);
            let first = 4 * (select % banks);
            let map = [first + 1, first + 2, first + 3];
            check(Board::DecodesA10Padded, lengths.1, port1, 0, map);
        }
    }
}

#[test]
fn data_readable_board_answers_data_reads() {
    let board = Board::DataReadable;
    for port1 in [RESET, RESET & !p1::BANK_MASK] {
        check(board, 0x1000, port1, 0xff, [1, 2, 3]);
    }
    assert_eq!(board.data_offset(RESET, 0xf3, 0x45), Some(0x345));
    assert_eq!(
        board.data_offset(RESET & !p1::BANK0, 0x0f, 0xff),
        Some(0xfff)
    );
    assert_eq!(board.data_offset(RESET & !p1::BANK1, 0x0f, 0xff), None);
    assert_eq!(Board::Standard.data_offset(RESET, 0, 0), None);
}

#[test]
fn latched_board_follows_port_1_bit_0() {
    let board = Board::Latched;
    let on = RESET & !p1::BANK0;
    for (len, last) in [(0x2000, 6), (0x3000, 10), (0x4000, 14)] {
        // The latch is off after reset: the last bank shows.
        check(board, len, RESET, 0, [last, last + 1, last + 1]);
    }
    for latch in 0..=0xff_u8 {
        let bank = usize::from(latch);
        let map = |first| [first, first + 1, first + 1];
        check(board, 0x2000, on, latch, map(bank % 4 * 2));
        check(board, 0x4000, on, latch, map(bank % 8 * 2));
        let first = [0, 2, 0, 2, 4, 6, 8, 10][bank % 8];
        check(board, 0x3000, on, latch, map(first));
    }
}

#[test]
fn a_bank_holds_every_offset_the_program_sees() {
    for (board, len) in [
        (Board::Standard, 0x1000),
        (Board::DecodesA10, 0x1800),
        (Board::DecodesA10Padded, 0x4000),
        (Board::DataReadable, 0x1000),
        (Board::Latched, 0x3000),
    ] {
        assert!(board.accepts(len));
        for select in 0..4 {
            for latch in 0..8 {
                let port1 = RESET & !3 | select;
                let bank = board.bank(len, port1, latch);
                assert!((bank + 1) * board.bank_len() <= len);
                for address in (0x400..0x1000).step_by(0x55) {
                    let offset = board.offset(len, port1, latch, address);
                    assert_eq!(offset, board.offset_in(bank, address));
                    assert!(offset.is_none_or(|offset| offset / board.bank_len() == bank));
                }
            }
        }
    }
    assert_eq!(Board::Standard.offset_in(1, 0x3ff), None);
}

#[test]
fn latch_takes_writes_outside_the_ram() {
    let selected = RESET & !p1::RAM_N & !p1::COPY;
    assert!(Board::Latched.loads_latch(selected, 0x80));
    assert!(Board::Latched.loads_latch(selected, 0xff));
    assert!(!Board::Latched.loads_latch(selected, 0x7f));
    assert!(!Board::Latched.loads_latch(selected | p1::RAM_N, 0x80));
    assert!(!Board::Latched.loads_latch(selected | p1::COPY, 0x80));
    assert!(!Board::Standard.loads_latch(selected, 0x80));
}

/// Only the RAM selected, which opens the strobe of the slot.
const VOICE: u8 = p1::VIDEO_N | p1::KEYBOARD_N;

#[test]
fn the_voice_takes_phrases_outside_the_reset() {
    let mut board = VoiceBoard::POWER_ON;
    let mut speech = Sp0256::COLD;
    for (port1, address) in [
        (VOICE | p1::RAM_N, 0x85),
        (VOICE | p1::COPY, 0x85),
        (VOICE, 0x7f),
    ] {
        board.write(&mut speech, port1, address, 0x20);
        assert!(!t0(&speech), "{port1:02x} {address:02x}");
    }
    // The first address of the strobe, with the video chip selected too.
    board.write(&mut speech, VOICE & !p1::VIDEO_N, 0x80, 0x20);
    assert!(t0(&speech));
    board.write(&mut speech, VOICE, 0x86, 0x00);
    assert!(board.held() && !t0(&speech) && speech.standby());
    board.write(&mut speech, VOICE, 0x86, 0xff);
    assert!(!board.held() && speech.standby());
    board.write(&mut speech, VOICE, 0x86, 0xff);
    assert!(t0(&speech));
    assert!(board.validate().is_ok());
}

#[test]
fn a_phrase_can_jump_to_the_speech_roms_outside_the_processor() {
    // Instructions as the stream sends them, first bit lowest: the page
    // register, the jump with address bits 11 to 8, address bits 7 to 0.
    // Branch addresses arrive highest bit first.
    let page = |page: u8| (page << 4).reverse_bits();
    let jump = 0xe0;
    let mut internal = [0; VOICE_INTERNAL_LEN];
    internal[0x0a..0x0d].copy_from_slice(&[page(4), jump, 0x12_u8.reverse_bits()]);
    internal[0x0e..0x11].copy_from_slice(&[page(8), jump, 0x34_u8.reverse_bits()]);
    // A loud tone for one period, and the end of the phrase. Opcode 7 loads
    // the amplitude and the period.
    let mut module = [0; 0x20];
    module[0x12..0x15].copy_from_slice(&[0x71, 0x3f, 0x00]);
    let mut cartridge = [0; 0x40];
    cartridge[0x34..0x37].copy_from_slice(&[0x71, 0x3f, 0x00]);
    for (address, base) in [(0x85, 0x4012), (0x87, 0x8034)] {
        let mut board = VoiceBoard::POWER_ON;
        let mut speech = Sp0256::COLD;
        board.write(&mut speech, VOICE, address, 0x20);
        let roms = VoiceRoms {
            internal: &internal,
            module: &module,
            cartridge: &cartridge,
        };
        assert!(!speech.ready());
        let first = board.sample(&mut speech, roms);
        assert!(speech.ready() && !speech.standby());
        assert_ne!(first, 0);
        let reached = board.position().address;
        assert!((base..base + 4).contains(&reached), "{reached:04x}");
        for _ in 0..200 {
            board.sample(&mut speech, roms);
        }
        assert!(speech.standby());
        assert_eq!(board.sample(&mut speech, roms), 0);
    }
}

#[test]
fn an_empty_speech_address_reads_zero() {
    let roms = VoiceRoms {
        internal: &[1; VOICE_INTERNAL_LEN],
        module: &[2; 4],
        cartridge: &[],
    };
    for (address, byte) in [
        (0x0fff, 0),
        (0x1000, 1),
        (0x17ff, 1),
        (0x1800, 0),
        (0x4003, 2),
        (0x4004, 0),
        (0x8000, 0),
        (0xffff, 0),
    ] {
        assert_eq!(roms.byte(address), byte, "{address:04x}");
    }
}

#[test]
fn a_cartridge_speech_rom_ends_at_its_length() {
    static FULL: [u8; CARTRIDGE_SPEECH_MAX_LEN] = [5; CARTRIDGE_SPEECH_MAX_LEN];
    let mut cartridge = [3; CARTRIDGE_SPEECH_LEN];
    cartridge[CARTRIDGE_SPEECH_LEN - 1] = 4;
    let roms = VoiceRoms {
        internal: &[],
        module: &[],
        cartridge: &cartridge,
    };
    for (address, byte) in [
        (0x7fff, 0),
        (0x8000, 3),
        (0xbffe, 3),
        (0xbfff, 4),
        (0xc000, 0),
        (0xffff, 0),
    ] {
        assert_eq!(roms.byte(address), byte, "{address:04x}");
    }
    let roms = VoiceRoms {
        internal: &[],
        module: &[],
        cartridge: &FULL,
    };
    assert_eq!(roms.byte(0x7fff), 0);
    assert_eq!(roms.byte(0x8000), 5);
    assert_eq!(roms.byte(0xffff), 5);
}

#[test]
fn chess_constants_and_digests_are_well_formed() {
    assert_eq!(CHESS_CONSOLE_ROM_LEN, 0x800);
    assert_eq!(CHESS_ROM_LEN, 0x2000);
    assert_eq!(CHESS_RAM_LEN, 0x800);
    assert_eq!(CHESS_CRYSTAL_HZ, 4_433_619);
    let is_sha1 = |s: &str| {
        s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    assert!(is_sha1(CHESS_CONSOLE_ROM_SHA1));
    assert!(is_sha1(CHESS_ROM_SHA1));
    assert_ne!(CHESS_CONSOLE_ROM_SHA1, CHESS_ROM_SHA1);
}

#[test]
fn chess_latches_gate_on_port1_and_address_bits() {
    let open = RESET & !(p1::BANK0 | p1::RAM_N | p1::COPY);
    let mut board = ChessBoard::POWER_ON;
    assert_eq!(board.to_console(), 0);
    assert_eq!(board.to_chess(), 0);
    assert!(!board.reset_held());

    // Console writes to the module require BANK0=0, RAM_N=0, COPY=0, and A7=1.
    assert!(!board.console_write(open | p1::BANK0, 0x80, 0x11));
    assert!(!board.console_write(open | p1::RAM_N, 0x80, 0x22));
    assert!(!board.console_write(open | p1::COPY, 0x80, 0x33));
    assert!(!board.console_write(open, 0x7f, 0x44));
    assert_eq!(board.io_read(), 0);

    assert!(board.console_write(open, 0x80, 0x5a));
    assert_eq!(board.to_chess(), 0x5a);
    assert_eq!(board.io_read(), 0x5a);
    assert!(board.console_write(open, 0xff, 0xc3));
    assert_eq!(board.io_read(), 0xc3);

    // Module writes are read back on any console address with A7 and A5 set.
    board.io_write(0x9e);
    assert_eq!(board.to_console(), 0x9e);
    assert_eq!(board.console_read(open | p1::BANK0, 0xa0), None);
    assert_eq!(board.console_read(open | p1::RAM_N, 0xa0), None);
    assert_eq!(board.console_read(open, 0x80), None);
    assert_eq!(board.console_read(open, 0x20), None);
    // Copy mode does not block console reads from the cartridge slot.
    assert_eq!(board.console_read(open | p1::COPY, 0xa0), Some(0x9e));
    assert_eq!(board.console_read(open, 0xff), Some(0x9e));
    assert!(board.validate().is_ok());
}

#[test]
fn chess_reset_line_tracks_port1_bit1_without_clearing_latches() {
    let open = RESET & !(p1::BANK0 | p1::RAM_N | p1::COPY);
    let mut board = ChessBoard::POWER_ON;
    assert!(board.console_write(open, 0x80, 0x42));
    board.io_write(0x84);

    assert!(board.write_p1(open & !p1::BANK1));
    assert!(board.reset_held());
    assert_eq!(board.to_chess(), 0x42);
    assert_eq!(board.to_console(), 0x84);

    assert!(!board.write_p1(open | p1::BANK1));
    assert!(!board.reset_held());
    assert_eq!(board.to_chess(), 0x42);
    assert_eq!(board.to_console(), 0x84);
}

#[test]
fn chess_memory_map_decodes_rom_and_mirrored_ram() {
    let mut rom = [0x11; CHESS_ROM_LEN];
    rom[0] = 0x31;
    rom[CHESS_ROM_LEN - 1] = 0x76;
    let mut ram = [0; CHESS_RAM_LEN];

    assert_eq!(ChessBoard::mem_read(&rom, &ram, 0x0000), 0x31);
    assert_eq!(ChessBoard::mem_read(&rom, &ram, 0x1fff), 0x76);
    assert_eq!(ChessBoard::mem_read(&rom, &ram, 0x2000), 0xff);
    assert_eq!(ChessBoard::mem_read(&rom, &ram, 0xdfff), 0xff);

    // Writes to ROM and unmapped regions are ignored.
    assert!(!ChessBoard::mem_write(&mut ram, 0x0000, 0xaa));
    assert!(!ChessBoard::mem_write(&mut ram, 0x2000, 0xaa));
    assert!(!ChessBoard::mem_write(&mut ram, 0xdfff, 0xaa));

    // RAM spans $E000-$E7FF and mirrors across $E800-$FFFF.
    assert!(ChessBoard::mem_write(&mut ram, 0xe010, 0x42));
    assert_eq!(ram[0x10], 0x42);
    for mirror in [0xe010_u16, 0xe810, 0xf010, 0xf810] {
        assert_eq!(ChessBoard::mem_read(&rom, &ram, mirror), 0x42);
    }
    assert!(ChessBoard::mem_write(&mut ram, 0xffff, 0x99));
    assert_eq!(ram[0x7ff], 0x99);
    assert_eq!(ChessBoard::mem_read(&rom, &ram, 0xe7ff), 0x99);
}

#[test]
fn chess_console_rom_uses_standard_2k_mapping() {
    for select in 0..4_u8 {
        let port1 = 0xfc | select;
        check(Board::Standard, CHESS_CONSOLE_ROM_LEN, port1, 0, [0, 1, 1]);
    }
}
