// SPDX-License-Identifier: MPL-2.0
use crate::{
    cartridge::Board,
    controls::{ExternalRam, Joysticks, Key, Keyboard, stick},
    ports::{ReadTarget, WriteTarget, p1, read_target, write_target},
    profile::{Clock, Firmware, Model, VideoStandard},
};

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
    for firmware in [Firmware::Standard, Firmware::C52] {
        assert_eq!(firmware.sha1().len(), 40);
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

#[test]
fn boards_are_chosen_by_length() {
    for len in [0x800, 0x1000, 0x2000] {
        assert_eq!(Board::from_len(len), Some(Board::Standard));
    }
    for len in [0xc00, 0x1800, 0x3000] {
        assert_eq!(Board::from_len(len), Some(Board::DecodesA10));
    }
    for len in [0, 0x400, 0x801, 0x4000] {
        assert_eq!(Board::from_len(len), None);
    }
}

#[test]
fn standard_board_ignores_a10() {
    let board = Board::Standard;
    assert_eq!(board.offset(0x800, 0, 0x3ff), None);
    assert_eq!(board.offset(0x800, 0, 0x400), Some(0x000));
    assert_eq!(board.offset(0x800, 0, 0x7ff), Some(0x3ff));
    assert_eq!(board.offset(0x800, 0, 0x800), Some(0x400));
    // $C00 mirrors $800.
    assert_eq!(board.offset(0x800, 0, 0xc12), Some(0x412));
    assert_eq!(board.offset(0x2000, 3, 0x400), Some(0x1800));
    // A dump with two banks ignores the upper select bit.
    assert_eq!(board.offset(0x1000, 3, 0x400), Some(0x800));
    assert_eq!(board.offset(0x800, 3, 0x400), Some(0));
}

#[test]
fn a10_board_maps_three_kilobytes_in_a_row() {
    let board = Board::DecodesA10;
    for address in 0x400..0x1000 {
        assert_eq!(
            board.offset(0xc00, 0, address),
            Some(usize::from(address) - 0x400)
        );
    }
    assert_eq!(board.offset(0x1800, 1, 0x400), Some(0xc00));
    assert_eq!(board.offset(0x400, 0, 0x400), None);
    let padded = Board::DecodesA10Padded;
    assert_eq!(padded.offset(0x4000, 2, 0x400), Some(0x2400));
    assert_eq!(padded.offset(0x4000, 3, 0xfff), Some(0x3fff));
}
