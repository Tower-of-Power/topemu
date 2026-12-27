// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec, vec::Vec};

use crate::{
    ACTIVE_END_DOT, ACTIVE_END_LINE, ACTIVE_LINES, ACTIVE_START_DOT, ACTIVE_START_LINE,
    ACTIVE_WIDTH, ADDRESS_MASK, BOTTOM_BORDER_LINES, BlankCharacterRom, CLOCKS_PER_FIELD,
    CLOCKS_PER_LINE, CharacterRom, CharacterRows, Colour, DATASHEET_NOMINAL_HALF_CLOCKS_PER_LINE,
    DOTS_PER_FIELD, DOTS_PER_LINE, DOTS_PER_LINE_U16, FS_LOW_END_LINE, FS_LOW_LINES,
    FS_LOW_START_LINE, FetchRequest, FetchSample, FnBus, FnCharacterRom, HBLANK_CLOCKS,
    HSYNC_CLOCKS, HSYNC_START_DOT, LEFT_BORDER_DOTS, LINES_PER_FIELD, LINES_PER_FIELD_U16, Mc6847,
    Mode, ModePins, PALETTE_8, RETRACE_LINES, RIGHT_BORDER_DOTS, SliceBus, TOP_BORDER_LINES,
    VBLANK_LINES, VBLANK_START_LINE, VBLANK_TOP_LINES, VISIBLE_END_DOT, VISIBLE_HEIGHT,
    VISIBLE_START_DOT, VISIBLE_WIDTH, decode_dot,
};

fn blank_field() -> Box<[[Colour; DOTS_PER_LINE]; LINES_PER_FIELD]> {
    vec![[Colour::Blanking; DOTS_PER_LINE]; LINES_PER_FIELD]
        .into_boxed_slice()
        .try_into()
        .expect("exact field height")
}

fn blank_visible() -> Box<[[Colour; VISIBLE_WIDTH]; VISIBLE_HEIGHT]> {
    vec![[Colour::Blanking; VISIBLE_WIDTH]; VISIBLE_HEIGHT]
        .into_boxed_slice()
        .try_into()
        .expect("exact visible height")
}

// Confidence note: tests verifying the 228-clock integer NTSC raster, 58/25
// border extents, 16-clock ~HS width and mid-line pin-change latency cover
// `single-source` working choices from `docs/research/tvboy/README.md` §§2, 7.

#[test]
fn timing_constants_and_datasheet_discrepancy() {
    // Working integer timing uses 228 colour clocks (456 dots) per line,
    // 1 dot longer than Motorola's nominal 227.5-clock (455-dot) figure (Q6).
    assert_eq!(CLOCKS_PER_LINE, 228);
    assert_eq!(DOTS_PER_LINE_U16, 456);
    assert_eq!(DATASHEET_NOMINAL_HALF_CLOCKS_PER_LINE, 455);
    assert_eq!(
        DOTS_PER_LINE_U16 - DATASHEET_NOMINAL_HALF_CLOCKS_PER_LINE,
        1
    );

    assert_eq!(HBLANK_CLOCKS, 42);
    assert_eq!(HSYNC_CLOCKS, 16);
    assert_eq!(LEFT_BORDER_DOTS, 58);
    assert_eq!(ACTIVE_WIDTH, 256);
    assert_eq!(RIGHT_BORDER_DOTS, 58);
    assert_eq!(VISIBLE_WIDTH, 372);

    assert_eq!(TOP_BORDER_LINES, 25);
    assert_eq!(ACTIVE_LINES, 192);
    assert_eq!(BOTTOM_BORDER_LINES, 26);
    assert_eq!(RETRACE_LINES, 6);
    assert_eq!(VBLANK_TOP_LINES, 13);
    assert_eq!(VISIBLE_HEIGHT, 243);
    assert_eq!(VBLANK_LINES, 19);
    assert_eq!(FS_LOW_LINES, 32);
    assert_eq!(LINES_PER_FIELD_U16, 262);
    assert_eq!(CLOCKS_PER_FIELD, 59_736);
    assert_eq!(DOTS_PER_FIELD, 119_472);
}

#[test]
fn all_twelve_modes_roundtrip_and_cover_active_area() {
    for mode in Mode::ALL {
        for css in [false, true] {
            for inv in [false, true] {
                let pins = ModePins::from_mode(mode, css, inv);
                assert_eq!(pins.mode(), mode);
                assert_eq!(pins.css(), css);
                assert_eq!(pins.inv(), inv);
                assert_eq!(ModePins::from_raw(pins.raw()), pins);
            }
        }
        assert_eq!(
            usize::from(mode.bytes_per_row()) * usize::from(mode.dots_per_byte()),
            ACTIVE_WIDTH
        );
        assert_eq!(mode.rows() * u16::from(mode.lines_per_row()), ACTIVE_LINES);
        assert_eq!(mode.clocks_per_byte() * 2, u16::from(mode.dots_per_byte()));
        assert_eq!(mode.frame_bytes(), mode.bytes_per_row() * mode.rows());
        assert!(usize::from(mode.frame_bytes()) <= usize::from(ADDRESS_MASK) + 1);
    }

    assert_eq!(Mode::AlphanumericInternal.frame_bytes(), 512);
    assert_eq!(Mode::AlphanumericExternal.frame_bytes(), 512);
    assert_eq!(Mode::Semigraphics4.frame_bytes(), 512);
    assert_eq!(Mode::Semigraphics6.frame_bytes(), 512);
    assert_eq!(Mode::Cg1.frame_bytes(), 1024);
    assert_eq!(Mode::Rg1.frame_bytes(), 1024);
    assert_eq!(Mode::Cg2.frame_bytes(), 2048);
    assert_eq!(Mode::Rg2.frame_bytes(), 1536);
    assert_eq!(Mode::Cg3.frame_bytes(), 3072);
    assert_eq!(Mode::Rg3.frame_bytes(), 3072);
    assert_eq!(Mode::Cg6.frame_bytes(), 6144);
    assert_eq!(Mode::Rg6.frame_bytes(), 6144);
}

#[test]
fn hs_and_fs_timing_over_two_fields() {
    let mut vdg = Mc6847::power_on();
    let ram = [0u8; 2048];
    let mut bus = SliceBus::new(&ram);

    // Run two full fields by colour clock to verify steady-state edges too.
    for field in 0..2u32 {
        let mut horiz_sync_falls = 0u32;
        let mut horiz_sync_rises = 0u32;
        let mut horiz_sync_low_clocks = 0u32;
        let mut field_sync_falls = Vec::new();
        let mut field_sync_rises = Vec::new();
        let mut field_sync_low_clocks = 0u32;

        for _ in 0..CLOCKS_PER_FIELD {
            let out = vdg.step_clock(&mut bus, &BlankCharacterRom);
            if out.hs_fell {
                assert_eq!(out.clock, CLOCKS_PER_LINE - HSYNC_CLOCKS);
                horiz_sync_falls += 1;
            }
            if out.hs_rose {
                assert_eq!(out.clock, 0);
                horiz_sync_rises += 1;
            }
            if out.signals.hs_low {
                assert!(out.clock >= CLOCKS_PER_LINE - HSYNC_CLOCKS);
                assert!(!out.signals.hs_pin());
                horiz_sync_low_clocks += 1;
            } else {
                assert!(out.clock < CLOCKS_PER_LINE - HSYNC_CLOCKS);
                assert!(out.signals.hs_pin());
            }

            if out.fs_fell {
                field_sync_falls.push((out.line, out.clock));
            }
            if out.fs_rose {
                field_sync_rises.push((out.line, out.clock));
            }
            if out.signals.fs_low {
                assert!((FS_LOW_START_LINE..FS_LOW_END_LINE).contains(&out.line));
                assert!(!out.signals.fs_pin());
                field_sync_low_clocks += 1;
            } else {
                assert!(!(FS_LOW_START_LINE..FS_LOW_END_LINE).contains(&out.line));
                assert!(out.signals.fs_pin());
            }
        }

        assert_eq!(horiz_sync_falls, u32::from(LINES_PER_FIELD_U16));
        let expected_rises = if field == 0 {
            u32::from(LINES_PER_FIELD_U16) - 1
        } else {
            u32::from(LINES_PER_FIELD_U16)
        };
        assert_eq!(horiz_sync_rises, expected_rises);
        assert_eq!(
            horiz_sync_low_clocks,
            u32::from(HSYNC_CLOCKS) * u32::from(LINES_PER_FIELD_U16)
        );
        assert_eq!(field_sync_falls, vec![(FS_LOW_START_LINE, 0)]);
        assert_eq!(field_sync_rises, vec![(FS_LOW_END_LINE, 0)]);
        assert_eq!(
            field_sync_low_clocks,
            u32::from(FS_LOW_LINES) * u32::from(CLOCKS_PER_LINE)
        );
        assert_eq!((vdg.line(), vdg.dot()), (0, 0));
    }
}

#[test]
fn row_preset_pulses_only_in_alphanumeric_and_semigraphics() {
    let ram = [0u8; 2048];
    let mut bus = SliceBus::new(&ram);

    // Alphanumeric mode: 16 rows of 12 lines -> 16 ~RP pulses, each 16 clocks wide during ~HS.
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(
        Mode::AlphanumericInternal,
        false,
        false,
    ));
    let mut rp_low_lines = Vec::new();
    let mut rp_low_clocks = 0u32;
    for _ in 0..CLOCKS_PER_FIELD {
        let out = vdg.step_clock(&mut bus, &BlankCharacterRom);
        if out.signals.rp_low {
            assert!(out.signals.hs_low);
            assert!(!out.signals.rp_pin());
            rp_low_clocks += 1;
            if rp_low_lines.last().copied() != Some(out.line) {
                rp_low_lines.push(out.line);
            }
        }
    }
    assert_eq!(rp_low_lines.len(), 16);
    assert_eq!(rp_low_lines[0], ACTIVE_START_LINE + 11);
    assert_eq!(rp_low_lines[15], ACTIVE_END_LINE - 1);
    assert_eq!(rp_low_clocks, 16 * u32::from(HSYNC_CLOCKS));

    // Graphics mode: ~RP stays high for the entire field.
    vdg.reset();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));
    for _ in 0..CLOCKS_PER_FIELD {
        let out = vdg.step_clock(&mut bus, &BlankCharacterRom);
        assert!(!out.signals.rp_low);
        assert!(out.signals.rp_pin());
    }
}

#[test]
fn blanking_and_border_extents_in_all_border_styles() {
    let cases = [
        (
            ModePins::from_mode(Mode::AlphanumericInternal, false, false),
            Colour::Black,
        ),
        (
            ModePins::from_mode(Mode::AlphanumericInternal, true, true),
            Colour::Black,
        ),
        (
            ModePins::from_mode(Mode::Semigraphics4, false, false),
            Colour::Black,
        ),
        (
            ModePins::from_mode(Mode::Semigraphics6, true, false),
            Colour::Black,
        ),
        (ModePins::from_mode(Mode::Cg2, false, false), Colour::Green),
        (ModePins::from_mode(Mode::Cg2, true, false), Colour::Buff),
        (ModePins::from_mode(Mode::Rg6, false, false), Colour::Green),
        (ModePins::from_mode(Mode::Rg6, true, false), Colour::Buff),
    ];
    let ram = [0u8; 6144];
    let mut bus = SliceBus::new(&ram);

    for (pins, expected_border) in cases {
        let mut vdg = Mc6847::power_on();
        vdg.set_pins(pins);
        let mut field = blank_field();
        vdg.render_field(&mut bus, &BlankCharacterRom, &mut field);

        for (line, row) in field.iter().enumerate() {
            let line_u16 = u16::try_from(line).expect("line fits u16");
            for (dot, &colour) in row.iter().enumerate() {
                let dot_u16 = u16::try_from(dot).expect("dot fits u16");
                let vertical_blank = line_u16 >= VBLANK_START_LINE;
                let horizontal_blank = !(VISIBLE_START_DOT..VISIBLE_END_DOT).contains(&dot_u16);
                let in_active = (ACTIVE_START_LINE..ACTIVE_END_LINE).contains(&line_u16)
                    && (ACTIVE_START_DOT..ACTIVE_END_DOT).contains(&dot_u16);

                if vertical_blank || horizontal_blank {
                    assert_eq!(colour, Colour::Blanking, "blanking at ({line}, {dot})");
                } else if !in_active {
                    assert_eq!(colour, expected_border, "border at ({line}, {dot})");
                } else {
                    assert!(!colour.is_blanking(), "active dot must not blank");
                }
            }
        }
    }
}

#[test]
fn fetch_lead_and_counts_for_short_and_long_element_modes() {
    // 4-clock/byte mode (CG2): 32 fetches per active line, starting 4 clocks (8 dots) ahead.
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));
    let mut fetches = Vec::new();
    let mut fetch_dots_line25 = Vec::new();
    {
        let mut bus = FnBus(|req: FetchRequest| {
            fetches.push(req);
            FetchSample::new(0, req.pins)
        });
        for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE + 1)) {
            let out = vdg.step_dot(&mut bus, &BlankCharacterRom);
            if out.line == ACTIVE_START_LINE && out.fetched {
                fetch_dots_line25.push(out.dot);
            }
        }
    }
    assert_eq!(fetch_dots_line25.len(), 32);
    assert_eq!(fetch_dots_line25[0], ACTIVE_START_DOT - 8);
    assert_eq!(fetch_dots_line25[1], ACTIVE_START_DOT);
    assert_eq!(fetch_dots_line25[31], ACTIVE_END_DOT - 16);
    assert_eq!(fetches.len(), 32);
    for (i, req) in fetches.iter().enumerate() {
        assert_eq!(usize::from(req.address), i);
        assert_eq!(req.row_in_cell, 0);
        assert!(req.address_driven);
    }

    // 8-clock/byte mode (CG1): 16 fetches per active line, starting 8 clocks (16 dots) ahead.
    vdg.reset();
    vdg.set_pins(ModePins::from_mode(Mode::Cg1, false, false));
    fetches.clear();
    fetch_dots_line25.clear();
    {
        let mut bus = FnBus(|req: FetchRequest| {
            fetches.push(req);
            FetchSample::new(0, req.pins)
        });
        for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE + 1)) {
            let out = vdg.step_dot(&mut bus, &BlankCharacterRom);
            if out.line == ACTIVE_START_LINE && out.fetched {
                fetch_dots_line25.push(out.dot);
            }
        }
    }
    assert_eq!(fetch_dots_line25.len(), 16);
    assert_eq!(fetch_dots_line25[0], ACTIVE_START_DOT - 16);
    assert_eq!(fetch_dots_line25[1], ACTIVE_START_DOT);
    assert_eq!(fetch_dots_line25[15], ACTIVE_END_DOT - 32);
    assert_eq!(fetches.len(), 16);
    for (i, req) in fetches.iter().enumerate() {
        assert_eq!(usize::from(req.address), i);
    }
}

#[test]
fn memory_select_releases_address_bus_without_halting_raster() {
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));
    assert_eq!(vdg.address_bus(), Some(0));
    assert!(vdg.signals().address_driven);

    vdg.set_ms_low(true);
    assert_eq!(vdg.address_bus(), None);
    assert!(!vdg.signals().address_driven);

    let mut observed_driven = Vec::new();
    let mut bus = FnBus(|req: FetchRequest| {
        observed_driven.push((req.address, req.address_driven));
        FetchSample::new(0xFF, req.pins)
    });

    // Advance through top border + first active line while ~MS is held low.
    for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE + 1)) {
        let out = vdg.step_dot(&mut bus, &BlankCharacterRom);
        assert!(!out.signals.address_driven);
    }
    assert_eq!(observed_driven.len(), 32);
    assert!(observed_driven.iter().all(|&(_, driven)| !driven));
    assert_eq!(observed_driven[0].0, 0);
    assert_eq!(observed_driven[31].0, 31);

    // Releasing ~MS immediately restores the driven address bus.
    vdg.set_ms_low(false);
    assert!(vdg.signals().address_driven);
    assert_eq!(vdg.address_bus(), Some(0));
}

#[test]
fn repeated_scanlines_reload_row_and_reflect_mid_row_ram_writes() {
    let mut ram = [0x00u8; 2048];
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));

    let mut line_buf = [Colour::Blanking; DOTS_PER_LINE];
    // Step past the 25 top border lines.
    for _ in 0..TOP_BORDER_LINES {
        let mut bus = SliceBus::new(&ram);
        vdg.render_scanline(&mut bus, &BlankCharacterRom, &mut line_buf);
    }

    // Sub-line 0 of CG2 row 0: byte 0 = 0b00_00_00_00 -> Green.
    {
        let mut bus = SliceBus::new(&ram);
        let line = vdg.render_scanline(&mut bus, &BlankCharacterRom, &mut line_buf);
        assert_eq!(line, ACTIVE_START_LINE);
        assert_eq!(line_buf[usize::from(ACTIVE_START_DOT)], Colour::Green);
    }

    // Modify VRAM byte 0 before sub-line 1 of the SAME row -> must immediately show Red.
    ram[0] = 0b11_11_11_11;
    {
        let mut bus = SliceBus::new(&ram);
        let line = vdg.render_scanline(&mut bus, &BlankCharacterRom, &mut line_buf);
        assert_eq!(line, ACTIVE_START_LINE + 1);
        assert_eq!(line_buf[usize::from(ACTIVE_START_DOT)], Colour::Red);
    }

    // Sub-line 2 still reloads row 0 (Red), then advances to row 1 (byte 32 = 0x00 -> Green).
    {
        let mut bus = SliceBus::new(&ram);
        vdg.render_scanline(&mut bus, &BlankCharacterRom, &mut line_buf);
        assert_eq!(line_buf[usize::from(ACTIVE_START_DOT)], Colour::Red);
        assert_eq!(vdg.row_base(), 32);
        assert_eq!(vdg.row_line(), 0);
    }
    {
        let mut bus = SliceBus::new(&ram);
        vdg.render_scanline(&mut bus, &BlankCharacterRom, &mut line_buf);
        assert_eq!(line_buf[usize::from(ACTIVE_START_DOT)], Colour::Green);
    }
}

#[test]
fn alphanumeric_internal_glyph_placement_css_and_per_byte_inv() {
    // Synthetic 5x7 glyph for code 1: top row all 1s, bottom row leftmost+rightmost lit.
    let mut rom = CharacterRows::blank();
    rom.set_glyph(
        1,
        [
            0b1_1111, // glyph row 0 -> cell row 3
            0b1_0000, // glyph row 1 -> cell row 4 (leftmost = col 2)
            0b0_1000, // glyph row 2 -> cell row 5 (col 3)
            0b0_0100, // glyph row 3 -> cell row 6 (col 4)
            0b0_0010, // glyph row 4 -> cell row 7 (col 5)
            0b0_0001, // glyph row 5 -> cell row 8 (col 6)
            0b1_0001, // glyph row 6 -> cell row 9 (cols 2 & 6)
        ],
    );
    assert_eq!(rom.glyph(1)[0], 0b1_1111);
    assert_eq!(rom.glyph_row(1, 7), 0);

    // Cell 0 = code 1 (bit 6 clear -> INV = false), Cell 1 = code 1 | 0x40 (bit 6 set -> INV = true).
    let mut ram = [0u8; 512];
    ram[0] = 0x01;
    ram[1] = 0x41;

    for (css, bright, dark) in [
        (false, Colour::Green, Colour::DarkGreen),
        (true, Colour::Orange, Colour::DarkOrange),
    ] {
        let mut vdg = Mc6847::power_on();
        vdg.set_pins(ModePins::from_mode(Mode::AlphanumericInternal, css, false));
        // TV Boy-style board hook: INV wired to bit 6 of each fetched byte.
        let mut bus = FnBus(|req: FetchRequest| {
            let byte = ram[usize::from(req.address) % ram.len()];
            FetchSample::new(byte, req.pins.with_inv(byte & 0x40 != 0))
        });

        let mut visible = blank_visible();
        vdg.render_visible_field(&mut bus, &rom, &mut visible);

        let x0 = LEFT_BORDER_DOTS;
        let y0 = usize::from(TOP_BORDER_LINES);

        // Top 3 padding rows (0..3) and bottom 2 padding rows (10..12) of cell 0 are dark;
        // in inverted cell 1, those padding dots become bright!
        for r in [0usize, 1, 2, 10, 11] {
            for c in 0..8 {
                assert_eq!(visible[y0 + r][x0 + c], dark);
                assert_eq!(visible[y0 + r][x0 + 8 + c], bright);
            }
        }

        // Cell row 3 (glyph row 0 = 0b11111): cols 0,1,7 dark; cols 2..=6 bright.
        for c in 0..8 {
            let expected = if (2..=6).contains(&c) { bright } else { dark };
            let inv_expected = if (2..=6).contains(&c) { dark } else { bright };
            assert_eq!(visible[y0 + 3][x0 + c], expected);
            assert_eq!(visible[y0 + 3][x0 + 8 + c], inv_expected);
        }

        // Diagonal across cell rows 4..=8 hits cols 2..=6 respectively.
        for i in 0..5 {
            for c in 0..8 {
                let expected = if c == 2 + i { bright } else { dark };
                assert_eq!(visible[y0 + 4 + i][x0 + c], expected);
            }
        }
    }

    // Verify closure-backed CharacterRom hook works identically for a single dot.
    let hook = FnCharacterRom(|code, row| if code == 5 && row == 0 { 0b1_0000 } else { 0 });
    let pins = ModePins::from_mode(Mode::AlphanumericInternal, false, false);
    assert_eq!(decode_dot(5, pins, 2, 3, &hook), Colour::Green);
    assert_eq!(decode_dot(5, pins, 3, 3, &hook), Colour::DarkGreen);
}

#[test]
fn alphanumeric_external_passes_full_8_dot_rows_and_row_index() {
    // External character generator: produce a pattern unique to (address, row_in_cell).
    let mut rows_seen = [false; 12];
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::AlphanumericExternal, true, false));
    let mut bus = FnBus(|req: FetchRequest| {
        if req.address == 0 {
            rows_seen[usize::from(req.row_in_cell)] = true;
            // Light dot `row_in_cell % 8` from the left (MSB = dot 0).
            let pattern = 0x80u8 >> (req.row_in_cell & 7);
            FetchSample::new(pattern, req.pins)
        } else {
            FetchSample::new(0, req.pins)
        }
    });

    let mut visible = blank_visible();
    vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

    assert!(rows_seen.iter().all(|&seen| seen));

    let x0 = LEFT_BORDER_DOTS;
    let y0 = usize::from(TOP_BORDER_LINES);
    for r in 0..12usize {
        for c in 0..8usize {
            let expected = if c == (r & 7) {
                Colour::Orange
            } else {
                Colour::DarkOrange
            };
            assert_eq!(visible[y0 + r][x0 + c], expected);
        }
    }
}

#[test]
fn semigraphics_4_quadrants_and_all_eight_colours() {
    let mut ram = [0u8; 512];
    // Cells 0..8 exercise each of the 8 colours with distinct 2x2 block patterns:
    // bit 3 = top-left, bit 2 = top-right, bit 1 = bottom-left, bit 0 = bottom-right.
    for (idx, colour_code) in (0u8..8).enumerate() {
        let blocks = match idx % 4 {
            0 => 0b1000, // TL only
            1 => 0b0100, // TR only
            2 => 0b0010, // BL only
            _ => 0b0001, // BR only
        };
        ram[idx] = (colour_code << 4) | blocks;
    }

    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Semigraphics4, true, true));
    let mut bus = SliceBus::new(&ram);
    let mut visible = blank_visible();
    vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

    let x0 = LEFT_BORDER_DOTS;
    let y0 = usize::from(TOP_BORDER_LINES);

    for (idx, &expected_colour) in PALETTE_8.iter().enumerate() {
        let cx = x0 + idx * 8;
        let expected_quad = idx % 4;
        for r in 0..12 {
            for c in 0..8 {
                let quad = usize::from(r >= 6) * 2 + usize::from(c >= 4);
                let expected = if quad == expected_quad {
                    expected_colour
                } else {
                    Colour::Black
                };
                assert_eq!(visible[y0 + r][cx + c], expected);
            }
        }
    }
}

#[test]
fn semigraphics_6_six_blocks_and_both_css_sets() {
    let mut ram = [0u8; 512];
    // Cells 0..6 isolate bits L5..L0 (TL, TR, ML, MR, BL, BR) across colour pairs 0..3.
    for (i, slot) in ram.iter_mut().enumerate().take(6) {
        let pair = u8::try_from(i & 3).expect("pair fits u8");
        let bit = 1u8 << (5 - i);
        *slot = (pair << 6) | bit;
    }

    for (css, palette) in [
        (
            false,
            [Colour::Green, Colour::Yellow, Colour::Blue, Colour::Red],
        ),
        (
            true,
            [Colour::Buff, Colour::Cyan, Colour::Magenta, Colour::Orange],
        ),
    ] {
        let mut vdg = Mc6847::power_on();
        vdg.set_pins(ModePins::from_mode(Mode::Semigraphics6, css, false));
        let mut bus = SliceBus::new(&ram);
        let mut visible = blank_visible();
        vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

        let x0 = LEFT_BORDER_DOTS;
        let y0 = usize::from(TOP_BORDER_LINES);

        for i in 0..6usize {
            let cx = x0 + i * 8;
            let expected_colour = palette[i & 3];
            for r in 0..12 {
                for c in 0..8 {
                    let block = (r / 4) * 2 + usize::from(c >= 4);
                    let expected = if block == i {
                        expected_colour
                    } else {
                        Colour::Black
                    };
                    assert_eq!(visible[y0 + r][cx + c], expected);
                }
            }
        }
    }
}

#[test]
fn color_graphics_modes_cg1_cg2_cg3_cg6_layout_and_css() {
    // Pattern 0b00_01_10_11 puts all 4 colours left-to-right in one byte.
    let byte = 0b00_01_10_11u8;

    let modes: [(Mode, usize, usize, usize); 4] = [
        (Mode::Cg1, 4, 3, 1024),
        (Mode::Cg2, 2, 3, 2048),
        (Mode::Cg3, 2, 2, 3072),
        (Mode::Cg6, 2, 1, 6144),
    ];

    for (mode, dot_w, line_h, total_bytes) in modes {
        let mut ram = vec![0u8; total_bytes];
        ram[0] = byte;
        ram[total_bytes - 1] = 0b11_10_01_00; // bottom-right pixel is pair 0

        for (css, pal, border) in [
            (
                false,
                [Colour::Green, Colour::Yellow, Colour::Blue, Colour::Red],
                Colour::Green,
            ),
            (
                true,
                [Colour::Buff, Colour::Cyan, Colour::Magenta, Colour::Orange],
                Colour::Buff,
            ),
        ] {
            let mut vdg = Mc6847::power_on();
            // INV must have no effect in graphics modes.
            vdg.set_pins(ModePins::from_mode(mode, css, true));
            let mut bus = SliceBus::new(&ram);
            let mut visible = blank_visible();
            vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

            let x0 = LEFT_BORDER_DOTS;
            let y0 = usize::from(TOP_BORDER_LINES);

            assert_eq!(visible[0][0], border);
            for dy in 0..line_h {
                for (p_idx, &expected) in pal.iter().enumerate() {
                    for dx in 0..dot_w {
                        assert_eq!(visible[y0 + dy][x0 + p_idx * dot_w + dx], expected);
                    }
                }
            }

            // Last byte of the mode maps to the bottom-right corner of the 256x192 active area.
            let last_y = y0 + usize::from(ACTIVE_LINES) - 1;
            let last_byte_x0 = x0 + ACTIVE_WIDTH - 4 * dot_w;
            for (p_idx, &expected) in pal.iter().rev().enumerate() {
                assert_eq!(visible[last_y][last_byte_x0 + p_idx * dot_w], expected);
            }
        }
    }
}

#[test]
fn cg2_bottom_right_pixel_reads_low_pair_of_0x7ff() {
    let mut ram = [0u8; 2048];
    // Offset 32 * 63 + 31 = 2047 = 0x7FF. Low pair = 0b11 (Red with CSS = 0).
    ram[0x7FF] = 0b00_01_10_11;

    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));
    let mut bus = SliceBus::new(&ram);
    let mut visible = blank_visible();
    vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

    let x_end = LEFT_BORDER_DOTS + ACTIVE_WIDTH;
    let y_end = usize::from(TOP_BORDER_LINES + ACTIVE_LINES);
    for y in (y_end - 3)..y_end {
        assert_eq!(visible[y][x_end - 8], Colour::Green);
        assert_eq!(visible[y][x_end - 6], Colour::Yellow);
        assert_eq!(visible[y][x_end - 4], Colour::Blue);
        assert_eq!(visible[y][x_end - 2], Colour::Red);
        assert_eq!(visible[y][x_end - 1], Colour::Red);
    }
}

#[test]
fn resolution_graphics_modes_rg1_rg2_rg3_rg6_layout_and_css() {
    let modes: [(Mode, usize, usize, usize); 4] = [
        (Mode::Rg1, 2, 3, 1024),
        (Mode::Rg2, 2, 2, 1536),
        (Mode::Rg3, 2, 1, 3072),
        (Mode::Rg6, 1, 1, 6144),
    ];

    for (mode, dot_w, line_h, total_bytes) in modes {
        let mut ram = vec![0u8; total_bytes];
        ram[0] = 0b1010_0101;
        ram[total_bytes - 1] = 0b0000_0001; // single lit pixel at bottom-right

        for (css, fg) in [(false, Colour::Green), (true, Colour::Buff)] {
            let mut vdg = Mc6847::power_on();
            vdg.set_pins(ModePins::from_mode(mode, css, false));
            let mut bus = SliceBus::new(&ram);
            let mut visible = blank_visible();
            vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

            let x0 = LEFT_BORDER_DOTS;
            let y0 = usize::from(TOP_BORDER_LINES);

            assert_eq!(visible[0][0], fg);
            for dy in 0..line_h {
                for bit in 0..8usize {
                    let lit = (ram[0] >> (7 - bit)) & 1 != 0;
                    let expected = if lit { fg } else { Colour::Black };
                    for dx in 0..dot_w {
                        assert_eq!(visible[y0 + dy][x0 + bit * dot_w + dx], expected);
                    }
                }
            }

            let last_y = y0 + usize::from(ACTIVE_LINES) - 1;
            let last_x = x0 + ACTIVE_WIDTH - 1;
            assert_eq!(visible[last_y][last_x], fg);
            assert_eq!(visible[last_y][last_x - dot_w], Colour::Black);
        }
    }
}

#[test]
fn mid_line_pin_change_affects_border_immediately_and_next_fetched_element() {
    let ram = [0x00u8; 2048];
    let mut bus = SliceBus::new(&ram);
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));

    // Advance to the start of the first active line (line 25, dot 0).
    for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE)) {
        vdg.step_dot(&mut bus, &BlankCharacterRom);
    }

    let mut line_colours = [Colour::Blanking; DOTS_PER_LINE];
    for dot in 0..DOTS_PER_LINE_U16 {
        // After element 0 was prefetched at dot 86 (CSS = false), flip CSS = true at dot 88.
        // Remaining left border dots (88..94) immediately turn Buff, element 0 (dots 94..102)
        // still displays its already-fetched Green, and element 1 (fetched at dot 94, shown at
        // dots 102..110) is the first active element displaying Buff.
        if dot == 88 {
            vdg.set_pins(ModePins::from_mode(Mode::Cg2, true, false));
        }
        let out = vdg.step_dot(&mut bus, &BlankCharacterRom);
        line_colours[usize::from(dot)] = out.colour;
    }

    assert_eq!(line_colours[87], Colour::Green);
    assert_eq!(line_colours[88], Colour::Buff);
    assert_eq!(line_colours[93], Colour::Buff);
    for &c in &line_colours[94..102] {
        assert_eq!(c, Colour::Green);
    }
    for &c in &line_colours[102..110] {
        assert_eq!(c, Colour::Buff);
    }
    assert_eq!(line_colours[usize::from(ACTIVE_END_DOT)], Colour::Buff);
}

#[test]
fn stepping_granularity_equivalence_and_determinism() {
    let mut ram = [0u8; 2048];
    for (i, slot) in ram.iter_mut().enumerate() {
        let lo = u8::try_from(i & 0xFF).expect("masked to u8");
        let hi = u8::try_from((i >> 8) & 0xFF).expect("masked to u8");
        *slot = lo.wrapping_mul(37) ^ hi.wrapping_mul(13);
    }
    let pins = ModePins::from_mode(Mode::Cg2, true, false);

    // 1. render_field
    let mut vdg_field = Mc6847::new();
    vdg_field.set_pins(pins);
    let mut bus1 = SliceBus::new(&ram);
    let mut field_a = blank_field();
    vdg_field.render_field(&mut bus1, &BlankCharacterRom, &mut field_a);

    // 2. step_clock (59,736 clocks)
    let mut vdg_clock = Mc6847::power_on();
    vdg_clock.set_pins(pins);
    let mut bus2 = SliceBus::new(&ram);
    let mut field_b = blank_field();
    for _ in 0..CLOCKS_PER_FIELD {
        let out = vdg_clock.step_clock(&mut bus2, &BlankCharacterRom);
        let d0 = usize::from(out.clock) * 2;
        field_b[usize::from(out.line)][d0] = out.dots[0];
        field_b[usize::from(out.line)][d0 + 1] = out.dots[1];
    }

    // 3. render_scanline (262 scanlines)
    let mut vdg_line = Mc6847::power_on();
    vdg_line.set_pins(pins);
    let mut bus3 = SliceBus::new(&ram);
    let mut field_c = blank_field();
    for row in &mut *field_c {
        vdg_line.render_scanline(&mut bus3, &BlankCharacterRom, row);
    }

    // 4. render_visible_field matches exact sub-rectangle of full field.
    let mut vdg_vis = Mc6847::power_on();
    vdg_vis.set_pins(pins);
    let mut bus4 = SliceBus::new(&ram);
    let mut vis = blank_visible();
    vdg_vis.render_visible_field(&mut bus4, &BlankCharacterRom, &mut vis);

    assert_eq!(field_a, field_b);
    assert_eq!(field_a, field_c);
    assert_eq!(vdg_field, vdg_clock);
    assert_eq!(vdg_field, vdg_line);
    assert_eq!(vdg_field, vdg_vis);

    for (y, vis_row) in vis.iter().enumerate() {
        let start = usize::from(VISIBLE_START_DOT);
        let end = usize::from(VISIBLE_END_DOT);
        assert_eq!(vis_row.as_slice(), &field_a[y][start..end]);
    }

    // Reset returns to exact power-on state and reproduces identical output.
    vdg_field.reset();
    assert_eq!(vdg_field, Mc6847::power_on());
    assert_eq!(vdg_field.clock(), 0);
    assert_eq!(vdg_field.address_counter(), 0);
    vdg_field.set_pins(pins);
    let mut field_d = blank_field();
    vdg_field.render_field(&mut bus1, &BlankCharacterRom, &mut field_d);
    assert_eq!(field_a, field_d);
}

#[test]
fn mid_line_width_switch_cg2_to_cg1_completes_cleanly() {
    let mut ram = [0u8; 2048];
    ram[0] = 0b01_01_01_01; // Yellow in CG2 (8 dots)
    ram[1] = 0b11_11_11_11; // Red in CG1 (16 dots)

    let mut bus = SliceBus::new(&ram);
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));

    for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE)) {
        vdg.step_dot(&mut bus, &BlankCharacterRom);
    }

    let mut line_colours = [Colour::Blanking; DOTS_PER_LINE];
    for dot in 0..DOTS_PER_LINE_U16 {
        // After byte 0 was prefetched at dot 86 as CG2, switch to CG1 before dot 94 fetches byte 1.
        if dot == 90 {
            vdg.set_pins(ModePins::from_mode(Mode::Cg1, false, false));
        }
        line_colours[usize::from(dot)] = vdg.step_dot(&mut bus, &BlankCharacterRom).colour;
    }

    // Element 0 (CG2): 8 dots of Yellow at 94..102.
    for &c in &line_colours[94..102] {
        assert_eq!(c, Colour::Yellow);
    }
    // Element 1 (CG1): 16 dots of Red at 102..118.
    for &c in &line_colours[102..118] {
        assert_eq!(c, Colour::Red);
    }
    // Right border starts on schedule at ACTIVE_END_DOT.
    assert_eq!(line_colours[usize::from(ACTIVE_END_DOT)], Colour::Green);
}

#[test]
fn second_field_resets_counters_and_step_dot_edges_align() {
    // Field 1 switches from AlphanumericInternal to CG2 mid-field so row_line
    // is mid-row before ~FS falls; field 2 must still fetch (address 0, row 0).
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(
        Mode::AlphanumericInternal,
        false,
        false,
    ));

    let ram = [0u8; 2048];
    let mut slice_bus = SliceBus::new(&ram);
    for i in 0..DOTS_PER_FIELD {
        if i == DOTS_PER_FIELD / 2 {
            vdg.set_pins(ModePins::from_mode(Mode::Cg2, false, false));
        }
        let out = vdg.step_dot(&mut slice_bus, &BlankCharacterRom);
        if i == u32::from(HSYNC_START_DOT) {
            assert!(out.hs_fell);
            assert!(!out.hs_rose);
        }
        if i == u32::from(DOTS_PER_LINE_U16) {
            assert!(out.hs_rose);
            assert!(!out.hs_fell);
        }
        if out.line == FS_LOW_START_LINE && out.dot == 0 {
            assert!(out.fs_fell);
            assert!(!out.fs_rose);
        }
        if out.line == FS_LOW_END_LINE && out.dot == 0 {
            assert!(out.fs_rose);
            assert!(!out.fs_fell);
        }
    }

    let mut first_fetch_field2 = None;
    {
        let mut bus = FnBus(|req: FetchRequest| {
            if first_fetch_field2.is_none() {
                first_fetch_field2 = Some((req.address, req.row_in_cell));
            }
            FetchSample::new(0, req.pins)
        });
        for _ in 0..(DOTS_PER_LINE * usize::from(ACTIVE_START_LINE + 1)) {
            vdg.step_dot(&mut bus, &BlankCharacterRom);
        }
    }
    assert_eq!(first_fetch_field2, Some((0, 0)));
}

#[test]
fn alphanumeric_external_inv_and_per_byte_as_override() {
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::AlphanumericExternal, false, true));

    // Cell 0: external text with INV=true (0x80 -> dot 0 DarkGreen, dots 1..8 Green).
    // Cell 1: per-byte override switches to SG4 (A/S=1, INT/EXT=0) with Red top-left block.
    let mut bus = FnBus(|req: FetchRequest| {
        if req.address == 0 {
            FetchSample::new(0x80, req.pins)
        } else if req.address == 1 {
            let sg4_pins = req.pins.with_as(true).with_int_ext(false);
            FetchSample::new((3 << 4) | 0b1000, sg4_pins)
        } else {
            FetchSample::new(0, req.pins)
        }
    });

    let mut visible = blank_visible();
    vdg.render_visible_field(&mut bus, &BlankCharacterRom, &mut visible);

    let x0 = LEFT_BORDER_DOTS;
    let y0 = usize::from(TOP_BORDER_LINES);
    assert_eq!(visible[y0][x0], Colour::DarkGreen);
    for c in 1..8 {
        assert_eq!(visible[y0][x0 + c], Colour::Green);
    }
    for r in 0..6 {
        for c in 0..4 {
            assert_eq!(visible[y0 + r][x0 + 8 + c], Colour::Red);
            assert_eq!(visible[y0 + r][x0 + 12 + c], Colour::Black);
        }
    }
}

#[test]
fn hsync_start_dot_and_empty_slice_bus_safety() {
    assert_eq!(HSYNC_START_DOT, 424);
    let mut bus = SliceBus::new(&[]);
    let mut vdg = Mc6847::power_on();
    vdg.set_pins(ModePins::from_mode(Mode::Cg1, false, false));
    let mut field = blank_field();
    vdg.render_field(&mut bus, &BlankCharacterRom, &mut field);
    assert_eq!(
        field[usize::from(ACTIVE_START_LINE)][usize::from(ACTIVE_START_DOT)],
        Colour::Green
    );
}
