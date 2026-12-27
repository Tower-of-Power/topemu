// SPDX-License-Identifier: MPL-2.0
//! Deterministic, media-free unit, rendering and savestate tests for
//! `top-ef934x`.

extern crate std;

use std::collections::BTreeMap;
use std::vec;
use std::vec::Vec;

use top_state::{Put, StateError, Stateful, file};

use crate::{
    CHAR_HEIGHT, CHUNK, DISPLAY_WIDTH, Ef934x, ExtendedMemory, HEIGHT_50HZ, HEIGHT_60HZ,
    NoExtendedMemory, PAGE_RAM_LEN, Registers, SERVICE_ROW, VERSION, attr, cmd, delim, exram_addr,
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
    // Alphanumeric glyph 0x02: distinct bits for double-width / double-height verification.
    for slice in 0..CHAR_HEIGHT {
        let s = u8::try_from(slice).unwrap();
        data[2 * CHAR_HEIGHT + slice] = 1u8 << (s % 8);
    }
    // Alphanumeric glyph 0x03: top-half vs bottom-half marker (0x0F on 0..5, 0xF0 on 5..10).
    for slice in 0..CHAR_HEIGHT {
        data[3 * CHAR_HEIGHT + slice] = if slice < 5 { 0x0f } else { 0xf0 };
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

#[test]
fn page_addr_covers_all_regular_and_service_cells_without_collision() {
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
    // 24 * 40 + 40 = 1000 distinct cells out of 1024 bytes.
    assert_eq!(seen.iter().filter(|&&b| b).count(), 1000);
}

#[test]
fn command_register_interface_and_cursor_wrap() {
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

    // Write/read with and without increment, verifying TB mailbox latency.
    send_cmd(&mut chip, m::WRITE_INC, cmd::LOAD_M);
    set_cursor(&mut chip, 10, 2);
    chip.write(false, false, 0x12, &mut ex);
    chip.write(false, true, 0x34, &mut ex);
    assert_eq!((chip.registers().x, chip.registers().y), (11, 2));

    send_cmd(&mut chip, m::READ_INC, cmd::LOAD_M);
    set_cursor(&mut chip, 10, 2);
    let prev_tb = chip.read(false, true, &charset, &ex);
    assert_eq!(prev_tb, 0x34);
    assert_eq!(chip.read(false, false, &charset, &ex), 0x12);
    assert_eq!((chip.registers().x, chip.registers().y), (11, 2));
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

    // Slice counter wraps modulo 10.
    send_cmd(&mut chip, m::READ_SLICE | 9, cmd::LOAD_M);
    let _ = chip.read(false, true, &charset, &ex);
    assert_eq!(chip.registers().m & m::SLICE_MASK, 0);

    // Attr bit 7 selects semigraphic half of internal ROM on slice read.
    write_cell(&mut chip, 1, 0, attr::GRAPHICS | 0x07, 0x01);
    send_cmd(&mut chip, m::READ_SLICE, cmd::LOAD_M);
    set_cursor(&mut chip, 1, 0);
    let _ = chip.read(false, true, &charset, &ex);
    assert_eq!(chip.read(false, false, &charset, &ex), 0xcc);

    // User-defined character >= 0xA0 routes through extended memory.
    write_cell(&mut chip, 2, 0, 0x03, 0xa5);
    send_cmd(&mut chip, m::WRITE_SLICE | 4, cmd::LOAD_M);
    set_cursor(&mut chip, 2, 0);
    chip.write(false, false, 0x69, &mut ex);
    chip.write(false, true, 0, &mut ex);
    assert_eq!(ex.read(exram_addr(0x03, 0xa5, 4)), 0x69);
    assert_eq!(chip.registers().m & m::SLICE_MASK, 5);

    send_cmd(&mut chip, m::READ_SLICE | 4, cmd::LOAD_M);
    let _ = chip.read(false, true, &charset, &ex);
    assert_eq!(chip.read(false, false, &charset, &ex), 0x69);

    // Codes in 0x80..0x9F neither hit internal ROM nor extended RAM.
    write_cell(&mut chip, 3, 0, 0x03, 0x85);
    send_cmd(&mut chip, m::WRITE_SLICE | 2, cmd::LOAD_M);
    set_cursor(&mut chip, 3, 0);
    chip.write(false, false, 0xaa, &mut ex);
    chip.write(false, true, 0, &mut ex);
    assert!(!ex.0.contains_key(&exram_addr(0x03, 0x85, 2)));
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

    // Display disabled: all zero including I bit.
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
    // Pattern 0b0101_0101: bit 0 is leftmost -> [red, black, red, black, ...] | I.
    for (i, &px) in line.iter().enumerate().take(8) {
        let expected = u8::from(i % 2 == 0) | pixel::INCRUSTATION;
        assert_eq!(px, expected, "pixel {i}");
    }

    // Past visible height in 60 Hz mode (line 210) outputs 0x00.
    chip.render_scanline(HEIGHT_60HZ, &mut line, &charset, &ex);
    assert!(line.iter().all(|&px| px == 0));
}

#[test]
fn render_delimiters_conceal_box_underline_and_graphics() {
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
    // Column 3: concealed character should emit black with I = 1.
    write_cell(&mut chip, 3, 0, attr::STEADY | 0x07, 0x01);
    // Column 4: delimiter entering box (UNBOX = 0).
    write_cell(&mut chip, 4, 0, 0x00, delim::TAG);
    // Column 5: boxed character emits 0x00 (I = 0).
    write_cell(&mut chip, 5, 0, attr::STEADY | 0x07, 0x01);

    chip.render_scanline(19, &mut line, &charset, &ex);
    // Column 0 is initially boxed (R.BOXING=1 until delimiter takes effect).
    assert!(line[0..8].iter().all(|&px| px == 0));
    // Column 1 is unboxed and underlined (slice 9 == 0xFF) in yellow (fg=3 | I).
    assert!(
        line[8..16]
            .iter()
            .all(|&px| px == (0x03 | pixel::INCRUSTATION))
    );
    // Column 3 is concealed (colour=0, I=1).
    assert!(line[24..32].iter().all(|&px| px == pixel::INCRUSTATION));
    // Column 5 is boxed (colour=0, I=0).
    assert!(line[40..48].iter().all(|&px| px == 0));

    // Semigraphic mode uses fg and bg from attr byte (fg=5, bg=2, glyph 0x81 = 0xCC).
    send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
    write_cell(&mut chip, 0, 1, attr::GRAPHICS | 0x25, 0x01);
    chip.render_scanline(20, &mut line, &charset, &ex);
    for (i, &px) in line.iter().enumerate().take(8) {
        let expected = if (0xccu8 >> i) & 1 != 0 { 5 } else { 2 } | pixel::INCRUSTATION;
        assert_eq!(px, expected, "semigraphic pixel {i}");
    }
}

#[test]
fn render_double_width_and_double_height() {
    let mut chip = Ef934x::new();
    let charset = synth_charset();
    let ex = NoExtendedMemory;
    let mut line = [0u8; DISPLAY_WIDTH];

    send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
    // Glyph 0x02 at slice 0 has bit 0 set (0b0000_0001). Double width expands
    // it to two lit pixels at positions 0 and 1 across columns 0 and 1.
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
    chip.render_scanline(10, &mut line, &charset, &ex);
    assert_eq!(line[0], 0x01 | pixel::INCRUSTATION);
    assert_eq!(line[1], 0x01 | pixel::INCRUSTATION);
    assert!(line[2..16].iter().all(|&px| px == pixel::INCRUSTATION));

    // Double height: glyph 0x03 has 0x0F on slices 0..5 and 0xF0 on slices 5..10.
    chip.reset();
    send_cmd(&mut chip, r::DISPLAY_ENABLE, cmd::LOAD_R);
    write_cell(
        &mut chip,
        0,
        0,
        attr::STEADY | attr::DOUBLE_HEIGHT | 0x02,
        0x03,
    );
    write_cell(
        &mut chip,
        0,
        1,
        attr::STEADY | attr::DOUBLE_HEIGHT | 0x02,
        0x03,
    );
    // First row (h_parity=false): slice 9 maps to (9-1)/2 = 4 -> 0x0F.
    for vpos in 10..20 {
        chip.render_scanline(vpos, &mut line, &charset, &ex);
    }
    assert_eq!(line[0], 0x02 | pixel::INCRUSTATION);
    assert_eq!(line[4], pixel::INCRUSTATION);
    assert!(chip.registers().h_parity);

    // Second row (h_parity=true): slice 1 maps to (11-1)/2 = 5 -> 0xF0.
    chip.render_scanline(21, &mut line, &charset, &ex);
    assert_eq!(line[0], pixel::INCRUSTATION);
    assert_eq!(line[4], 0x02 | pixel::INCRUSTATION);
}

#[test]
fn render_scroll_zoom_cursor_and_blink() {
    let mut chip = Ef934x::new();
    let charset = synth_charset();
    let ex = NoExtendedMemory;
    let mut line = [0u8; DISPLAY_WIDTH];

    // Row 5 appears at the top regular row (scanline 10) when Y0 origin = 5.
    send_cmd(
        &mut chip,
        r::DISPLAY_ENABLE | r::BLINK | r::CURSOR,
        cmd::LOAD_R,
    );
    send_cmd(&mut chip, 5 | y0::ZOOM_2X, cmd::LOAD_Y0);
    write_cell(&mut chip, 0, 5, 0x04, 0x01);
    set_cursor(&mut chip, 1, 5);
    write_cell(&mut chip, 1, 5, attr::STEADY | 0x04, 0x00);

    // Zoom 2x maps scanlines 10 and 11 to slice 0 (0b0101_0101).
    chip.render_scanline(10, &mut line, &charset, &ex);
    assert_eq!(line[0], 0x04 | pixel::INCRUSTATION);
    assert_eq!(line[1], pixel::INCRUSTATION);
    // Cursor on column 1 inverts blank cell 0x00 -> all foreground when blink=false.
    assert!(
        line[8..16]
            .iter()
            .all(|&px| px == (0x04 | pixel::INCRUSTATION))
    );

    chip.render_scanline(11, &mut line, &charset, &ex);
    assert_eq!(line[0], 0x04 | pixel::INCRUSTATION);

    // Advance 32 frames in 60 Hz mode to toggle blink = true.
    for _ in 0..32 {
        chip.tick_frame();
    }
    assert!(chip.registers().blink);
    chip.render_scanline(10, &mut line, &charset, &ex);
    // Blink blanks non-steady column 0.
    assert!(line[0..8].iter().all(|&px| px == pixel::INCRUSTATION));
    // Cursor stops inverting when blink is active.
    assert!(line[8..16].iter().all(|&px| px == pixel::INCRUSTATION));

    // In 50 Hz mode, blink toggles every 24 frames.
    send_cmd(
        &mut chip,
        r::DISPLAY_ENABLE | r::MODE_50HZ | r::BLINK,
        cmd::LOAD_R,
    );
    let before = chip.registers().blink;
    for _ in 0..24 {
        chip.tick_frame();
    }
    assert_eq!(chip.registers().blink, !before);
}

#[test]
fn render_field_matches_scanline_output() {
    let mut a = Ef934x::new();
    let mut b = Ef934x::new();
    let charset = synth_charset();
    let ex = NoExtendedMemory;

    for chip in [&mut a, &mut b] {
        send_cmd(
            chip,
            r::DISPLAY_ENABLE | r::MODE_50HZ | r::SERVICE_ROW,
            cmd::LOAD_R,
        );
        write_cell(chip, 0, SERVICE_ROW, attr::STEADY | 0x01, 0x01);
        write_cell(chip, 3, 2, attr::GRAPHICS | 0x35, 0x01);
    }

    let mut field = vec![0u8; DISPLAY_WIDTH * usize::from(HEIGHT_50HZ)];
    let rendered = a.render_field(&mut field, DISPLAY_WIDTH, &charset, &ex);
    assert_eq!(rendered, HEIGHT_50HZ);

    let mut single = [0u8; DISPLAY_WIDTH];
    for vpos in 0..HEIGHT_50HZ {
        b.render_scanline(vpos, &mut single, &charset, &ex);
        let start = usize::from(vpos) * DISPLAY_WIDTH;
        assert_eq!(&field[start..start + DISPLAY_WIDTH], &single);
    }
    assert_eq!(a, b);
}

#[test]
fn savestate_roundtrip_validation_and_locked_layout() {
    assert_eq!((Ef934x::CHUNK, Ef934x::VERSION), (CHUNK, VERSION));
    let digest = file::layout::<Registers>();
    file::assert_locked_layout(CHUNK, VERSION, digest);

    let mut chip = Ef934x::new();
    send_cmd(&mut chip, 0x15, cmd::LOAD_X);
    send_cmd(&mut chip, 0x0c, cmd::LOAD_Y);
    send_cmd(&mut chip, 0x23, cmd::LOAD_Y0);
    send_cmd(
        &mut chip,
        r::DISPLAY_ENABLE | r::MODE_50HZ | r::BLINK,
        cmd::LOAD_R,
    );
    send_cmd(&mut chip, m::WRITE_SLICE | 7, cmd::LOAD_M);
    write_cell(&mut chip, 4, 5, 0x27, 0x42);

    let mut saved = Registers::POWER_ON;
    chip.save_scalars(&mut saved);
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

    // Reject out-of-range scalar values.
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
