// SPDX-License-Identifier: MPL-2.0
use top_state::{Pod, Put, StateError, Stateful};

use crate::{
    CHARACTER_ROM_LEN, CharacterRom, I8244, LAST_PICTURE_LINE, Model, Register, Registers, Y_HOLD,
    collision, control, decode, sound, status,
};

/// Character shapes made for these tests: byte n of the ROM is n, so a
/// row shows which address it came from. The leftmost dot is bit 7.
fn chip(model: Model) -> I8244 {
    let mut rom = [0; CHARACTER_ROM_LEN];
    for (byte, value) in rom.iter_mut().zip((0..=u8::MAX).cycle()) {
        *byte = value;
    }
    I8244::new(model, CharacterRom(rom))
}

/// Advances to a position, at least one half dot.
fn run_to(chip: &mut I8244, line: u16, half_dot: u16) -> Option<u8> {
    loop {
        let colour = chip.half_clock();
        if (chip.registers().line, chip.registers().half_dot) == (line, half_dot) {
            return colour;
        }
    }
}

/// The half dots of a line that show `colour`, as first and past-last.
fn extent(chip: &mut I8244, line: u16, colour: u8) -> Option<(u16, u16)> {
    let previous = line.checked_sub(1).unwrap();
    let last = chip.model().half_dots() - 1;
    if (chip.registers().line, chip.registers().half_dot) != (previous, last) {
        run_to(chip, previous, last);
    }
    let mut extent = None;
    for half_dot in 0..=last {
        if chip.half_clock() == Some(colour) {
            let (first, _) = extent.unwrap_or((half_dot, 0));
            extent = Some((first, half_dot + 1));
        }
    }
    extent
}

fn write_all(chip: &mut I8244, writes: &[(u8, u8)]) {
    for &(address, data) in writes {
        chip.write(address, data);
    }
}

#[test]
fn decode_follows_the_register_map() {
    let cases = [
        (
            0x07,
            Register::Sprite {
                sprite: 1,
                field: 3,
            },
        ),
        (
            0x3f,
            Register::Character {
                character: 11,
                field: 3,
            },
        ),
        (
            0x5a,
            Register::Quad {
                quad: 1,
                character: 2,
                field: 2,
            },
        ),
        // Y and X of a quad exist once.
        (
            0x59,
            Register::Quad {
                quad: 1,
                character: 0,
                field: 1,
            },
        ),
        (0x9f, Register::SpriteShape { sprite: 3, row: 7 }),
        (0xa0, Register::Control),
        (0xa1, Register::Status),
        (0xb2, Register::Collision),
        (0xa3, Register::Colour),
        (0xa4, Register::BeamY),
        (0xb5, Register::BeamX),
        (0xa6, Register::Unmapped),
        (0xa7, Register::SoundShift(0)),
        (0xa9, Register::SoundShift(2)),
        (0xaa, Register::SoundControl),
        (0xc8, Register::GridHorizontal(8)),
        (0xc9, Register::Unmapped),
        (0xd8, Register::GridHorizontalNinth(8)),
        (0xe9, Register::GridVertical(9)),
        (0xea, Register::Unmapped),
        (0xf0, Register::Unmapped),
    ];
    for (address, register) in cases {
        assert_eq!(decode(address), register, "{address:#04x}");
    }
}

#[test]
fn enabled_objects_are_locked() {
    let mut chip = chip(Model::I8244);
    for (address, lock) in [
        (0x00, control::FOREGROUND),
        (0x10, control::FOREGROUND),
        (0x40, control::FOREGROUND),
        (0xc0, control::GRID),
        (0xe0, control::GRID),
    ] {
        chip.write(0xa0, 0);
        chip.write(address, 0x12);
        chip.write(0xa0, lock);
        chip.write(address, 0x34);
        assert_eq!(chip.read(address), 0, "{address:#04x} locked");
        // The other enable bit does not lock it.
        chip.write(0xa0, lock ^ (control::FOREGROUND | control::GRID));
        assert_eq!(chip.read(address), 0x12, "{address:#04x} kept");
        chip.write(address, 0x56);
        assert_eq!(chip.read(address), 0x56, "{address:#04x} open");
    }
    // Sprite shapes and the control registers are never locked.
    chip.write(0xa0, control::FOREGROUND | control::GRID);
    chip.write(0x80, 0x77);
    chip.write(0xaa, 0x0f);
    assert_eq!((chip.read(0x80), chip.read(0xaa)), (0x77, 0x0f));
}

#[test]
fn absent_bits_read_back_as_zero() {
    let mut chip = chip(Model::I8244);
    for address in 0..=0xff {
        // `$B0` mirrors the control register, which would lock the rest.
        if address & 0xef != 0xa0 {
            chip.write(address, 0xff);
        }
    }
    for (address, value) in [
        (0x00, 0xff),
        (0x02, 0),
        (0x03, 0),
        (0x10, 0xfe),
        (0x12, 0xff),
        (0x13, 0x0f),
        (0x40, 0xfe),
        (0x4f, 0x0f),
        (0xa3, 0),
        (0xa7, 0),
        (0xaa, 0xbf),
        (0xc0, 0xff),
        (0xc9, 0),
        (0xd0, 0x01),
        (0xe9, 0xff),
        (0xf0, 0),
    ] {
        assert_eq!(chip.read(address), value, "{address:#04x}");
    }
}

#[test]
fn a_frame_has_the_reference_raster() {
    for (model, half_dots, lines, blank_end) in [
        (Model::I8244, 455_u16, 263, 0),
        (Model::I8245, 456, 313, 312),
    ] {
        let mut chip = chip(model);
        run_to(&mut chip, 100, 0);
        let mut falling = 0;
        let mut blank = 0_u32;
        let mut started = None;
        let mut ended = None;
        let mut previous = chip.signals();
        for _ in 0..u32::from(half_dots) * lines {
            chip.half_clock();
            let signals = chip.signals();
            let at = (chip.registers().line, chip.registers().half_dot);
            falling += u32::from(previous.t1 && !signals.t1);
            blank += u32::from(signals.vblank);
            if signals.vblank && !previous.vblank {
                started = Some(at);
            }
            if previous.vblank && !signals.vblank {
                ended = Some(at);
            }
            previous = signals;
        }
        assert_eq!((chip.registers().line, chip.registers().half_dot), (100, 0));
        assert_eq!(started, Some((LAST_PICTURE_LINE, 365)));
        assert_eq!(ended, Some((blank_end, 366)));
        // One count per line from the end of vertical blank to its start.
        assert_eq!(falling, if blank_end == 0 { 242 } else { 243 });
        let blank_lines = if blank_end == 0 { 21 } else { 70 };
        assert_eq!(blank, blank_lines * u32::from(half_dots) + 1);
    }
}

#[test]
fn vertical_blank_interrupt_is_acknowledged_by_the_status_register() {
    let mut chip = chip(Model::I8244);
    run_to(&mut chip, 242, 364);
    assert!(!chip.signals().int_low);
    chip.half_clock();
    assert!(chip.signals().int_low && chip.signals().vblank);
    // Looking does not acknowledge.
    assert_ne!(chip.peek(0xa1) & status::VBLANK, 0);
    assert!(chip.signals().int_low);
    assert_ne!(chip.read(0xa1) & status::VBLANK, 0);
    assert!(!chip.signals().int_low);
    assert_eq!(chip.read(0xa1) & status::VBLANK, 0);
}

#[test]
fn the_line_interrupt_bit_has_no_effect() {
    let mut chip = chip(Model::I8244);
    chip.write(0xa0, control::LINE_INTERRUPT);
    run_to(&mut chip, 200, 0);
    assert!(!chip.signals().int_low);
}

#[test]
fn status_marks_the_right_part_of_picture_lines() {
    let mut chip = chip(Model::I8244);
    for (half_dot, active) in [(224, 0), (225, 1), (412, 1), (413, 0)] {
        run_to(&mut chip, 100, half_dot);
        assert_eq!(chip.peek(0xa1) & status::ACTIVE, active, "{half_dot}");
    }
    run_to(&mut chip, 250, 300);
    assert_eq!(chip.peek(0xa1) & status::ACTIVE, 0);
}

#[test]
fn beam_registers_follow_and_latch() {
    let mut chip = chip(Model::I8244);
    chip.write(0xa0, control::BEAM_FOLLOW);
    run_to(&mut chip, 5, 0x41);
    assert_eq!((chip.read(0xa5), chip.read(0xa4)), (0x20, 5));
    chip.write(0xa0, 0);
    // Y advances between X = $CE and $CF.
    run_to(&mut chip, 8, 412);
    assert_eq!((chip.read(0xa5), chip.read(0xa4)), (0x20, 5));
    chip.write(0xa0, control::BEAM_FOLLOW);
    assert_eq!((chip.read(0xa5), chip.read(0xa4)), (0xce, 8));
    chip.half_clock();
    assert_eq!(chip.read(0xa4), 9);
    // It holds its last value until vertical blank ends, then is 0.
    run_to(&mut chip, 246, 412);
    assert_eq!(chip.read(0xa4), 0xf6);
    chip.half_clock();
    assert_eq!(chip.read(0xa4), Y_HOLD);
    run_to(&mut chip, 0, 365);
    assert_eq!(chip.read(0xa4), Y_HOLD);
    chip.half_clock();
    assert_eq!(chip.read(0xa4), 0);
}

#[test]
fn background_and_grid_swap_red_and_blue() {
    let mut chip = chip(Model::I8244);
    // Background blue (b3), grid red (b2) and bright (b6).
    write_all(
        &mut chip,
        &[(0xa3, 0x4c), (0xe0, 0x01), (0xa0, control::GRID)],
    );
    assert_eq!(run_to(&mut chip, 30, 0), Some(0x04));
    assert_eq!(run_to(&mut chip, 30, 26), Some(0x09));
    assert_eq!(run_to(&mut chip, 30, 400), None);
    assert_eq!(run_to(&mut chip, 250, 0), None);
}

#[test]
fn grid_segments_dots_and_fill() {
    let grid = 0x07;
    let mut chip = chip(Model::I8244);
    // Column 1, horizontal lines 0 and 8; vertical line 9, row 7.
    write_all(
        &mut chip,
        &[(0xa3, 0x07), (0xc1, 0x01), (0xd1, 0x01), (0xe9, 0x80)],
    );
    chip.write(0xa0, control::GRID);
    let segment = Some((2 * 29, 2 * 47));
    let vertical = Some((2 * 157, 2 * 159));
    for (line, expected) in [
        (23, None),
        (24, segment),
        (26, segment),
        (27, None),
        (191, None),
        (192, vertical),
        (215, vertical),
        (216, segment),
        (218, segment),
        (219, None),
    ] {
        assert_eq!(extent(&mut chip, line, grid), expected, "line {line}");
    }
    chip.write(0xa0, control::GRID | control::GRID_FILL);
    assert_eq!(extent(&mut chip, 200, grid), Some((2 * 157, 2 * 173)));
    // Dots at all ten vertical lines, on the first line of the grid.
    chip.write(0xa0, control::GRID | control::DOT_GRID);
    assert_eq!(extent(&mut chip, 48, grid), Some((2 * 13, 2 * 159)));
    assert_eq!(extent(&mut chip, 51, grid), None);
}

#[test]
fn sprite_sizes_and_shifts() {
    let mut chip = chip(Model::I8244);
    // Sprite 1 at X 40, Y 50, blue, solid shape.
    write_all(&mut chip, &[(0x04, 50), (0x05, 40)]);
    for row in 0..8 {
        chip.write(0x88 + row, 0xff);
    }
    let blue = 0x0c;
    let left = 2 * 45;
    // Attributes, line, expected first half dot and width in half dots.
    for (attributes, line, expected) in [
        (0x20, 49, None),
        (0x20, 50, Some((left, 16))),
        (0x20, 65, Some((left, 16))),
        (0x20, 66, None),
        (0x21, 50, Some((left + 1, 16))),
        (0x22, 51, Some((left + 1, 16))),
        (0x22, 52, Some((left, 16))),
        (0x23, 50, Some((left, 16))),
        (0x23, 52, Some((left + 1, 16))),
        (0x24, 81, Some((left, 32))),
        (0x24, 82, None),
        (0x25, 50, Some((left + 2, 32))),
        (0x26, 54, Some((left, 32))),
    ] {
        chip.write(0xa0, 0);
        chip.write(0x06, attributes);
        chip.write(0xa0, control::FOREGROUND);
        let found = extent(&mut chip, line, blue).map(|(first, end)| (first, end - first));
        assert_eq!(found, expected, "{attributes:#04x} line {line}");
    }
}

#[test]
fn sprite_shape_bit_0_is_leftmost() {
    let mut chip = chip(Model::I8244);
    write_all(&mut chip, &[(0x00, 50), (0x02, 0x08), (0x80, 0x01)]);
    chip.write(0xa0, control::FOREGROUND);
    assert_eq!(extent(&mut chip, 50, 0x09), Some((10, 12)));
}

#[test]
fn characters_take_their_rows_from_the_pointer() {
    let mut chip = chip(Model::I8244);
    // Character 2 at Y 40, X 10, red. The program stores 8 × 5 − 40 / 2.
    write_all(
        &mut chip,
        &[(0x18, 40), (0x19, 10), (0x1a, 20), (0x1b, 0x02)],
    );
    chip.write(0xa0, control::FOREGROUND);
    let red = 0x09;
    let left = 2 * 15;
    // The ROM byte is its address, 40 + row; bit 7 is the leftmost dot.
    // 40 = %0010_1000, 41 = %0010_1001.
    assert_eq!(extent(&mut chip, 39, red), None);
    assert_eq!(extent(&mut chip, 40, red), Some((left + 4, left + 10)));
    assert_eq!(extent(&mut chip, 41, red), Some((left + 4, left + 10)));
    assert_eq!(extent(&mut chip, 42, red), Some((left + 4, left + 16)));
    // Seven rows of two lines.
    assert_eq!(extent(&mut chip, 52, red), Some((left + 4, left + 14)));
    assert_eq!(extent(&mut chip, 54, red), None);
    // The same pointer one row lower starts a row later in the shape and
    // is one row shorter.
    chip.write(0xa0, 0);
    chip.write(0x18, 42);
    chip.write(0xa0, control::FOREGROUND);
    assert_eq!(extent(&mut chip, 42, red), Some((left + 4, left + 16)));
    assert_eq!(extent(&mut chip, 54, red), None);
}

#[test]
fn high_characters_are_missing_on_the_8244_only() {
    for (model, shown) in [(Model::I8244, false), (Model::I8245, true)] {
        let mut chip = chip(model);
        write_all(&mut chip, &[(0x10, 12), (0x12, 0xff - 6), (0x13, 0x02)]);
        chip.write(0xa0, control::FOREGROUND);
        assert_eq!(extent(&mut chip, 13, 0x09).is_some(), shown);
    }
}

#[test]
fn quads_share_position_and_height() {
    let mut chip = chip(Model::I8244);
    // Quad 0 at Y 40, X 20. All characters show ROM byte $FF on their
    // first row; the fourth, blue, ends after it.
    write_all(&mut chip, &[(0x40, 40), (0x41, 20)]);
    for (character, colour) in [(0, 0x02), (1, 0x04), (2, 0x06), (3, 0x08)] {
        chip.write(0x42 + 4 * character, 0xff - 20);
        chip.write(0x43 + 4 * character, colour);
    }
    chip.write(0xa0, control::FOREGROUND);
    for (number, colour) in [(0, 0x09), (1, 0x0a), (2, 0x0b), (3, 0x0c)] {
        let left = 2 * (25 + 16 * number);
        assert_eq!(extent(&mut chip, 40, colour), Some((left, left + 16)));
    }
    // 7 - ((20 + 235) & 7) = 0, which means eight rows.
    assert!(extent(&mut chip, 54, 0x09).is_some());
    assert_eq!(extent(&mut chip, 56, 0x09), None);
    // A fourth pointer one lower gives one row to all four.
    chip.write(0xa0, 0);
    chip.write(0x4e, 0xff - 21);
    chip.write(0xa0, control::FOREGROUND);
    assert_eq!(extent(&mut chip, 42, 0x09), None);
}

#[test]
fn overlapping_characters_set_the_status_bit() {
    let mut chip = chip(Model::I8244);
    // Characters 0 (red) and 1 (green), 4 dots apart, solid first row.
    write_all(
        &mut chip,
        &[
            (0x10, 40),
            (0x11, 20),
            (0x12, 0xff - 20),
            (0x13, 0x02),
            (0x14, 40),
            (0x15, 24),
            (0x16, 0xff - 20),
            (0x17, 0x04),
        ],
    );
    chip.write(0xa0, control::FOREGROUND);
    // The higher number stays in front.
    assert_eq!(run_to(&mut chip, 40, 2 * 28), Some(0x09));
    assert_eq!(chip.peek(0xa1) & status::CHARACTER_OVERLAP, 0);
    assert_eq!(run_to(&mut chip, 40, 2 * 29), Some(0x0a));
    assert_ne!(chip.read(0xa1) & status::CHARACTER_OVERLAP, 0);
    assert_eq!(chip.read(0xa1) & status::CHARACTER_OVERLAP, 0);
}

/// Places one solid object of each class so that the named ones overlap
/// on line 72, dots 61 and 62.
fn crowd(objects: u8) -> I8244 {
    let mut chip = chip(Model::I8244);
    for sprite in 0..4 {
        if objects >> sprite & 1 != 0 {
            write_all(&mut chip, &[(4 * sprite, 72), (4 * sprite + 1, 56)]);
            chip.write(0x80 + 8 * sprite, 0x03);
        }
    }
    if objects & collision::VERTICAL_GRID != 0 {
        chip.write(0xe3, 0x04);
    }
    if objects & collision::HORIZONTAL_GRID != 0 {
        chip.write(0xc3, 0x04);
    }
    if objects & collision::CHARACTERS != 0 {
        write_all(&mut chip, &[(0x10, 72), (0x11, 56), (0x12, 0xff - 36)]);
    }
    chip.write(0xa0, control::FOREGROUND | control::GRID);
    chip
}

#[test]
fn every_pair_of_classes_collides_except_grid_with_grid() {
    let classes = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x80];
    let grid = collision::VERTICAL_GRID | collision::HORIZONTAL_GRID;
    for a in classes {
        for b in classes {
            if a == b {
                continue;
            }
            let mut chip = crowd(a | b);
            chip.write(0xa2, a);
            run_to(&mut chip, 100, 0);
            // The mask selects a; the result names what a met.
            let expected = if a | b == grid { 0 } else { b };
            assert_eq!(chip.read(0xa2), expected, "{a:#04x} with {b:#04x}");
            // Reading cleared it, and nothing meets below line 100.
            assert_eq!(chip.read(0xa2), 0);
        }
    }
}

#[test]
fn collisions_need_the_mask_and_the_enable_bits() {
    let mut chip = crowd(0x03);
    run_to(&mut chip, 100, 0);
    assert_eq!(chip.read(0xa2), 0);
    let mut chip = crowd(0x03);
    chip.write(0xa2, 0xff);
    chip.write(0xa0, 0);
    run_to(&mut chip, 100, 0);
    assert_eq!(chip.read(0xa2), 0);
    // With both selected, both report.
    let mut chip = crowd(0x03);
    chip.write(0xa2, 0xff);
    run_to(&mut chip, 100, 0);
    assert_eq!(chip.read(0xa2), 0x03);
}

#[test]
fn a_character_meets_its_left_neighbour() {
    // The sprite ends on dot 62, the character starts on dot 63.
    for (x, expected) in [(58, 0x01), (59, 0)] {
        let mut chip = crowd(0x01);
        chip.write(0xa0, 0);
        write_all(&mut chip, &[(0x10, 72), (0x11, x), (0x12, 0xff - 36)]);
        write_all(&mut chip, &[(0xa2, 0x80), (0xa0, control::FOREGROUND)]);
        run_to(&mut chip, 100, 0);
        assert_eq!(chip.read(0xa2), expected, "X {x}");
    }
}

#[test]
fn sprite_0_is_in_front() {
    let mut chip = crowd(0xb3);
    chip.write(0xa0, 0);
    write_all(&mut chip, &[(0x02, 0x08), (0x06, 0x10), (0x13, 0x08)]);
    chip.write(0xa0, control::FOREGROUND | control::GRID);
    assert_eq!(run_to(&mut chip, 72, 2 * 61), Some(0x09));
    // Past the two sprite dots the character covers the grid.
    assert_eq!(run_to(&mut chip, 72, 2 * 63), Some(0x0c));
}

#[test]
fn sound_shifts_at_both_rates_and_recirculates() {
    let mut chip = chip(Model::I8244);
    chip.write(0xa9, 0x01);
    chip.write(0xaa, sound::ENABLE | 0x0a);
    // The write is seen at the first line; the prescaler asks at line 15,
    // the sixteenth start of horizontal blank.
    run_to(&mut chip, 15, 365);
    assert_eq!(chip.registers().sound_shift, 1);
    assert_eq!(chip.signals().sound, 0);
    chip.half_clock();
    assert_eq!(chip.registers().sound_shift, 0x80_0000);
    assert_eq!(chip.signals().sound, 0x0a);
    chip.write(0xaa, sound::ENABLE | sound::FAST | 0x0a);
    run_to(&mut chip, 19, 366);
    assert_eq!(chip.registers().sound_shift, 0x40_0000);
    assert_eq!(chip.signals().sound, 0);
    // A write in the line before holds the shift back one line.
    run_to(&mut chip, 23, 0);
    chip.write(0xa9, 0x02);
    run_to(&mut chip, 23, 366);
    assert_eq!(chip.registers().sound_shift, 0x40_0002);
    run_to(&mut chip, 24, 366);
    assert_eq!(chip.registers().sound_shift, 0x20_0001);
}

#[test]
fn noise_mixes_bits_0_and_5() {
    // Bits before a shift, and the register after it.
    for (before, after) in [
        (0x00_0001, 0x80_8000),
        (0x00_0020, 0x80_8010),
        (0x00_0021, 0x00_0010),
        // The old bit 16 would arrive at bit 15; the generator owns it.
        (0x01_0000, 0x00_0000),
    ] {
        let mut chip = chip(Model::I8244);
        let [low, middle, high, _] = u32::to_le_bytes(before);
        write_all(&mut chip, &[(0xa7, high), (0xa8, middle), (0xa9, low)]);
        chip.write(0xaa, sound::ENABLE | sound::NOISE);
        run_to(&mut chip, 15, 366);
        assert_eq!(chip.registers().sound_shift, after, "{before:#08x}");
    }
}

#[test]
fn sound_service_is_due_after_24_shifts() {
    for (enable, expected) in [(0, false), (control::SOUND_INTERRUPT, true)] {
        let mut chip = chip(Model::I8245);
        write_all(&mut chip, &[(0xa9, 1), (0xa0, enable), (0xaa, sound::FAST)]);
        // Shifts at lines 3, 7, … 95.
        run_to(&mut chip, 95, 365);
        assert!(!chip.signals().int_low);
        chip.half_clock();
        assert_eq!(chip.signals().int_low, expected);
        assert_eq!(chip.read(0xa1) & status::SOUND != 0, expected);
        assert!(!chip.signals().int_low);
        assert_eq!(chip.registers().sound_shift, 1);
    }
}

/// A byte sink for the state codec.
struct Sink {
    bytes: [u8; 1024],
    len: usize,
}

impl Put for Sink {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

#[test]
fn state_round_trips_and_continues_identically() {
    let mut chip = chip(Model::I8245);
    for address in 0..=0xff {
        if address != 0xa0 {
            chip.write(address, address.wrapping_mul(37));
        }
    }
    chip.write(0xa0, 0xee);
    // In the middle of a line with objects.
    run_to(&mut chip, 90, 123);
    let saved = *chip.registers();
    let mut sink = Sink {
        bytes: [0; 1024],
        len: 0,
    };
    saved.put(&mut sink);
    assert_eq!(sink.len, Registers::WIRE_LEN);
    let mut loaded = Registers::power_on(Model::I8245);
    loaded.get(&mut &sink.bytes[..sink.len]).unwrap();
    assert_eq!(loaded, saved);
    let mut other = self::chip(Model::I8245);
    other.restore(&loaded).unwrap();
    for _ in 0..150_000 {
        assert_eq!(other.half_clock(), chip.half_clock());
        assert_eq!(other.signals(), chip.signals());
    }
    assert_eq!(other.registers(), chip.registers());
}

#[test]
fn validate_rejects_impossible_states() {
    let good = Registers::power_on(Model::I8244);
    assert_eq!(I8244::validate(&good, &Model::I8244), Ok(()));
    assert_eq!(
        I8244::validate(&good, &Model::I8245),
        Err(StateError::Identity)
    );
    for state in [
        Registers {
            half_dot: 455,
            ..good
        },
        Registers { line: 263, ..good },
        Registers {
            sound_shift: 0x0100_0000,
            ..good
        },
        Registers {
            sound_shifts: 24,
            ..good
        },
        Registers {
            status: 0x01,
            ..good
        },
    ] {
        assert_eq!(
            I8244::validate(&state, &Model::I8244),
            Err(StateError::InvalidScalar)
        );
    }
}

// Single-source (MAME), note 13. CX is independent of the display priority.
#[test]
fn cx_reports_both_collision_directions_and_a_separate_interrupt() {
    for (mask, expected) in [(0, 0), (1, 0x40), (0x40, 1), (0x41, 0x41)] {
        let mut chip = crowd(1);
        chip.write(0xa2, mask);
        run_to(&mut chip, 72, 122);
        chip.assert_cx();
        assert_eq!(chip.read(0xa2), expected);
        assert_eq!(chip.read(0xa2), 0);
        assert!(!chip.signals().int_low);
        chip.write(0xa0, control::FOREGROUND | control::EXTERNAL);
        chip.half_clock();
        chip.assert_cx();
        assert!(chip.signals().int_low);
        assert!(I8244::validate(chip.registers(), &chip.model()).is_ok());
        assert_ne!(chip.read(0xa1) & status::EXTERNAL_OVERLAP, 0);
        assert!(!chip.signals().int_low);
        assert_eq!(chip.read(0xa1) & status::EXTERNAL_OVERLAP, 0);
        run_to(&mut chip, 72, 300);
        chip.assert_cx();
        assert!(!chip.signals().int_low);
    }
}
