// SPDX-License-Identifier: MPL-2.0
//! Deterministic, media-free unit, rendering and savestate tests for
//! `top-ef934x`.
//!
//! Behavioural expectations in `reference_contract` are tagged as
//! `single-source (MAME)` per `docs/process/CLEAN-ROOM.md`, matching pinned
//! commit `43299ee947b34307404b8c726a19cefd1357d1ad`.

extern crate std;

use std::collections::BTreeMap;
use std::vec;
use std::vec::Vec;

use top_state::{Put, StateError, Stateful, file};

use crate::{
    CHAR_HEIGHT, CHUNK, DISPLAY_WIDTH, Ef934x, ExtendedMemory, HEIGHT_50HZ, HEIGHT_60HZ,
    NoExtendedMemory, PAGE_RAM_LEN, Registers, RenderError, SERVICE_ROW, VERSION, attr, cmd, delim,
    m, page_addr, pixel, r, status, y0,
};

/// Simple deterministic map backing extended character memory tests.
#[derive(Default)]
struct MapExRam(BTreeMap<u32, u8>);

impl ExtendedMemory for MapExRam {
    fn read(&self, addr: u32) -> u8 {
        self.0.get(&addr).copied().unwrap_or(0xff)
    }

    fn write(&mut self, addr: u32, data: u8) {
        self.0.insert(addr, data);
    }
}

struct VecBuf(Vec<u8>);

impl Put for VecBuf {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn send_cmd(chip: &mut Ef934x, arg: u8, opcode: u8) {
    let mut ex = NoExtendedMemory;
    chip.write(true, false, arg, &mut ex);
    chip.write(true, true, opcode, &mut ex);
}

fn set_cursor(chip: &mut Ef934x, x: u8, y: u8) {
    send_cmd(chip, x, cmd::LOAD_X);
    send_cmd(chip, y, cmd::LOAD_Y);
}

fn write_cell(chip: &mut Ef934x, x: u8, y: u8, attr_byte: u8, code_byte: u8) {
    let mut ex = NoExtendedMemory;
    send_cmd(chip, m::WRITE, cmd::LOAD_M);
    set_cursor(chip, x, y);
    chip.write(false, false, attr_byte, &mut ex);
    chip.write(false, true, code_byte, &mut ex);
}

fn synth_charset() -> crate::CharacterRom {
    let mut data = [0u8; crate::CHARACTER_ROM_LEN];
    // Alphanumeric glyph 0x01: alternating horizontal stripe pattern per slice.
    for slice in 0..CHAR_HEIGHT {
        let s = u8::try_from(slice).unwrap();
        data[CHAR_HEIGHT + slice] = if s % 2 == 0 { 0b0101_0101 } else { 0b1010_1010 };
    }
    // Alphanumeric glyph 0x02: both endpoint bits set (leftmost bit 0 and rightmost bit 7).
    for slice in 0..CHAR_HEIGHT {
        data[2 * CHAR_HEIGHT + slice] = 0b1000_0001;
    }
    // Alphanumeric glyph 0x03: distinct pattern per slice (bit `s` set, or `0xF0` on s >= 8).
    for slice in 0..CHAR_HEIGHT {
        data[3 * CHAR_HEIGHT + slice] = if slice < 5 { 0x0f } else { 0xf0 };
    }
    // Alphanumeric glyph 0x04: encodes its exact slice index in the byte.
    for slice in 0..CHAR_HEIGHT {
        data[4 * CHAR_HEIGHT + slice] = u8::try_from(slice).unwrap();
    }
    // Semigraphic glyph 0x81 (index 129): solid 0xCC.
    for slice in 0..CHAR_HEIGHT {
        data[129 * CHAR_HEIGHT + slice] = 0xcc;
    }
    crate::CharacterRom(data)
}

#[test]
fn power_on_and_reset_are_deterministic_zero() {
    let mut chip = Ef934x::new();
    send_cmd(&mut chip, 0x12, cmd::LOAD_X);
    send_cmd(&mut chip, 0x07, cmd::LOAD_Y);
    send_cmd(&mut chip, 0x25, cmd::LOAD_Y0);
    send_cmd(&mut chip, r::DISPLAY_ENABLE | r::MODE_50HZ, cmd::LOAD_R);
    write_cell(&mut chip, 2, 3, 0x15, 0x41);
    assert_ne!(chip.registers(), &Registers::POWER_ON);

    chip.reset();
    assert_eq!(chip.registers(), &Registers::POWER_ON);
    assert_eq!(chip.visible_height(), HEIGHT_60HZ);
}

/// Tests whose exact expected behaviour is `single-source (MAME)`.
mod reference_contract {
    use super::*;

    #[test]
    fn page_addr_matches_fixed_vectors_and_has_no_collisions() {
        let mut seen = [false; PAGE_RAM_LEN];
        for y in 0..24u8 {
            for x in 0..40u8 {
                let addr = page_addr(x, y);
                assert!(addr < PAGE_RAM_LEN);
                assert!(!seen[addr], "collision at ({x}, {y}) -> {addr:#x}");
                seen[addr] = true;
            }
        }
        for x in 0..40u8 {
            let addr = page_addr(x, SERVICE_ROW);
            assert!(addr < PAGE_RAM_LEN);
            assert!(!seen[addr], "service collision at ({x}, 31) -> {addr:#x}");
            seen[addr] = true;
        }
        assert_eq!(seen.iter().filter(|&&b| b).count(), 1000);

        // Fixed boundary vectors: columns 31/32, row groups 7/8 and 15/16, service row aliases.
        for (x, y, expected) in [
            (0, 0, 0x000),
            (31, 0, 0x01f),
            (32, 0, 0x300),
            (39, 7, 0x3e7),
            (31, 7, 0x0ff),
            (32, 8, 0x308),
            (39, 15, 0x3ef),
            (32, 16, 0x310),
            (39, 23, 0x3f7),
            (0, 31, 0x318),
            (7, 31, 0x31f),
            (8, 31, 0x338),
            (39, 31, 0x39f),
            (0, 24, 0x318),
        ] {
            assert_eq!(page_addr(x, y), expected, "({x}, {y})");
        }
    }

    #[test]
    fn command_register_interface_cursor_wrap_and_mailbox_latency() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let mut ex = NoExtendedMemory;

        send_cmd(&mut chip, 0x1f | 0x20, cmd::LOAD_Y);
        assert_eq!(chip.registers().y, 0x1f);

        send_cmd(&mut chip, 0x3f | 0x40, cmd::LOAD_X);
        assert_eq!(chip.registers().x, 0x3f);

        send_cmd(&mut chip, 0xff, cmd::LOAD_Y0);
        assert_eq!(chip.registers().y0, y0::VALID_MASK);

        send_cmd(&mut chip, 0xaa, cmd::LOAD_M);
        assert_eq!(chip.registers().m, 0xaa);

        send_cmd(&mut chip, r::DISPLAY_ENABLE | r::MODE_50HZ, cmd::LOAD_R);
        assert_eq!(chip.visible_height(), HEIGHT_50HZ);

        // Begin row sets X = 0 and Y = TA & 0x1F.
        send_cmd(&mut chip, 0x33, cmd::BEGIN_ROW);
        assert_eq!((chip.registers().x, chip.registers().y), (0, 0x13));

        // Unassigned opcode 0xE0 is a no-op.
        send_cmd(&mut chip, 0x55, cmd::NOP);
        assert_eq!((chip.registers().x, chip.registers().y), (0, 0x13));

        // Status reads return 0 (not busy) and command B reads return 0.
        assert_eq!(chip.read(true, false, &charset, &ex) & status::BUSY, 0);
        assert_eq!(chip.read(true, true, &charset, &ex), 0);

        // Wrapping boundaries: 40, 48, 56, 64.
        for (start_x, start_y, end_y) in [
            (39u8, 5u8, 6u8),
            (39, 23, 0),
            (47, 1, 2),
            (55, 2, 3),
            (63, 31, 0),
        ] {
            set_cursor(&mut chip, start_x, start_y);
            send_cmd(&mut chip, 0, cmd::INC_CURSOR);
            assert_eq!((chip.registers().x, chip.registers().y), (0, end_y));
        }

        // Write cell A=0x12, B=0x34 at (10, 2) with increment.
        send_cmd(&mut chip, m::WRITE_INC, cmd::LOAD_M);
        set_cursor(&mut chip, 10, 2);
        chip.write(false, false, 0x12, &mut ex);
        chip.write(false, true, 0x34, &mut ex);
        assert_eq!((chip.registers().x, chip.registers().y), (11, 2));

        // Intervening command writes overwrite TB: LOAD_M (0x80), LOAD_X (0x40), LOAD_Y (0x20).
        send_cmd(&mut chip, m::READ_INC, cmd::LOAD_M);
        set_cursor(&mut chip, 10, 2);
        let first_tb = chip.read(false, true, &charset, &ex);
        assert_eq!(first_tb, cmd::LOAD_Y);
        assert_eq!(chip.read(false, false, &charset, &ex), 0x12);
        assert_eq!((chip.registers().x, chip.registers().y), (11, 2));

        // Next data-mode TB read returns the previously fetched B byte (0x34).
        let second_tb = chip.read(false, true, &charset, &ex);
        assert_eq!(second_tb, 0x34);
    }

    #[test]
    fn slice_read_and_write_for_internal_rom_and_extended_memory() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let mut ex = MapExRam::default();

        // Internal alphanumeric character 0x01 at (0, 0).
        write_cell(&mut chip, 0, 0, 0x07, 0x01);
        send_cmd(&mut chip, m::READ_SLICE, cmd::LOAD_M);
        set_cursor(&mut chip, 0, 0);
        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.read(false, false, &charset, &ex), 0b0101_0101);
        assert_eq!(chip.registers().m & m::SLICE_MASK, 1);

        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.read(false, false, &charset, &ex), 0b1010_1010);
        assert_eq!(chip.registers().m & m::SLICE_MASK, 2);

        // Slice counter wraps modulo 10; explicit 9 -> 0 wrap plus slices 10..=15.
        send_cmd(&mut chip, m::READ_SLICE | 9, cmd::LOAD_M);
        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.registers().m & m::SLICE_MASK, 0);
        for slice in 10u8..=15u8 {
            send_cmd(&mut chip, m::READ_SLICE | slice, cmd::LOAD_M);
            let _ = chip.read(false, true, &charset, &ex);
            assert_eq!(chip.read(false, false, &charset, &ex), 0xff);
            let expected_next = (slice + 1) % 10;
            assert_eq!(chip.registers().m & m::SLICE_MASK, expected_next);
        }

        // Attr bit 7 selects semigraphic half of internal ROM on slice read.
        write_cell(&mut chip, 1, 0, attr::GRAPHICS | 0x07, 0x01);
        send_cmd(&mut chip, m::READ_SLICE, cmd::LOAD_M);
        set_cursor(&mut chip, 1, 0);
        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.read(false, false, &charset, &ex), 0xcc);

        // User-defined character >= 0xA0 routes through extended memory:
        // independently computed address (0x03 << 12) | (0xA5 << 4) | 4 == 0x03A54.
        write_cell(&mut chip, 2, 0, 0x03, 0xa5);
        send_cmd(&mut chip, m::WRITE_SLICE | 4, cmd::LOAD_M);
        set_cursor(&mut chip, 2, 0);
        chip.write(false, false, 0x69, &mut ex);
        chip.write(false, true, 0, &mut ex);
        assert_eq!(ex.read(0x03a54), 0x69);
        assert_eq!(chip.registers().m & m::SLICE_MASK, 5);

        send_cmd(&mut chip, m::READ_SLICE | 4, cmd::LOAD_M);
        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.read(false, false, &charset, &ex), 0x69);

        // Extended memory slice 12 passes low 4 bits (0x03A5C) and wraps NT to 3.
        send_cmd(&mut chip, m::WRITE_SLICE | 0x0c, cmd::LOAD_M);
        chip.write(false, false, 0x5a, &mut ex);
        chip.write(false, true, 0, &mut ex);
        assert_eq!(ex.read(0x03a5c), 0x5a);
        assert_eq!(chip.registers().m & m::SLICE_MASK, 3);

        // Codes in 0x80..0x9F neither hit internal ROM nor extended RAM.
        write_cell(&mut chip, 3, 0, 0x03, 0x85);
        send_cmd(&mut chip, m::WRITE_SLICE | 2, cmd::LOAD_M);
        set_cursor(&mut chip, 3, 0);
        chip.write(false, false, 0xaa, &mut ex);
        chip.write(false, true, 0, &mut ex);
        assert!(!ex.0.contains_key(&0x03852));
        send_cmd(&mut chip, m::READ_SLICE | 2, cmd::LOAD_M);
        let _ = chip.read(false, true, &charset, &ex);
        assert_eq!(chip.read(false, false, &charset, &ex), 0xff);
    }

    #[test]
    fn render_display_disable_and_service_row() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut line = [0xeeu8; DISPLAY_WIDTH];

        // Display disabled: all zero including raw I bit.
        chip.render_scanline(0, &mut line, &charset, &ex);
        assert!(line.iter().all(|&px| px == 0));

        // Enabled without service row: lines 0..10 output 0x08 (black with I = 1).
        send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
        chip.render_scanline(0, &mut line, &charset, &ex);
        assert!(line.iter().all(|&px| px == pixel::INCRUSTATION));

        // Enable service row and draw glyph 0x01 in red (fg=1, steady).
        send_cmd(&mut chip, r::DISPLAY_ENABLE | r::SERVICE_ROW, cmd::LOAD_R);
        write_cell(&mut chip, 0, SERVICE_ROW, attr::STEADY | 0x01, 0x01);
        chip.render_scanline(0, &mut line, &charset, &ex);
        for (i, &px) in line.iter().enumerate().take(8) {
            let expected = u8::from(i % 2 == 0) | pixel::INCRUSTATION;
            assert_eq!(px, expected, "pixel {i}");
        }

        // Past visible height in 60 Hz mode (line 210) outputs 0x00.
        chip.render_scanline(HEIGHT_60HZ, &mut line, &charset, &ex);
        assert!(line.iter().all(|&px| px == 0));
    }

    #[test]
    fn render_delimiters_conceal_box_underline_graphics_and_illegal() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut line = [0u8; DISPLAY_WIDTH];

        send_cmd(
            &mut chip,
            r::DISPLAY_ENABLE | r::CONCEAL | r::BOXING,
            cmd::LOAD_R,
        );
        // Column 0: delimiter leaving box and enabling underline (fg=2 green, bg=4 blue).
        write_cell(
            &mut chip,
            0,
            0,
            0x42,
            delim::TAG | delim::UNBOX | delim::UNDERLINE,
        );
        // Column 1: alphanumeric glyph 0x00 (blank) underlined on slice 9 (fg=3 yellow).
        write_cell(&mut chip, 1, 0, attr::STEADY | 0x03, 0x00);
        // Column 2: delimiter enabling conceal (leaves box clear).
        write_cell(
            &mut chip,
            2,
            0,
            0x01,
            delim::TAG | delim::UNBOX | delim::CONCEAL,
        );
        // Column 3: concealed character emits black with raw I = 1.
        write_cell(&mut chip, 3, 0, attr::STEADY | 0x07, 0x01);
        // Column 4: delimiter entering box (UNBOX = 0).
        write_cell(&mut chip, 4, 0, 0x00, delim::TAG);
        // Column 5: boxed character emits 0x00 (raw I = 0).
        write_cell(&mut chip, 5, 0, attr::STEADY | 0x07, 0x01);

        chip.render_scanline(19, &mut line, &charset, &ex);
        assert!(line[0..8].iter().all(|&px| px == 0));
        assert!(
            line[8..16]
                .iter()
                .all(|&px| px == (0x03 | pixel::INCRUSTATION))
        );
        assert!(line[24..32].iter().all(|&px| px == pixel::INCRUSTATION));
        assert!(line[40..48].iter().all(|&px| px == 0));

        // Semigraphic mode uses fg and bg from attr byte (fg=5, bg=2, glyph 0x81 = 0xCC).
        // Illegal graphic code 0x85 emits solid previous/current foreground (0xFF) without
        // altering serial state.
        send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
        write_cell(&mut chip, 0, 1, attr::GRAPHICS | 0x25, 0x01);
        write_cell(&mut chip, 1, 1, attr::GRAPHICS | 0x16, 0x85);
        chip.render_scanline(20, &mut line, &charset, &ex);
        for (i, &px) in line.iter().enumerate().take(8) {
            let expected = if (0xccu8 >> i) & 1 != 0 { 5 } else { 2 } | pixel::INCRUSTATION;
            assert_eq!(px, expected, "semigraphic pixel {i}");
        }
        assert!(
            line[8..16]
                .iter()
                .all(|&px| px == (5 | pixel::INCRUSTATION))
        );
    }

    #[test]
    fn render_double_width_both_halves_and_delimiter_interruption() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut line = [0u8; DISPLAY_WIDTH];

        send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
        // Glyph 0x02 has bit 0 (leftmost) and bit 7 (rightmost) set: 0b1000_0001.
        // Doubled across two columns -> pixels 0,1 lit in col 0 and pixels 14,15 lit in col 1.
        write_cell(
            &mut chip,
            0,
            0,
            attr::STEADY | attr::DOUBLE_WIDTH | 0x01,
            0x02,
        );
        write_cell(
            &mut chip,
            1,
            0,
            attr::STEADY | attr::DOUBLE_WIDTH | 0x01,
            0x02,
        );
        // Column 2 starts a double-width pair, column 3 interrupts with a delimiter,
        // so column 4 starts a fresh pair (not right half of col 2).
        write_cell(
            &mut chip,
            2,
            0,
            attr::STEADY | attr::DOUBLE_WIDTH | 0x03,
            0x02,
        );
        write_cell(&mut chip, 3, 0, 0x02, delim::TAG | delim::UNBOX);
        write_cell(
            &mut chip,
            4,
            0,
            attr::STEADY | attr::DOUBLE_WIDTH | 0x04,
            0x02,
        );

        chip.render_scanline(10, &mut line, &charset, &ex);
        let red = 0x01 | pixel::INCRUSTATION;
        let off = pixel::INCRUSTATION;
        assert_eq!(line[0], red);
        assert_eq!(line[1], red);
        assert!(line[2..14].iter().all(|&px| px == off));
        assert_eq!(line[14], red);
        assert_eq!(line[15], red);

        // Col 4 must draw left half (pixels 32, 33 lit in blue) rather than right half (38, 39).
        let blue = 0x04 | pixel::INCRUSTATION;
        assert_eq!(line[32], blue);
        assert_eq!(line[33], blue);
        assert_eq!(line[38], off);
        assert_eq!(line[39], off);
    }

    #[test]
    fn render_double_height_sequence_mixed_rows_and_zoom() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut line = [0u8; DISPLAY_WIDTH];

        send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
        // Glyph 0x04 encodes its slice index in the byte.
        write_cell(
            &mut chip,
            0,
            0,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );
        write_cell(
            &mut chip,
            0,
            1,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );
        // Row 2 has no double-height cell; it must clear h_parity at the end of row 2.
        write_cell(&mut chip, 0, 2, attr::STEADY | 0x01, 0x04);

        let expected_top = [0u8, 0, 0, 1, 1, 2, 2, 3, 3, 4];
        for (i, &want) in expected_top.iter().enumerate() {
            let vpos = 10 + u16::try_from(i).unwrap();
            chip.render_scanline(vpos, &mut line, &charset, &ex);
            let got = decode_byte(&line[0..8]);
            assert_eq!(got, want, "top row vpos {vpos}");
        }
        assert!(chip.registers().h_parity);

        let expected_bot = [4u8, 5, 5, 6, 6, 7, 7, 8, 8, 9];
        for (i, &want) in expected_bot.iter().enumerate() {
            let vpos = 20 + u16::try_from(i).unwrap();
            chip.render_scanline(vpos, &mut line, &charset, &ex);
            let got = decode_byte(&line[0..8]);
            assert_eq!(got, want, "bottom row vpos {vpos}");
        }
        assert!(!chip.registers().h_parity);

        // Toggle parity to true, then run a non-DH row to confirm it clears back to false.
        for vpos in 10..20u16 {
            chip.render_scanline(vpos, &mut line, &charset, &ex);
        }
        assert!(chip.registers().h_parity);
        for vpos in 30..40u16 {
            chip.render_scanline(vpos, &mut line, &charset, &ex);
        }
        assert!(!chip.registers().h_parity);

        // Combined 2x zoom: slice 9 repeats at vpos 28 (even, no toggle) and 29 (odd, toggles).
        send_cmd(&mut chip, y0::ZOOM_2X, cmd::LOAD_Y0);
        chip.render_scanline(0, &mut line, &charset, &ex);
        for vpos in 10..29u16 {
            chip.render_scanline(vpos, &mut line, &charset, &ex);
        }
        assert!(!chip.registers().h_parity);
        chip.render_scanline(29, &mut line, &charset, &ex);
        assert!(chip.registers().h_parity);
    }

    #[test]
    fn render_invert_steady_graphics_cursor_and_blink_boundaries() {
        let mut chip = Ef934x::new();
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut line = [0u8; DISPLAY_WIDTH];

        send_cmd(
            &mut chip,
            r::DISPLAY_ENABLE | r::BLINK | r::CURSOR,
            cmd::LOAD_R,
        );
        send_cmd(&mut chip, 5 | y0::ZOOM_2X, cmd::LOAD_Y0);
        // Col 0: non-steady normal alpha (0x01 = 0x55 on slice 0).
        write_cell(&mut chip, 0, 5, 0x04, 0x01);
        // Col 1: inverted non-steady alpha (0x01 = 0x55 on slice 0; flashes in opposite phase).
        write_cell(&mut chip, 1, 5, attr::INVERT | 0x02, 0x01);
        // Col 2: steady graphics cell (never blinks).
        write_cell(&mut chip, 2, 5, attr::GRAPHICS | attr::STEADY | 0x13, 0x01);
        // Col 3: cursor on inverted blank cell.
        set_cursor(&mut chip, 3, 5);
        write_cell(&mut chip, 3, 5, attr::STEADY | attr::INVERT | 0x06, 0x00);

        // With blink = false: col 0 visible, col 1 blanks+inverts to solid fg (2|I),
        // col 2 sets persistent bg = 1, and cursor cancels invert on col 3 -> inherited bg (1|I).
        chip.render_scanline(10, &mut line, &charset, &ex);
        assert_eq!(line[0], 0x04 | pixel::INCRUSTATION);
        assert_eq!(line[1], pixel::INCRUSTATION);
        assert!(
            line[8..16]
                .iter()
                .all(|&px| px == (0x02 | pixel::INCRUSTATION))
        );
        assert!(
            line[24..32]
                .iter()
                .all(|&px| px == (1 | pixel::INCRUSTATION))
        );

        // Zoom 2x repeats slice 0 identically on scanline 11.
        let line10 = line;
        chip.render_scanline(11, &mut line, &charset, &ex);
        assert_eq!(line, line10);

        // 31 frames in 60 Hz mode must NOT have toggled blink yet.
        for _ in 0..31 {
            chip.tick_frame();
        }
        assert!(!chip.registers().blink);
        chip.tick_frame();
        assert!(chip.registers().blink);

        // With blink = true: col 0 blanks, col 1 inverts 0x55 -> 0xAA (even=I, odd=2|I),
        // col 2 steady graphics stays visible, col 3 cursor inverts blank -> solid fg (6|I).
        chip.render_scanline(10, &mut line, &charset, &ex);
        assert!(line[0..8].iter().all(|&px| px == pixel::INCRUSTATION));
        assert_eq!(line[8], pixel::INCRUSTATION);
        assert_eq!(line[9], 0x02 | pixel::INCRUSTATION);
        assert_eq!(line[16], 1 | pixel::INCRUSTATION);
        assert_eq!(line[18], 3 | pixel::INCRUSTATION);
        assert!(
            line[24..32]
                .iter()
                .all(|&px| px == (0x06 | pixel::INCRUSTATION))
        );

        // In 50 Hz mode, blink toggles on frame 24 (not 23).
        send_cmd(
            &mut chip,
            r::DISPLAY_ENABLE | r::MODE_50HZ | r::BLINK,
            cmd::LOAD_R,
        );
        let before = chip.registers().blink;
        for _ in 0..23 {
            chip.tick_frame();
        }
        assert_eq!(chip.registers().blink, before);
        chip.tick_frame();
        assert_eq!(chip.registers().blink, !before);
    }

    #[test]
    fn render_field_validates_bounds_and_matches_scanline_output() {
        let charset = synth_charset();
        let ex = NoExtendedMemory;

        for mode_50hz in [false, true] {
            let mut a = Ef934x::new();
            let mut b = Ef934x::new();
            let r_val =
                r::DISPLAY_ENABLE | r::SERVICE_ROW | if mode_50hz { r::MODE_50HZ } else { 0 };
            for chip in [&mut a, &mut b] {
                send_cmd(chip, r_val, cmd::LOAD_R);
                write_cell(chip, 0, SERVICE_ROW, attr::STEADY | 0x01, 0x01);
                write_cell(chip, 0, 0, attr::STEADY | attr::DOUBLE_HEIGHT | 0x01, 0x04);
                write_cell(chip, 0, 1, attr::STEADY | attr::DOUBLE_HEIGHT | 0x01, 0x04);
                write_cell(chip, 3, 2, attr::GRAPHICS | 0x35, 0x01);
            }

            let height = if mode_50hz { HEIGHT_50HZ } else { HEIGHT_60HZ };
            let stride = DISPLAY_WIDTH + 17;
            let mut field = vec![0xaau8; stride * usize::from(height)];
            let rendered = a.render_field(&mut field, stride, &charset, &ex).unwrap();
            assert_eq!(rendered, height);

            let mut single = [0u8; DISPLAY_WIDTH];
            for vpos in 0..height {
                b.render_scanline(vpos, &mut single, &charset, &ex);
                let start = usize::from(vpos) * stride;
                assert_eq!(&field[start..start + DISPLAY_WIDTH], &single);
                assert!(
                    field[start + DISPLAY_WIDTH..start + stride]
                        .iter()
                        .all(|&p| p == 0xaa)
                );
            }
            assert_eq!(a, b);
        }

        // Validation errors must not modify chip state (including active h_parity) or buffer contents.
        let mut chip = Ef934x::new();
        send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
        write_cell(
            &mut chip,
            0,
            0,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );
        let mut line = [0u8; DISPLAY_WIDTH];
        for vpos in 0..20u16 {
            chip.render_scanline(vpos, &mut line, &charset, &ex);
        }
        assert!(chip.registers().h_parity);
        let before = chip;
        let mut dummy = vec![0x5au8; DISPLAY_WIDTH * usize::from(HEIGHT_60HZ)];
        assert_eq!(
            chip.render_field(&mut dummy, 0, &charset, &ex),
            Err(RenderError::StrideTooSmall)
        );
        assert_eq!(chip, before);
        assert!(dummy.iter().all(|&px| px == 0x5a));
        assert_eq!(
            chip.render_field(&mut dummy, DISPLAY_WIDTH - 1, &charset, &ex),
            Err(RenderError::StrideTooSmall)
        );
        assert_eq!(chip, before);
        assert!(dummy.iter().all(|&px| px == 0x5a));
        let short_len = DISPLAY_WIDTH * usize::from(HEIGHT_60HZ) - 1;
        assert_eq!(
            chip.render_field(&mut dummy[..short_len], DISPLAY_WIDTH, &charset, &ex),
            Err(RenderError::BufferTooSmall)
        );
        assert_eq!(chip, before);
        assert!(dummy.iter().all(|&px| px == 0x5a));
        assert_eq!(
            chip.render_field(&mut dummy, usize::MAX, &charset, &ex),
            Err(RenderError::BufferTooSmall)
        );
        assert_eq!(chip, before);
        assert!(dummy.iter().all(|&px| px == 0x5a));

        // Out-of-range scanline must not overflow even with Y0 origin at 31.
        send_cmd(&mut chip, 31, cmd::LOAD_Y0);
        chip.render_scanline(2260, &mut line, &charset, &ex);
        assert!(line.iter().all(|&px| px == 0));
    }

    #[test]
    fn consecutive_fields_and_mid_field_savestate_preserve_parity() {
        let charset = synth_charset();
        let ex = NoExtendedMemory;
        let mut full = Ef934x::new();
        send_cmd(&mut full, r::DISPLAY_ENABLE, cmd::LOAD_R);
        write_cell(
            &mut full,
            0,
            0,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );
        write_cell(
            &mut full,
            0,
            1,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );
        // Final visible regular row in 60 Hz mode (row 19) leaves h_parity = true at field end.
        write_cell(
            &mut full,
            0,
            19,
            attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
            0x04,
        );

        let mut split = full;
        let mut line_full = [0u8; DISPLAY_WIDTH];
        let mut line_split = [0u8; DISPLAY_WIDTH];

        // Render through the middle of the double-height pair (vpos 0..=22).
        for vpos in 0..=22u16 {
            full.render_scanline(vpos, &mut line_full, &charset, &ex);
            split.render_scanline(vpos, &mut line_split, &charset, &ex);
            assert_eq!(line_full, line_split);
        }
        assert!(split.registers().h_parity);

        let mut saved = Registers::POWER_ON;
        split.save_scalars(&mut saved);
        let mut restored = Ef934x::new();
        restored.load_scalars(&saved);

        for vpos in 23..HEIGHT_60HZ {
            full.render_scanline(vpos, &mut line_full, &charset, &ex);
            restored.render_scanline(vpos, &mut line_split, &charset, &ex);
            assert_eq!(line_full, line_split, "vpos {vpos}");
        }
        assert_eq!(full, restored);
        assert!(restored.registers().h_parity);

        // Next field resets active parity from true back to false at vpos 0.
        full.render_scanline(0, &mut line_full, &charset, &ex);
        restored.render_scanline(0, &mut line_split, &charset, &ex);
        assert_eq!(line_full, line_split);
        assert!(!restored.registers().h_parity);
    }

    fn decode_byte(pixels: &[u8]) -> u8 {
        let mut out = 0u8;
        for (bit, &px) in pixels.iter().enumerate() {
            if px & pixel::COLOUR_MASK != 0 {
                out |= 1u8 << bit;
            }
        }
        out
    }
}

#[test]
fn savestate_roundtrip_validation_and_locked_layout() {
    assert_eq!((Ef934x::CHUNK, Ef934x::VERSION), (CHUNK, VERSION));
    let digest = file::layout::<Registers>();
    file::assert_locked_layout(CHUNK, VERSION, digest);

    let mut chip = Ef934x::new();
    let charset = synth_charset();
    let ex = NoExtendedMemory;
    let mut line = [0u8; DISPLAY_WIDTH];

    write_cell(&mut chip, 4, 5, 0x27, 0x42);
    write_cell(
        &mut chip,
        0,
        0,
        attr::STEADY | attr::DOUBLE_HEIGHT | 0x01,
        0x04,
    );
    send_cmd(
        &mut chip,
        r::DISPLAY_ENABLE | r::MODE_50HZ | r::BLINK,
        cmd::LOAD_R,
    );
    // Advance blink prescaler and h_parity, then set cursor & slice mode LAST.
    for _ in 0..7 {
        chip.tick_frame();
    }
    for vpos in 0..20u16 {
        chip.render_scanline(vpos, &mut line, &charset, &ex);
    }
    send_cmd(&mut chip, 0x15, cmd::LOAD_X);
    send_cmd(&mut chip, 0x0c, cmd::LOAD_Y);
    send_cmd(&mut chip, 0x23, cmd::LOAD_Y0);
    send_cmd(&mut chip, m::WRITE_SLICE | 7, cmd::LOAD_M);

    let mut saved = Registers::POWER_ON;
    chip.save_scalars(&mut saved);
    assert_eq!(saved.x, 0x15);
    assert_eq!(saved.y, 0x0c);
    assert_eq!(saved.y0, 0x23);
    assert_eq!(saved.m, m::WRITE_SLICE | 7);
    assert_eq!(saved.blink_prescaler, 7);
    assert!(saved.h_parity);
    assert_eq!(Ef934x::validate(&saved, &()), Ok(()));

    let mut buf = VecBuf(Vec::new());
    <Registers as top_state::Pod>::put_file(&saved, &mut buf);
    let mut restored_regs = Registers::POWER_ON;
    let mut cursor = buf.0.as_slice();
    <Registers as top_state::Pod>::get_file(&mut restored_regs, &mut cursor).unwrap();
    assert!(cursor.is_empty());

    let mut restored = Ef934x::new();
    restored.load_scalars(&restored_regs);
    assert_eq!(restored, chip);

    // Reject out-of-range scalar values and unreachable busy = true state.
    let mut bad = saved;
    bad.busy = true;
    assert_eq!(Ef934x::validate(&bad, &()), Err(StateError::InvalidScalar));
    let mut bad = saved;
    bad.x = 64;
    assert_eq!(Ef934x::validate(&bad, &()), Err(StateError::InvalidScalar));
    let mut bad = saved;
    bad.y = 32;
    assert_eq!(Ef934x::validate(&bad, &()), Err(StateError::InvalidScalar));
    let mut bad = saved;
    bad.y0 = 64;
    assert_eq!(Ef934x::validate(&bad, &()), Err(StateError::InvalidScalar));
    let mut bad = saved;
    bad.blink_prescaler = 32;
    assert_eq!(Ef934x::validate(&bad, &()), Err(StateError::InvalidScalar));
}
