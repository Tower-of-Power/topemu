// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the VDP2 User's Manual (ST-058-R2-060194), and
//! against the rules of the crate header where the manual gives no number.

extern crate alloc;

use alloc::vec;

use super::*;

fn vdp2(pal: bool) -> Vdp2 {
    Vdp2::new(Config { pal, version: 0 })
}

#[test]
fn the_screen_mode_register_selects_the_raster() {
    let mut chip = vdp2(false);
    let widths = [320, 352, 640, 704];
    for (code, width) in (0..4).zip(widths) {
        chip.write(reg::TVMD, 0x8000 | code);
        let registers = &chip.state().registers;
        assert!(registers.display());
        assert_eq!(registers.width(), width);
        assert_eq!(registers.high_resolution(), width >= 640);
        assert!(!registers.exclusive_monitor());
        assert_eq!(registers.line_dots(), if code & 1 == 0 { 427 } else { 455 });
    }
    for (code, ntsc, pal) in [(0, 224, 224), (1, 240, 240), (2, 224, 256), (3, 240, 256)] {
        chip.write(reg::TVMD, code << 4);
        assert_eq!(chip.state().registers.height(false), ntsc);
        assert_eq!(chip.state().registers.height(true), pal);
    }
    for (code, mode) in [
        (0, Interlace::None),
        (1, Interlace::Undefined),
        (2, Interlace::SingleDensity),
        (3, Interlace::DoubleDensity),
    ] {
        chip.write(reg::TVMD, code << 6);
        assert_eq!(chip.state().registers.interlace(), mode);
    }
}

#[test]
fn cycle_pattern_slots_run_from_the_top_nibble_of_the_low_register() {
    let mut chip = vdp2(false);
    chip.write(reg::CYCA0L, 0x04CE);
    chip.write(reg::CYCA0L + 2, 0xF7D8);
    chip.write(reg::CYCA0L + 14, 0x0003);
    let pattern = chip.state().registers.cycle_pattern();
    assert_eq!(
        pattern[0],
        [
            Access::PatternName(0),
            Access::Character(0),
            Access::VerticalCellScroll(0),
            Access::Cpu,
            Access::None,
            Access::Character(3),
            Access::VerticalCellScroll(1),
            Access::Undefined(8),
        ]
    );
    assert_eq!(pattern[3][7], Access::PatternName(3));
}

#[test]
fn colour_calculation_enables_are_distinct_from_mode_selection() {
    let mut chip = vdp2(false);
    for bit in 0..16 {
        chip.write(reg::CCCTL, 1 << bit);
        assert_eq!(
            chip.state().registers.colour_calculation_enabled(),
            matches!(bit, 0..=6 | 10 | 15)
        );
    }
}

#[test]
fn ramctl_and_bgon_fields_sit_where_the_manual_puts_them() {
    let mut chip = vdp2(false);
    chip.write(reg::RAMCTL, 0x1200);
    let registers = &chip.state().registers;
    assert_eq!(registers.colour_ram_mode(), ColourRamMode::Rgb555x2048);
    assert_eq!(registers.bank_split(), (false, true));
    chip.write(reg::BGON, 0x0012);
    let registers = &chip.state().registers;
    let enabled = |layer| registers.enabled(layer);
    assert!(enabled(Layer::Nbg1) && enabled(Layer::Rbg0) && enabled(Layer::Back));
    assert!(!enabled(Layer::Nbg0) && !enabled(Layer::Nbg2));
    assert!(!enabled(Layer::Nbg3) && !enabled(Layer::Rbg1));
}

/// Run to the next edge.
fn edge(chip: &mut Vdp2) -> Edge {
    let mut dots = chip.dots_to_edge();
    let edge = chip.advance(&mut dots);
    assert_eq!(dots, 0);
    edge.expect("the dots reach the edge")
}

/// Run to the next dot 0 of the first line.
fn to_field_start(chip: &mut Vdp2) {
    while edge(chip) != Edge::LineStart || chip.state().line != 0 {}
}

/// Run to dot 0 of line `line`.
fn to_line(chip: &mut Vdp2, line: u16) {
    while edge(chip) != Edge::LineStart || chip.state().line != line {}
}

#[test]
fn a_line_has_its_edges_at_the_active_end_and_at_sync() {
    for (mode, active, sync, total) in [(0, 320, 347, 427), (1, 352, 375, 455), (2, 320, 347, 427)]
    {
        let mut chip = vdp2(false);
        chip.write(reg::TVMD, 0x8000 | mode);
        let mut dots = 0;
        for (end, kind, hblank) in [
            (active, Edge::HBlankStart, true),
            (sync, Edge::LineStep, true),
            (total, Edge::LineStart, false),
        ] {
            assert_eq!(chip.dots_to_edge(), end - dots);
            let mut one_short = end - dots - 1;
            assert_eq!(chip.advance(&mut one_short), None);
            assert_eq!(chip.advance(&mut 1), Some(kind));
            assert_eq!(chip.hblank(), hblank);
            assert_eq!(chip.tvstat() & tvstat::HBLANK != 0, hblank);
            dots = end;
        }
        assert_eq!((chip.state().dot, chip.state().line), (0, 1));
    }
}

#[test]
fn a_field_has_its_lines_and_vertical_edges() {
    for (pal, code, active, total) in [
        (false, 0, 224, 263),
        (false, 1, 240, 263),
        (true, 0, 224, 313),
        (true, 1, 240, 313),
        (true, 2, 256, 313),
    ] {
        let mut chip = vdp2(pal);
        chip.write(reg::TVMD, 0x8000 | code << 4);
        to_field_start(&mut chip);
        let mut lines = 0;
        loop {
            let line = chip.state().line;
            let blank = line >= active;
            assert_eq!(line, lines);
            assert_eq!(chip.tvstat() & tvstat::VBLANK != 0, blank);
            assert_eq!(chip.vblank_out(), blank && line != total - 1);
            assert_eq!(chip.line_kind() == LineKind::Active, !blank);
            assert_ne!(chip.tvstat() & tvstat::ODD, 0);
            lines += 1;
            to_line(&mut chip, lines % total);
            if chip.state().line == 0 {
                break;
            }
        }
        assert_eq!(lines, total);
        assert_eq!(chip.field_lines(), total);
    }
}

#[test]
fn the_standard_display_area_has_240_lines_on_ntsc_and_288_on_pal() {
    for (pal, shown) in [(false, 240), (true, 288)] {
        for code in 0..2 {
            let mut chip = vdp2(pal);
            chip.write(reg::TVMD, 0x8000 | code << 4);
            to_field_start(&mut chip);
            let lines = usize::from(chip.field_lines());
            let count = (0..lines)
                .filter(|_| {
                    let kind = chip.line_kind();
                    while edge(&mut chip) != Edge::LineStart {}
                    kind != LineKind::Blank
                })
                .count();
            assert_eq!(count, shown);
        }
    }
}

#[test]
fn vblank_prediction_matches_the_live_counter_in_both_fields() {
    for pal in [false, true] {
        for mode in [0x8000, 0x8011, 0x80A2, 0x80C3] {
            let mut chip = vdp2(pal);
            chip.write(reg::TVMD, mode);
            for _ in 0..3 {
                let [first, second] = chip.vblank_in_dots();
                let mut elapsed = 0;
                loop {
                    let blank = chip.vblank_out();
                    elapsed += chip.dots_to_edge();
                    edge(&mut chip);
                    if !blank && chip.vblank_out() {
                        break;
                    }
                }
                assert_eq!(elapsed, first);
                assert_eq!(chip.horizontal_sync_age(), Some(0));
                assert_eq!(chip.advance(&mut 7), None);
                assert_eq!(chip.horizontal_sync_age(), Some(7));
                assert_eq!(elapsed + 7 + chip.vblank_in_dots()[0], second);
            }
        }
    }
}

#[test]
fn interlaced_fields_alternate_and_the_odd_one_is_a_line_shorter() {
    for (pal, odd_lines, even_lines) in [(false, 262, 263), (true, 312, 313)] {
        for density in [2, 3] {
            let mut chip = vdp2(pal);
            chip.write(reg::TVMD, 0x8000 | density << 6);
            to_field_start(&mut chip);
            for _ in 0..4 {
                // The flag flips at vertical sync, so count from flip to flip.
                let flag = chip.tvstat() & tvstat::ODD;
                while chip.tvstat() & tvstat::ODD == flag {
                    edge(&mut chip);
                }
                let odd = chip.state().odd_field;
                assert_eq!(chip.lower_rows(), density == 3 && !odd);
                let mut lines = 0;
                while chip.state().odd_field == odd {
                    lines += u32::from(edge(&mut chip) == Edge::LineStep);
                }
                assert_eq!(lines, if odd { odd_lines } else { even_lines });
                to_field_start(&mut chip);
            }
        }
    }
}

#[test]
fn switching_the_display_off_blanks_at_once_and_on_at_the_next_field() {
    let mut chip = vdp2(false);
    assert_ne!(chip.tvstat() & tvstat::VBLANK, 0);
    chip.write(reg::TVMD, 0x8000);
    assert_eq!(chip.line_kind(), LineKind::Border);
    to_field_start(&mut chip);
    assert_eq!(chip.line_kind(), LineKind::Active);
    to_line(&mut chip, 10);
    chip.write(reg::TVMD, 0);
    assert_ne!(chip.tvstat() & tvstat::VBLANK, 0);
    assert!(!chip.vblank_out());
    chip.write(reg::TVMD, 0x8000);
    to_line(&mut chip, 20);
    assert_eq!(chip.line_kind(), LineKind::Border);
    to_field_start(&mut chip);
    assert_eq!(chip.line_kind(), LineKind::Active);
}

#[test]
fn a_read_of_exten_latches_the_counters() {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x8000);
    to_field_start(&mut chip);
    to_line(&mut chip, 34);
    assert_eq!(chip.advance(&mut 12), None);
    assert_eq!(chip.read(reg::TVSTAT), Some(tvstat::ODD));
    assert_eq!(chip.read(reg::HCNT), Some(0));
    assert_eq!(chip.read(reg::EXTEN), Some(0));
    assert_eq!(chip.read(reg::HCNT), Some(12 << 1));
    assert_eq!(chip.read(reg::VCNT), Some(34));

    // The last dot of the line and the last line of the field read as the
    // end of the counter range.
    to_line(&mut chip, 261);
    assert_eq!(edge(&mut chip), Edge::HBlankStart);
    assert_eq!(edge(&mut chip), Edge::LineStep);
    let mut dots = chip.dots_to_edge() - 1;
    assert_eq!(chip.advance(&mut dots), None);
    assert_eq!(chip.read(reg::EXTEN), Some(0));
    assert_eq!(chip.read(reg::HCNT), Some(0x1FF << 1));
    assert_eq!(chip.read(reg::VCNT), Some(0x1FF));
}

#[test]
fn double_density_puts_the_field_in_the_low_bit_of_vcnt() {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x80C0);
    for _ in 0..2 {
        to_field_start(&mut chip);
        to_line(&mut chip, 5);
        chip.read(reg::EXTEN);
        let low = u16::from(!chip.state().odd_field);
        assert_eq!(chip.read(reg::VCNT), Some(5 << 1 | low));
    }
}

#[test]
fn the_external_latch_needs_its_enable_bit_and_sets_a_flag() {
    let mut chip = vdp2(false);
    assert_eq!(chip.advance(&mut 7), None);
    chip.external_latch();
    assert_eq!(chip.read(reg::HCNT), Some(0));
    chip.write(reg::EXTEN, 0x200);
    chip.external_latch();
    assert_eq!(chip.advance(&mut 7), None);
    assert_eq!(chip.read(reg::EXTEN), Some(0x200));
    assert_eq!(chip.read(reg::HCNT), Some(7 << 1));
    let status = chip.read(reg::TVSTAT).expect("a readable register");
    assert_ne!(status & tvstat::EXLTFG, 0);
    let status = chip.read(reg::TVSTAT).expect("a readable register");
    assert_eq!(status & tvstat::EXLTFG, 0);
}

#[test]
fn colour_ram_mode_0_writes_both_halves() {
    let mut chip = vdp2(false);
    assert!(chip.write_colour_ram(0x002, 0x1234));
    assert!(chip.write_colour_ram(0x804, 0x5678));
    assert_eq!(chip.read_colour_ram(0x802), 0x1234);
    assert_eq!(chip.read_colour_ram(0x004), 0x5678);
    assert_eq!(chip.colour(1), chip.colour(1 + 1024));
}

#[test]
fn colour_ram_mode_1_has_2048_separate_entries() {
    let mut chip = vdp2(false);
    chip.write(reg::RAMCTL, 0x1000);
    assert!(chip.write_colour_ram(0x002, 0x801F));
    assert!(chip.write_colour_ram(0x802, 0x7C00));
    let red = Colour {
        red: 0xF8,
        flag: true,
        ..Colour::default()
    };
    let blue = Colour {
        blue: 0xF8,
        ..Colour::default()
    };
    assert_eq!(chip.colour(1), red);
    assert_eq!(chip.colour(1025), blue);
    assert_eq!(chip.colour(2049), red);
}

#[test]
fn colour_ram_mode_2_has_24_bit_entries_split_over_the_halves() {
    let mut chip = vdp2(false);
    chip.write(reg::RAMCTL, 0x2000);
    assert!(chip.write_colour_ram(0x004, 0x8012));
    assert!(chip.write_colour_ram(0x006, 0x3456));
    assert_eq!(chip.read_colour_ram(0x1004), 0x8012);
    let colour = Colour {
        red: 0x56,
        green: 0x34,
        blue: 0x12,
        flag: true,
    };
    assert_eq!(chip.colour(1), colour);
    assert_eq!(chip.colour(1025), colour);
    chip.write(reg::RAMCTL, 0x1000);
    assert_eq!(chip.read_colour_ram(0x002), 0x8012);
    assert_eq!(chip.read_colour_ram(0x802), 0x3456);
}

#[test]
fn a_vertical_position_write_waits_for_the_next_line() {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x8000);
    chip.write(reg::SCYN2, 0x7F0);
    chip.write(reg::ZMYDN0, 0x8000);
    to_field_start(&mut chip);
    to_line(&mut chip, 10);
    assert_eq!(chip.state().line_y, [0x500, 0, 0x7FA, 10]);

    // The line being drawn keeps its rows. NBG2 restarts from the row
    // written; the increment of NBG0 counts from the next line on.
    assert_eq!(latch_class(reg::SCYN2), LatchClass::Line);
    assert_eq!(latch_class(reg::BKTAL), LatchClass::Field);
    assert_eq!(latch_class(reg::RAMCTL), LatchClass::Immediate);
    chip.write(reg::SCYN2, 0x100);
    chip.write(reg::ZMYIN0, 1);
    assert_eq!(chip.state().line_y, [0x500, 0, 0x7FA, 10]);
    to_line(&mut chip, 12);
    assert_eq!(chip.state().line_y, [0x700, 0, 0x101, 12]);
    to_field_start(&mut chip);
    assert_eq!(chip.state().line_y, [0, 0, 0x100, 0]);
}

#[test]
fn double_density_fields_take_alternate_rows() {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x80C0);
    chip.write(reg::ZMYIN0, 1);
    chip.write(reg::BKTAU, 0x8000);
    chip.write(reg::BKTAL, 17);
    for _ in 0..2 {
        to_field_start(&mut chip);
        to_line(&mut chip, 3);
        let row = 6 + u32::from(chip.lower_rows());
        assert_eq!(chip.state().back_word, 17 + row);
        assert_eq!(chip.state().line_y, [row << 8, 0, row, row]);
    }
}

#[test]
fn a_reset_clears_the_registers_and_keeps_the_memories() {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x8000);
    assert!(chip.write_vram(0, &[1, 2]));
    to_line(&mut chip, 9);
    assert_eq!(chip.advance(&mut 5), None);
    chip.reset();
    assert_eq!(chip.read(reg::TVMD), Some(0));
    assert_eq!((chip.state().line, chip.state().dot), (0, 5));
    assert_ne!(chip.tvstat() & tvstat::VBLANK, 0);
    assert_eq!(&chip.vram()[..2], [1, 2]);
}

#[test]
fn write_only_registers_and_read_only_registers_keep_their_side() {
    let mut chip = vdp2(false);
    assert_eq!(chip.read(reg::BGON), None);
    chip.write(reg::HCNT, 0xFFFF);
    chip.write(0x120, 0xFFFF);
    assert_eq!(chip.read(reg::HCNT), Some(0));
    assert_eq!(chip.read(reg::TVMD), Some(0));
}

#[test]
fn memories_wrap_and_refuse_a_write_across_the_end() {
    let mut chip = vdp2(false);
    assert!(chip.write_vram(0x8_0002, &[0x12, 0x34]));
    assert_eq!(&chip.vram()[2..4], [0x12, 0x34]);
    assert!(!chip.write_vram(0x7_FFFF, &[0, 0]));
    assert!(chip.write_colour_ram(0x1000, 0x7FFF));
    assert_eq!(&chip.colour_ram()[..2], [0x7F, 0xFF]);
}

#[test]
fn state_survives_a_save_and_rejects_a_line_outside_the_field() {
    let mut chip = vdp2(false);
    chip.write(reg::BGON, 0x3F);
    let mut saved = Vdp2State::power_on();
    chip.save_scalars(&mut saved);
    assert!(Vdp2::validate(&saved, chip.config()).is_ok());
    let mut other = vdp2(false);
    other.load_scalars(&saved);
    assert_eq!(other.state(), chip.state());
    saved.line_word = 0x4_0000;
    assert!(Vdp2::validate(&saved, chip.config()).is_err());
    saved.line_word -= 1;
    saved.line = 263;
    assert!(Vdp2::validate(&saved, chip.config()).is_err());
    assert!(Vdp2::validate(&saved, vdp2(true).config()).is_ok());
}

/// A chip at the first line of a field with NBG0 to NBG3 switched on as `on`
/// says and every plane allowed to read every bank.
fn picture(on: u16, setup: impl Fn(&mut Vdp2)) -> Vdp2 {
    let mut chip = vdp2(false);
    chip.write(reg::TVMD, 0x8000);
    chip.write(reg::BGON, on);
    chip.write(reg::ZMXIN0, 1);
    chip.write(reg::ZMYIN0, 1);
    chip.write(reg::ZMXIN1, 1);
    chip.write(reg::ZMYIN1, 1);
    for bank in [reg::CYCA0L, reg::CYCB0L] {
        chip.write(bank, 0x0123);
        chip.write(bank + 2, 0x4567);
    }
    setup(&mut chip);
    to_field_start(&mut chip);
    chip
}

fn poke(chip: &mut Vdp2, address: u32, words: &[u16]) {
    for (at, word) in (address..).step_by(2).zip(words) {
        assert!(chip.write_vram(at, &word.to_be_bytes()));
    }
}

/// The current line of a plane.
fn drawn(chip: &Vdp2, plane: u8) -> [PlaneDot; 320] {
    let mut line = [PlaneDot::default(); 320];
    chip.draw_plane(plane, &mut line);
    line
}

/// Colour RAM where entry `n` holds the 15-bit colour `n`, in mode 1.
fn ramp(chip: &mut Vdp2) {
    chip.write(reg::RAMCTL, 0x1000);
    for entry in 0..2048 {
        assert!(chip.write_colour_ram(u32::from(entry) * 2, entry));
    }
}

#[test]
fn every_page_cell_and_plane_size_finds_its_pattern_name() {
    // The size of a page in bytes, manual p. 64, table 4.4.
    for (one_word, large, page) in [
        (false, false, 0x4000),
        (false, true, 0x1000),
        (true, false, 0x2000),
        (true, true, 0x0800),
    ] {
        for (size, wide, tall) in [(0, 1, 1), (1, 2, 1), (3, 2, 2)] {
            for plane in 0..4 {
                let cell = if large { 16 } else { 8 };
                let columns = 512 / cell;
                let entry = if one_word { 2 } else { 4 };
                // Map plane D, its last page, the cell in column 3 of row 5.
                let map = 4;
                let index = 5 * columns + 3;
                let name = map * page + (wide * tall - 1) * page + index * entry;
                let x = wide * 512 + (wide - 1) * 512 + 3 * cell;
                let y = tall * 512 + (tall - 1) * 512 + 5 * cell;
                let chip = picture(1 << plane, |chip| {
                    ramp(chip);
                    let word = |value: u32| u16::try_from(value).expect("a register value");
                    let first = 0x40 + 4 * u32::from(plane);
                    chip.write(first, 0x3F3F);
                    // The low bits below the plane size are ignored.
                    chip.write(first + 2, word((map | (wide * tall - 1)) << 8 | 0x3F));
                    chip.write(reg::PLSZ, size << (2 * plane));
                    chip.write(0x30 + 2 * u32::from(plane), u16::from(one_word) << 15);
                    let large = u16::from(large);
                    chip.write(reg::CHCTLA, large | large << 8);
                    chip.write(reg::CHCTLB, large | large << 4);
                    let (sx, sy) = [(0x70, 0x74), (0x80, 0x84), (0x90, 0x92), (0x94, 0x96)]
                        [usize::from(plane)];
                    chip.write(sx, word(x));
                    chip.write(sy, word(y));
                    // Character 0x300 in its first dots: codes 1 to 4.
                    poke(chip, 0x300 * 32, &[0x1234]);
                    if one_word {
                        // Bits 9..0, or bits 11..2 of the number for 2 x 2.
                        let number = if large == 0 { 0x300 } else { 0x300 / 4 };
                        poke(chip, name, &[number]);
                    } else {
                        poke(chip, name, &[0, 0x300]);
                    }
                });
                let line = drawn(&chip, plane);
                let codes = line[..5].iter().map(|dot| dot.code);
                assert!(
                    codes.eq([1, 2, 3, 4, 0]),
                    "plane {plane} one word {one_word} large {large} size {size}"
                );
            }
        }
    }
}

#[test]
fn one_word_names_take_the_supplement_bits() {
    // Register value, name, character size, format; then the character number
    // and palette of figure 4.10.
    for (control, name, large, colours, character, palette) in [
        (0x80FF, 0x5123, 0, 0, 0x7D23, 0x75),
        (0xC0FF, 0x5923, 0, 0, 0x7923, 0x75),
        (0x80FF, 0x5123, 0, 1, 0x7D23, 0x50),
        (0xC0FF, 0x5923, 0, 1, 0x7923, 0x50),
        (0x80FF, 0x5123, 1, 0, 0x748F, 0x75),
        (0xC0FF, 0x5923, 1, 0, 0x648F, 0x75),
        (0x80FF, 0x5123, 1, 1, 0x748F, 0x50),
        (0xC0FF, 0x5923, 1, 1, 0x648F, 0x50),
    ] {
        let chip = picture(1, |chip| {
            ramp(chip);
            chip.write(reg::PNCN0, control);
            chip.write(reg::CHCTLA, large | colours << 4);
            chip.write(reg::MPABN0, 0x3F);
            chip.write(reg::MPOFN, 1);
            let map = if large == 0 {
                0x7F * 0x2000
            } else {
                0x7F * 0x800
            };
            poke(chip, map, &[name]);
            // Bit 14 of the number falls outside 4 Mbit.
            let first = if colours == 0 { 0x1000 } else { 0x0100 };
            poke(chip, (character & 0x3FFF) * 32, &[first]);
        });
        let entry = palette << 4 | 1;
        assert_eq!(drawn(&chip, 0)[0].colour, Colour::from_rgb555(entry));
    }
}

/// Write a character of `cells` cells whose dot number `n`, in memory order,
/// has a value that depends on `n`, and return that value as drawn.
fn numbered(chip: &mut Vdp2, address: u32, format: Format, dots: u32) {
    for dot in 0..dots {
        let value = u16::try_from(dot % 255 + 1).expect("below 256");
        match format {
            Format::Palette16 => {
                if dot % 4 == 0 {
                    let at = |n: u32| u16::try_from((dot + n) % 15 + 1).expect("below 16");
                    let word = at(0) << 12 | at(1) << 8 | at(2) << 4 | at(3);
                    poke(chip, address + dot / 2, &[word]);
                }
            }
            Format::Palette256 => {
                if dot % 2 == 0 {
                    let next = u16::try_from((dot + 1) % 255 + 1).expect("below 256");
                    poke(chip, address + dot, &[value << 8 | next]);
                }
            }
            Format::Palette2048 => poke(chip, address + dot * 2, &[value]),
            Format::Rgb555 => poke(chip, address + dot * 2, &[0x8000 | value]),
            Format::Rgb888 => poke(chip, address + dot * 4, &[0x8000, value]),
        }
    }
}

/// The colour of dot `dot` of [`numbered`], with a colour RAM ramp.
fn numbered_colour(format: Format, dot: u32) -> Colour {
    let value = |modulo: u32| u16::try_from(dot % modulo + 1).expect("below 256");
    match format {
        Format::Palette16 => Colour::from_rgb555(value(15)),
        Format::Palette256 | Format::Palette2048 => Colour::from_rgb555(value(255)),
        Format::Rgb555 => Colour::from_rgb555(0x8000 | value(255)),
        Format::Rgb888 => Colour {
            red: value(255).to_be_bytes()[1],
            flag: true,
            ..Colour::default()
        },
    }
}

const FORMATS: [Format; 5] = [
    Format::Palette16,
    Format::Palette256,
    Format::Palette2048,
    Format::Rgb555,
    Format::Rgb888,
];

#[test]
fn every_format_and_flip_reads_its_dots() {
    for (code, format) in (0..).zip(FORMATS) {
        for large in [false, true] {
            for flip in 0..4 {
                let mut chip = picture(1, |chip| {
                    ramp(chip);
                    chip.write(reg::CHCTLA, code << 4 | u16::from(large));
                    chip.write(reg::MPABN0, 0x10);
                    let name = [flip << 14 | 0x3000, 0x100];
                    let page = if large { 0x1000 } else { 0x4000 };
                    poke(chip, 0x10 * page, &name);
                    numbered(chip, 0x100 * 32, format, if large { 256 } else { 64 });
                });
                let size: u32 = if large { 16 } else { 8 };
                for row in 0..size {
                    let line = drawn(&chip, 0);
                    for column in 0..size {
                        let x = if flip & 1 == 0 {
                            column
                        } else {
                            size - 1 - column
                        };
                        let y = if flip & 2 == 0 { row } else { size - 1 - row };
                        let cell = y / 8 * 2 + x / 8;
                        let dot = cell * 64 + y % 8 * 8 + x % 8;
                        let drawn = line[column as usize];
                        assert_eq!(drawn.colour, numbered_colour(format, dot));
                        assert!(drawn.opaque && drawn.special_priority && drawn.special_colour);
                        let code = match format {
                            Format::Palette16 => dot % 15 + 1,
                            Format::Palette256 | Format::Palette2048 => (dot % 255 + 1) % 16,
                            Format::Rgb555 | Format::Rgb888 => 0,
                        };
                        assert_eq!(u32::from(drawn.code), code);
                    }
                    let next = chip.state().line + 1;
                    to_line(&mut chip, next);
                }
            }
        }
    }
}

#[test]
fn transparent_dots_show_only_when_bgon_says_so() {
    for (code, format) in (0..).zip(FORMATS) {
        for solid in [false, true] {
            let chip = picture(1 | u16::from(solid) << 8, |chip| {
                chip.write(reg::CHCTLA, code << 4);
                chip.write(reg::MPABN0, 0x10);
            });
            let line = drawn(&chip, 0);
            assert!(line.iter().all(|dot| dot.opaque == solid), "{format:?}");
        }
    }
}

#[test]
fn bitmaps_of_every_size_and_format_wrap() {
    for (code, format) in (0..).zip(FORMATS) {
        for (size, width, height) in [(0, 512, 256), (1, 512, 512), (2, 1024, 256), (3, 1024, 512)]
        {
            let chip = picture(1, |chip| {
                ramp(chip);
                chip.write(reg::CHCTLA, code << 4 | size << 2 | 2);
                chip.write(reg::MPOFN, 3);
                chip.write(reg::BMPNA, 0x35);
                chip.write(reg::SCXIN0, width - 8);
                chip.write(reg::SCYIN0, 2 * height - 1);
                let row = u32::from(height - 1) * u32::from(width);
                let first = 3 * 0x2_0000 + row / 8 * format.bits();
                numbered(chip, first, format, 8);
                let last = (u32::from(width) - 8) / 8 * format.bits();
                poke(chip, first + last, &[0x8001, 0x8001]);
            });
            let line = drawn(&chip, 0);
            // The right edge, then the left edge of the same row again.
            assert!(line[0].opaque);
            let palette = match format {
                Format::Palette16 | Format::Palette256 => 0x500,
                _ => 0,
            };
            for (dot, drawn) in (0..8).zip(&line[8..]) {
                let mut expected = numbered_colour(format, dot);
                if palette != 0 {
                    let entry = u16::try_from(dot + 1).expect("a small number");
                    expected = Colour::from_rgb555(palette | entry);
                }
                assert_eq!(drawn.colour, expected, "{format:?} {width} x {height}");
                assert!(drawn.special_priority && drawn.special_colour);
            }
        }
    }
}

#[test]
fn the_colour_ram_offset_adds_to_the_top_bits() {
    for plane in 0..4 {
        let chip = picture(1 << plane, |chip| {
            ramp(chip);
            chip.write(reg::CRAOFA, 7 << (4 * plane));
            for map in 0..8 {
                chip.write(reg::MPABN0 + 2 * map, 0x1010);
            }
            poke(chip, 0x4_0000, &[0x0012, 0x0100]);
            poke(chip, 0x100 * 32, &[0x3000]);
        });
        let line = drawn(&chip, plane);
        assert_eq!(line[0].colour, Colour::from_rgb555((0x123 + 0x700) & 0x7FF));
    }
}

/// NBG0 as a 512 x 256 bitmap of 256 colours with dot `x` of row `y` set to
/// `x + 16 * y`.
fn slope(chip: &mut Vdp2) {
    ramp(chip);
    chip.write(reg::CHCTLA, 0x12);
    for y in 0..16 {
        for x in (0..512).step_by(2) {
            let dot = |x: u32| u16::try_from((x + 16 * y) % 256).expect("below 256");
            poke(chip, y * 512 + x, &[dot(x) << 8 | dot(x + 1)]);
        }
    }
}

#[test]
fn scroll_and_zoom_keep_their_fractions_until_the_dot_is_read() {
    // Scroll 2.5 and increment 0.75 across; scroll 1.5 and increment 0.5 down.
    let mut chip = picture(1, |chip| {
        slope(chip);
        chip.write(reg::SCXIN0, 2);
        chip.write(reg::SCXDN0, 0x80FF);
        chip.write(reg::ZMXIN0, 0);
        chip.write(reg::ZMXDN0, 0xC0FF);
        chip.write(reg::SCYIN0, 1);
        chip.write(reg::SCYDN0, 0x8000);
        chip.write(reg::ZMYIN0, 0);
        chip.write(reg::ZMYDN0, 0x8000);
    });
    for row in [1, 2, 2, 3, 3] {
        let line = drawn(&chip, 0);
        for (dot, column) in line.iter().zip([2, 3, 4, 4, 5, 6, 7, 7, 8]) {
            assert_eq!(dot.colour, Colour::from_rgb555(column + 16 * row));
        }
        let next = chip.state().line + 1;
        to_line(&mut chip, next);
    }
}

#[test]
fn reduction_reads_every_second_or_fourth_dot() {
    for (setting, step) in [(1, 2), (2, 4)] {
        let chip = picture(1, |chip| {
            slope(chip);
            chip.write(reg::ZMCTL, setting);
            chip.write(reg::ZMXIN0, step);
        });
        let line = drawn(&chip, 0);
        for (dot, column) in line.iter().zip((0..256).step_by(usize::from(step))) {
            assert_eq!(dot.colour, Colour::from_rgb555(column));
        }
    }
}

#[test]
fn a_map_reduced_to_a_quarter_goes_on_with_the_other_plane() {
    for (setting, code) in [(0, 1), (1, 1), (2, 2)] {
        let chip = picture(1, |chip| {
            chip.write(reg::ZMCTL, setting);
            chip.write(reg::MPABN0, 0x0808);
            chip.write(reg::MPABN2, 0x0909);
            chip.write(reg::SCYIN0, 1024);
            poke(chip, 8 * 0x4000, &[0, 0x100]);
            poke(chip, 9 * 0x4000, &[0, 0x101]);
            poke(chip, 0x100 * 32, &[0x1000]);
            poke(chip, 0x101 * 32, &[0x2000]);
        });
        assert_eq!(drawn(&chip, 0)[0].code, code);
    }
}

#[test]
fn deep_or_reduced_planes_switch_others_off() {
    // CHCTLA, ZMCTL and the planes that stay, manual pp. 61 and 130.
    for (control, zoom, shown) in [
        (0x0000, 0, 0b1111),
        (0x0010, 0, 0b1111),
        (0x0020, 0, 0b1011),
        (0x0030, 0, 0b1011),
        (0x0040, 0, 0b0001),
        (0x2000, 0, 0b0111),
        (0x3000, 0, 0b0111),
        (0x0000, 0x0101, 0b1111),
        (0x0010, 0x0001, 0b1011),
        (0x0000, 0x0002, 0b1011),
        (0x1000, 0x0100, 0b0111),
        (0x0000, 0x0200, 0b0111),
    ] {
        let mut chip = vdp2(false);
        chip.write(reg::BGON, 0xF);
        chip.write(reg::CHCTLA, control);
        chip.write(reg::ZMCTL, zoom);
        let registers = &chip.state().registers;
        for plane in 0..4 {
            assert_eq!(registers.plane_displayed(plane), shown >> plane & 1 != 0);
        }
    }
    let mut chip = vdp2(false);
    chip.write(reg::BGON, 0x3F);
    assert!((0..4).all(|plane| !chip.state().registers.plane_displayed(plane)));
}

#[test]
fn the_documented_minimum_of_slots_is_accepted_and_one_less_is_not() {
    use CycleFault::{CharacterCount, CharacterSlot, NameBanks, NameCount};
    // CHCTLA, ZMCTL, bank A slots, bank B slots, result for NBG0.
    for (control, zoom, a, b, result) in [
        (0x00, 0, 0x04FF_FFFF, 0xFFFF_FFFF, Ok(())),
        (0x00, 0, 0x0FFF_FFFF, 0x4FFF_FFFF, Ok(())),
        (0x10, 0, 0x0FFF_FFFF, 0x44FF_FFFF, Ok(())),
        (0x20, 0, 0x0FFF_FFFF_u32, 0xF44F_FF44, Ok(())),
        (0x00, 1, 0x00FF_FFFF, 0x44FF_FFFF, Ok(())),
        (
            0x00,
            2,
            0x0000_FFFF,
            0x4444_FFFF,
            Err(CharacterSlot { slot: 3 }),
        ),
        (0x00, 2, 0x0000_FFFF, 0x444F_4FFF, Ok(())),
        (0x42, 0, 0x4444_4444, 0xFFFF_FFFF, Ok(())),
        (0x12, 1, 0x4444_FFFF, 0x4444_FFFF, Ok(())),
        (
            0x00,
            0,
            0x4FFF_FFFF,
            0xFFFF_FFFF,
            Err(NameCount {
                needed: 1,
                found: 0,
            }),
        ),
        (
            0x00,
            1,
            0x0FFF_FFFF,
            0x44FF_FFFF,
            Err(NameCount {
                needed: 2,
                found: 1,
            }),
        ),
        (0x00, 0, 0x04FF_FFFF, 0x0FFF_FFFF, Err(NameBanks)),
        (
            0x00,
            0,
            0x0FFF_FFFF,
            0xFFFF_FFFF,
            Err(CharacterCount {
                needed: 1,
                found: 0,
            }),
        ),
        (
            0x10,
            0,
            0x0FFF_FFFF,
            0x4FFF_FFFF,
            Err(CharacterCount {
                needed: 2,
                found: 1,
            }),
        ),
        (
            0x00,
            0,
            0xFFFF_0FFF,
            0xFFFF_4FFF,
            Err(CharacterSlot { slot: 4 }),
        ),
        (0x00, 0, 0xFFFF_FFF0, 0xFFF4_FFFF, Ok(())),
        (
            0x42,
            0,
            0x4444_444F,
            0xFFFF_FFFF,
            Err(CharacterCount {
                needed: 8,
                found: 7,
            }),
        ),
    ] {
        let mut chip = vdp2(false);
        chip.write(reg::CHCTLA, control);
        chip.write(reg::ZMCTL, zoom);
        for (first, slots) in [(reg::CYCA0L, a), (reg::CYCB0L, b)] {
            let [high, low] = [slots >> 16, slots & 0xFFFF];
            chip.write(first, u16::try_from(high).expect("16 bits"));
            chip.write(first + 2, u16::try_from(low).expect("16 bits"));
        }
        let registers = &chip.state().registers;
        assert_eq!(registers.check_cycle_pattern(0), result, "{a:08X} {b:08X}");
    }
}

#[test]
fn a_bank_without_a_slot_for_the_plane_reads_as_zero() {
    let setup = |chip: &mut Vdp2| {
        chip.write(reg::MPABN0, 0x10);
        poke(chip, 0x4_0000, &[0, 0x100]);
        poke(chip, 0x100 * 32, &[0x1111]);
        // The bitmap of character 0, which a missing pattern name selects.
        poke(chip, 0, &[0x2222]);
    };
    for (a, b, code) in [
        (0x4FFF, 0x0FFF, 1),
        (0x4FFF, 0xFFFF, 2),
        (0xFFFF, 0x0FFF, 0),
    ] {
        let chip = picture(1, |chip| {
            setup(chip);
            for (first, slots) in [(reg::CYCA0L, a), (reg::CYCB0L, b)] {
                chip.write(first, slots);
                chip.write(first + 2, 0xFFFF);
            }
        });
        assert_eq!(drawn(&chip, 0)[0].code, code);
    }
    // In the modes with four slots, the last four do not count.
    let chip = picture(1, |chip| {
        setup(chip);
        chip.write(reg::TVMD, 0x8002);
        chip.write(reg::CYCB0L, 0xFFFF);
        chip.write(reg::CYCB0U, 0x0FFF);
    });
    assert_eq!(
        chip.state().registers.plane_access(0).name,
        [true, true, false, false]
    );
}

#[test]
fn a_divided_half_has_its_own_slots_and_a_rotation_bank_none() {
    let mut chip = vdp2(false);
    chip.write(reg::BGON, 0x0F);
    chip.write(reg::CYCA0L, 0x0EEE);
    chip.write(reg::CYCA0U, 0xEEEE);
    chip.write(reg::CYCA1L, 0x4444);
    chip.write(reg::CYCA1U, 0x4444);
    let access = chip.state().registers.plane_access(0);
    assert_eq!(access.name, [true, true, true, true]);
    assert_eq!(access.character, [false; 4]);
    chip.write(reg::RAMCTL, 0x0100);
    let registers = &chip.state().registers;
    let access = registers.plane_access(0);
    assert_eq!(access.name, [true, false, true, true]);
    assert_eq!(access.character, [false, true, false, false]);
    assert_eq!((registers.cpu_wait(0), registers.cpu_wait(1)), (0, 4));

    chip.write(reg::BGON, 0x1F);
    chip.write(reg::RAMCTL, 0x0103);
    let registers = &chip.state().registers;
    assert_eq!(registers.plane_access(0).name, [false, false, true, true]);
    assert_eq!(registers.cpu_wait(0), 4);
}

#[test]
fn a_state_saved_in_a_field_gives_the_same_later_lines() {
    let mut chip = picture(0b1111, |chip| {
        ramp(chip);
        for (at, word) in (0..0x8_0000).step_by(2).zip((0..=u16::MAX).cycle()) {
            poke(chip, at, &[word.wrapping_mul(0x6255) ^ 0x1D3B]);
        }
        chip.write(reg::TVMD, 0x80C0);
        chip.write(reg::ZMYIN0, 0);
        chip.write(reg::ZMYDN0, 0xB000);
        chip.write(reg::SCYN2, 0x123);
    });
    to_line(&mut chip, 100);
    chip.write(reg::SCYN3, 0x55);
    chip.write(reg::EXTEN, 0x200);
    assert_eq!(chip.advance(&mut 200), None);
    chip.external_latch();

    let mut saved = Vdp2State::power_on();
    chip.save_scalars(&mut saved);
    assert!(Vdp2::validate(&saved, chip.config()).is_ok());
    let mut other = vdp2(false);
    assert!(other.write_vram(0, chip.vram()));
    // The colour RAM as it lies in memory: mode 1 has no mirror and no split.
    other.write(reg::RAMCTL, 0x1000);
    for (at, word) in (0..).step_by(2).zip(chip.colour_ram().chunks_exact(2)) {
        assert!(other.write_colour_ram(at, u16::from_be_bytes([word[0], word[1]])));
    }
    other.load_scalars(&saved);

    for _ in 0..600 {
        assert_eq!(edge(&mut chip), edge(&mut other));
        assert_eq!(chip.state(), other.state());
        for plane in 0..4 {
            assert_eq!(drawn(&chip, plane), drawn(&other, plane));
        }
    }
}

#[test]
fn every_sprite_type_finds_its_fields() {
    // Type; shadow, priority and ratio masks; colour code bits. Figure 9.1.
    for (number, shadow, priority, ratio, code) in [
        (0x0, 0x0000, 0xC000, 0x3800, 11),
        (0x1, 0x0000, 0xE000, 0x1800, 11),
        (0x2, 0x8000, 0x4000, 0x3800, 11),
        (0x3, 0x8000, 0x6000, 0x1800, 11),
        (0x4, 0x8000, 0x6000, 0x1C00, 10),
        (0x5, 0x8000, 0x7000, 0x0800, 11),
        (0x6, 0x8000, 0x7000, 0x0C00, 10),
        (0x7, 0x8000, 0x7000, 0x0E00, 9),
        (0x8, 0x0000, 0x0080, 0x0000, 7),
        (0x9, 0x0000, 0x0080, 0x0040, 6),
        (0xA, 0x0000, 0x00C0, 0x0000, 6),
        (0xB, 0x0000, 0x0000, 0x00C0, 6),
        (0xC, 0x0000, 0x0080, 0x0000, 8),
        (0xD, 0x0000, 0x0080, 0x0040, 8),
        (0xE, 0x0000, 0x00C0, 0x0000, 8),
        (0xF, 0x0000, 0x0000, 0x00C0, 8),
    ] {
        let mut chip = vdp2(false);
        ramp(&mut chip);
        chip.write(reg::SPCTL, number);
        let code_mask: u16 = (1 << code) - 1;
        let field = |word: u16, mask: u16| {
            if mask == 0 {
                0
            } else {
                u8::try_from((word & mask) >> mask.trailing_zeros()).expect("three bits")
            }
        };
        for bit in 0..16 {
            let word = 1 << bit;
            let dot = chip.sprite_dot(word);
            assert_eq!(dot.priority_register, field(word, priority), "{number:X}");
            assert_eq!(dot.ratio_register, field(word, ratio), "{number:X}");
            assert_eq!(dot.colour, Colour::from_rgb555(word & code_mask));
            assert_eq!(dot.shadow, word & shadow != 0);
            assert!(!dot.direct);
            let kind = if number >= 8 && bit >= 8 {
                SpriteKind::Transparent
            } else if word & shadow != 0 {
                SpriteKind::BitShadow
            } else {
                SpriteKind::Colour
            };
            assert_eq!(dot.kind, kind, "{number:X} bit {bit}");
        }
        assert_eq!(chip.sprite_dot(0).kind, SpriteKind::Transparent);
        assert_eq!(
            chip.sprite_dot(code_mask - 1).kind,
            SpriteKind::NormalShadow
        );
        assert_eq!(chip.sprite_dot(code_mask).kind, SpriteKind::Colour);
        // The shadow bit as the sprite window.
        chip.write(reg::SPCTL, 0x10 | number);
        if shadow != 0 {
            let dot = chip.sprite_dot(0x8000);
            assert_eq!((dot.kind, dot.shadow), (SpriteKind::Transparent, true));
        }
        // The colour RAM offset adds to the top three bits.
        chip.write(reg::CRAOFB, 0x30);
        assert_eq!(chip.sprite_dot(1).colour, Colour::from_rgb555(0x301));
    }
}

#[test]
fn mixed_sprite_data_takes_colours_from_the_top_bit() {
    let mut chip = vdp2(false);
    ramp(&mut chip);
    chip.write(reg::SPCTL, 0x23);
    let dot = chip.sprite_dot(0xFC1F);
    assert_eq!(dot.kind, SpriteKind::Colour);
    assert!(dot.direct);
    assert_eq!((dot.priority_register, dot.ratio_register), (0, 0));
    assert_eq!(dot.colour, Colour::from_rgb555(0xFC1F));
    let dot = chip.sprite_dot(0x7123);
    assert!(!dot.direct);
    assert_eq!((dot.priority_register, dot.ratio_register), (3, 2));
    assert_eq!(dot.colour, Colour::from_rgb555(0x123));
    // Black is a colour here.
    assert_eq!(chip.sprite_dot(0x8000).kind, SpriteKind::Colour);
}

#[test]
fn eight_bit_pixels_fill_the_high_resolution_dots() {
    let mut chip = vdp2(false);
    ramp(&mut chip);
    chip.write(reg::SPCTL, 0xC);
    let colours = |chip: &Vdp2, bytes| {
        let mut line = [SpriteDot::default(); 4];
        chip.draw_sprites(&[0x1122, 0x3344], bytes, &mut line);
        line.map(|dot| dot.colour)
    };
    let entries = |entries: [u16; 4]| entries.map(Colour::from_rgb555);
    chip.write(reg::TVMD, 2);
    assert_eq!(colours(&chip, true), entries([0x11, 0x22, 0x33, 0x44]));
    assert_eq!(colours(&chip, false), entries([0x22, 0x22, 0x44, 0x44]));
    chip.write(reg::TVMD, 0);
    assert_eq!(colours(&chip, true), entries([0x11, 0x33, 0, 0]));
}

#[test]
fn equal_priorities_fall_back_to_the_order_of_the_layers() {
    let order = [
        Layer::Sprite,
        Layer::Rbg0,
        Layer::Nbg0,
        Layer::Nbg1,
        Layer::Nbg2,
        Layer::Nbg3,
    ];
    for priority in 1..8 {
        for (first, winner) in order.iter().enumerate() {
            // Every set of layers in which `winner` is the first in the order,
            // listed back to front.
            for set in 0..1 << (order.len() - first - 1) {
                let mut dots = vec![];
                for (at, layer) in order[first + 1..].iter().enumerate().rev() {
                    dots.push((*layer, if set >> at & 1 == 0 { priority } else { 0 }));
                }
                dots.push((*winner, priority));
                assert_eq!(front(&dots), *winner);
                if let Some((_, other)) = dots.first_mut().filter(|dot| dot.0 != *winner) {
                    *other = priority + 1;
                    assert_ne!(front(&dots), *winner);
                }
            }
        }
    }
    let rotation = [(Layer::Nbg1, 5), (Layer::Rbg1, 5), (Layer::Rbg0, 4)];
    assert_eq!(front(&rotation), Layer::Rbg1);
    assert_eq!(front(&order.map(|layer| (layer, 0))), Layer::Back);
}

#[test]
fn special_priority_works_per_plane_character_and_dot() {
    let mut chip = vdp2(false);
    chip.write(reg::PRINA, 0x0504);
    chip.write(reg::PRINB, 0x0702);
    chip.write(reg::SFSEL, 0b1010);
    // Code A has the bit for 2 and 3, code B the one for 4 and 5.
    chip.write(reg::SFCODE, 0x0402);
    for plane in 0..4 {
        let number = [4, 5, 2, 7][usize::from(plane)];
        for mode in 0..4 {
            chip.write(reg::SFPRMD, mode << (2 * plane));
            for special_priority in [false, true] {
                for code in 0..16 {
                    let dot = PlaneDot {
                        opaque: true,
                        special_priority,
                        code,
                        ..PlaneDot::default()
                    };
                    let matching = if plane & 1 == 0 { 2 } else { 4 };
                    let low = match mode {
                        0 => number & 1,
                        1 => u8::from(special_priority),
                        2 => u8::from(special_priority && code & !1 == matching),
                        _ => 0,
                    };
                    let registers = &chip.state().registers;
                    assert_eq!(registers.plane_priority(plane, &dot), number & 6 | low);
                    let clear = PlaneDot {
                        opaque: false,
                        ..dot
                    };
                    assert_eq!(registers.plane_priority(plane, &clear), 0);
                }
            }
        }
    }
}

#[test]
fn a_line_shows_sprites_planes_and_the_back_screen_by_priority() {
    let chip = picture(0b11, |chip| {
        ramp(chip);
        for (map, name) in [(reg::MPABN0, 0x10), (reg::MPABN1, 0x11)] {
            chip.write(map, name << 8 | name);
            let address = u32::from(name) * 0x4000;
            poke(chip, address, &[0, 0x0F0 + name]);
        }
        poke(chip, 0x100 * 32, &[0x1110]);
        poke(chip, 0x101 * 32, &[0x2202]);
        chip.write(reg::PRINA, 0x0203);
        chip.write(reg::PRISA, 0x0302);
        chip.write(reg::PRISB, 0x0000);
        chip.write(reg::SPCTL, 0);
    });
    let mut line = [Colour::default(); LINE_WIDTH];
    let back = Colour::from_rgb555(0x7FFF);
    let sprites = [0x4005, 0x0005, 0x8005, 0x0005, 0x0005, 0];
    assert_eq!(chip.draw_line(&sprites, false, back, &mut line), 320);
    let expected = [
        // A sprite of priority 3 over NBG0 of 3 and NBG1 of 2.
        5, // A sprite of priority 2 under NBG0.
        1, // A sprite of priority 0.
        1, // Transparent NBG0, then the sprite and NBG1 of equal priority.
        5, 5, 0x7FFF,
    ];
    assert_eq!(line[..6], expected.map(Colour::from_rgb555));
}

#[test]
fn peek_matches_read_without_latching_counters_or_clearing_tvstat() {
    let mut chip = Vdp2::new(Config {
        pal: false,
        version: 3,
    });
    chip.write(reg::TVMD, 0x8000);
    chip.write(reg::EXTEN, 0x0200);
    chip.write(reg::RAMCTL, 0x1000);
    chip.write(reg::VRSIZE, 0x8000);
    let mut dots = 42;
    let _ = chip.advance(&mut dots);
    chip.external_latch();
    let mut more = 17;
    let _ = chip.advance(&mut more);

    let before = *chip.state();
    assert_eq!(chip.peek(reg::TVMD), Some(0x8000));
    assert_eq!(chip.peek(reg::EXTEN), Some(0x0200));
    assert_eq!(chip.peek(reg::RAMCTL), Some(0x1000));
    assert_eq!(chip.peek(reg::VRSIZE), Some(0x8003));
    assert_eq!(chip.peek(reg::HCNT), Some(before.hcnt));
    assert_eq!(chip.peek(reg::VCNT), Some(before.vcnt));
    let tvstat = chip.peek(reg::TVSTAT).unwrap();
    assert_ne!(tvstat & tvstat::EXLTFG, 0);
    assert_eq!(chip.peek(reg::SPCTL), None);
    assert_eq!(*chip.state(), before);

    // Bus read of TVSTAT still clears EXLTFG.
    assert_eq!(chip.read(reg::TVSTAT), Some(tvstat));
    assert_eq!(chip.peek(reg::TVSTAT).unwrap() & tvstat::EXLTFG, 0);

    // With EXLTEN clear, peek(EXTEN) must not latch counters while read(EXTEN) does.
    chip.write(reg::EXTEN, 0x0000);
    let mut extra = 19;
    let _ = chip.advance(&mut extra);
    let before_exten = *chip.state();
    assert_eq!(chip.peek(reg::EXTEN), Some(0x0000));
    assert_eq!(*chip.state(), before_exten);
    assert_eq!(chip.read(reg::EXTEN), Some(0x0000));
    assert_ne!(chip.state().hcnt, before_exten.hcnt);
}

/// Identity projections, a split B half with names in B1 and characters
/// in B0, and a distinct cell for each parameter set.
fn rotating() -> Vdp2 {
    picture(0x10, |chip| {
        ramp(chip);
        chip.write(reg::RAMCTL, 0x12B0);
        chip.write(reg::RPTAU, 1);
        chip.write(reg::RPTAL, 0x8041); // bits 6 and 0 ignored
        for base in [0x3_0000, 0x3_0080] {
            for at in [16, 20, 28, 44, 76, 80] {
                poke(chip, base + at, &[1, 0]);
            }
        }
        chip.write(reg::MPABRA, 0x1918);
        chip.write(reg::MPABRB, 0x19);
        chip.write(reg::PRIR, 2);
        chip.write(reg::CRAOFB, 1);
        poke(chip, 0x6_0000, &[0, 0x2000]);
        poke(chip, 0x6_4000, &[0, 0x2001]);
        poke(chip, 0x4_0000, &[0x1234, 0x5678, 0x9ABC, 0xDEF0]);
        poke(chip, 0x4_0020, &[0xFEDC, 0xBA98]);
    })
}

fn rotated(chip: &Vdp2) -> [PlaneDot; 4] {
    let mut row = [PlaneDot::default(); 4];
    chip.draw_rotation(&mut row);
    row
}

#[test]
fn rotation_selects_a_map_and_palette_and_shares_priority_with_other_planes() {
    let mut chip = rotating();
    assert_eq!(rotated(&chip).map(|p| p.code), [1, 2, 3, 4]);
    chip.write(reg::RPMD, 1);
    assert_eq!(rotated(&chip).map(|p| p.code), [15, 14, 13, 12]);
    chip.write(reg::BGON, 0x11);
    chip.write(reg::PRINA, 2);
    chip.write(reg::PRISA, 2);
    poke(&mut chip, 0, &[0, 1]);
    poke(&mut chip, 32, &[0x5555]);
    let line = |chip: &Vdp2| {
        let mut line = [Colour::default(); LINE_WIDTH];
        chip.draw_line(&[7], false, Colour::default(), &mut line);
        [line[0], line[1]]
    };
    assert_eq!(line(&chip), [7, 0x10E].map(Colour::from_rgb555));
    chip.write(reg::PRINA, 3);
    assert_eq!(line(&chip), [5, 5].map(Colour::from_rgb555));
    for setting in [0x1230, 0x1280, 0x10B0] {
        chip.write(reg::RAMCTL, setting);
        assert!(rotated(&chip).iter().all(|dot| !dot.opaque));
    }
}

#[test]
fn signed_rotation_and_scale_project_around_the_centre() {
    let mut chip = rotating();
    // A quarter turn about (1,1) followed by a half-scale on Y about
    // the viewpoint (1,1) and a half-dot translation on X.
    poke(&mut chip, 0x3_001C, &[0, 0, 0xFFFF, 0, 0, 0, 1, 0, 0, 0]);
    poke(&mut chip, 0x3_0034, &[1, 1, 0, 0, 1, 1, 0]);
    poke(&mut chip, 0x3_0044, &[0, 0x8000]);
    poke(&mut chip, 0x3_0050, &[0, 0x8000]);
    assert_eq!(rotated(&chip).map(|p| p.code), [3, 11, 11, 0]);
    to_line(&mut chip, 1);
    assert_eq!(rotated(&chip).map(|p| p.code), [2, 10, 10, 0]);
}

#[test]
fn screen_over_wraps_or_clips_after_signed_projection() {
    let mut chip = rotating();
    chip.write(reg::MPCDRA, 0x1800);
    poke(&mut chip, 0x6_00FC, &[0, 0x2000]);
    poke(&mut chip, 0x3_0044, &[0xFFFF, 0x8000]); // -0.5
    assert_eq!(rotated(&chip).map(|p| p.code), [8, 1, 2, 3]);
    chip.write(reg::PLSZ, 2 << 10);
    assert!(!rotated(&chip)[0].opaque);
    poke(&mut chip, 0x3_0044, &[512, 0]);
    assert_eq!(rotated(&chip)[0].code, 15);
    chip.write(reg::PLSZ, 3 << 10);
    assert!(!rotated(&chip)[0].opaque);
}

#[test]
fn rotation_reload_is_per_axis_one_shot_and_independent_of_drawing() {
    let mut chip = rotating();
    poke(&mut chip, 0x3_0000, &[3, 0, 4, 0]);
    poke(&mut chip, 0x3_0080, &[5, 0, 6, 0]);
    chip.write(reg::RPRCTL, 0x0201);
    to_line(&mut chip, 1);
    assert_eq!(chip.state().rotation_origin, [[3072, 1024], [0, 6144]]);
    assert_eq!(chip.state().registers.get(reg::RPRCTL), 0);
    poke(&mut chip, 0x3_000C, &[0xFFFF, 0x8000]);
    let mut saved = Vdp2State::power_on();
    chip.save_scalars(&mut saved);
    for _ in 0..2 {
        to_line(&mut chip, 2);
        assert_eq!(chip.state().rotation_origin, [[2560, 2048], [0, 7168]]);
        chip.load_scalars(&saved);
    }
    to_field_start(&mut chip);
    assert_eq!(chip.state().rotation_origin, [[3072, 4096], [5120, 6144]]);
}

#[test]
fn unsupported_rotation_features_do_not_claim_a_complete_picture() {
    let mut chip = rotating();
    for (offset, value) in [
        (reg::RPMD, 2),
        (reg::RPMD, 3),
        (reg::KTCTL, 1),
        (reg::MZCTL, 0x10),
        (reg::WCTLC, 2),
        (reg::TVMD, 0x8080),
    ] {
        chip.write(offset, value);
        assert!(!chip.state().registers.rotation_supported());
        chip.write(offset, 0);
    }
    chip.write(reg::CHCTLB, 0x200);
    chip.write(reg::PLSZ, 1 << 10); // repeated outside character is cell-only
    assert!(!chip.state().registers.rotation_supported());
    chip.write(reg::PLSZ, 0);
    chip.write(reg::KTCTL, 0x100);
    assert!(chip.state().registers.rotation_supported());
    chip.write(reg::RPMD, 1);
    assert!(!chip.state().registers.rotation_supported());
}

#[test]
fn rbg0_bitmaps_fetch_the_selected_bank_and_palette_in_every_format() {
    for (code, format) in (0..).zip(FORMATS) {
        let mut chip = rotating();
        chip.write(reg::CHCTLB, (code << 12) | 0x200);
        chip.write(reg::MPOFR, 0x32);
        chip.write(reg::BMPNB, 0x32);
        chip.write(reg::RAMCTL, 0x13FF);
        chip.write(reg::CRAOFB, 0);

        poke(&mut chip, 0x3_00C4, &[4, 0]); // B starts four dots to the right
        for set in [0, 1] {
            let at = 0x4_0000 + u32::from(set) * 0x2_0000;
            poke(&mut chip, at ^ 0x2_0000, &[0; 16]);
            numbered(&mut chip, at, format, 8);
            chip.write(reg::RPMD, set);
            assert!(chip.state().registers.rotation_supported());
            let dots = rotated(&chip);
            for (i, dot) in (0..).zip(dots) {
                let index = 4 * u32::from(set) + i;
                let expected = match format {
                    Format::Palette16 | Format::Palette256 => {
                        Colour::from_rgb555(0x201 + u16::try_from(index).unwrap())
                    }
                    _ => numbered_colour(format, index),
                };
                assert_eq!(dot.colour, expected, "set {set} {format:?}");
                assert!(dot.opaque && dot.special_colour && dot.special_priority);
            }
        }
        chip.write(reg::RAMCTL, 0x133F); // B1 is no longer assigned
        assert!(!rotated(&chip)[0].opaque);
    }
}

#[test]
fn rbg0_bitmap_gradation_follows_projected_dot_order() {
    let mut chip = rotating();
    chip.write(reg::RAMCTL, 0x0230); // colour RAM mode 0, bitmap in B0
    chip.write(reg::CHCTLB, 0x200);
    chip.write(reg::MPOFR, 2);
    chip.write(reg::CRAOFB, 0);
    poke(&mut chip, 0x3_0044, &[3, 0]); // X = 3 - dot
    poke(&mut chip, 0x3_004C, &[0xFFFF, 0]);
    assert_eq!(mixed(&chip, &[]), [32, 24, 16, 8].map(|r| [r, 0, 0]));
    chip.write(reg::CCCTL, 0x9010); // gradation on RBG0
    chip.write(reg::CCRR, 31); // show the filtered colour alone
    assert_eq!(mixed(&chip, &[]), [32, 28, 22, 14].map(|r| [r, 0, 0]));
}

#[test]
fn rbg0_bitmap_bounds_apply_after_projection_and_ignore_plane_size() {
    let mut chip = rotating();
    chip.write(reg::RAMCTL, 0x1230);
    chip.write(reg::CHCTLB, 0x200);
    chip.write(reg::MPOFR, 2);
    chip.write(reg::PLSZ, 0x0300);
    poke(&mut chip, 0x3_0044, &[0xFFFF, 0, 256, 0]); // (-1, 256)
    poke(&mut chip, 0x4_00FE, &[0x000B]);
    poke(&mut chip, 0x5_0000, &[0x5678]);
    assert_eq!(rotated(&chip).map(|p| p.code), [11, 1, 2, 3]);
    chip.write(reg::PLSZ, 2 << 10);
    assert!(rotated(&chip).iter().all(|p| !p.opaque));
    chip.write(reg::PLSZ, 3 << 10);
    assert_eq!(rotated(&chip).map(|p| p.code), [0, 1, 2, 3]);
    chip.write(reg::CHCTLB, 0x600);
    chip.write(reg::PLSZ, 2 << 10);
    assert_eq!(rotated(&chip).map(|p| p.code), [0, 5, 6, 7]);
    let mut line = [Colour::default(); LINE_WIDTH];
    chip.draw_line(&[], false, Colour::default(), &mut line);
    assert_eq!(line[..4], [0, 0x105, 0x106, 0x107].map(Colour::from_rgb555));
    poke(&mut chip, 0x3_0044, &[512, 0, 0, 0]);
    assert!(!rotated(&chip)[0].opaque);
    poke(&mut chip, 0x3_0044, &[0, 0, 512, 0]);
    assert!(!rotated(&chip)[0].opaque);
}

#[test]
fn a_repeated_outside_character_uses_a_one_word_name_even_for_a_two_word_map() {
    let mut chip = rotating();
    chip.write(reg::PLSZ, 0x4400);
    chip.write(reg::PNCR, 0x0308); // character base 0x2000 and both special bits
    chip.write(reg::OVPNRA, 0x0400); // reverse X
    chip.write(reg::OVPNRB, 2);
    poke(&mut chip, 0x4_0040, &[0xBABE]);
    poke(&mut chip, 0x3_0044, &[0xFFFF, 0]);
    poke(&mut chip, 0x3_00C4, &[2048, 0]);
    let row = rotated(&chip);
    assert_eq!(row.map(|p| p.code), [1, 1, 2, 3]);
    assert!(row[0].special_priority && row[0].special_colour);
    assert!(!row[1].special_priority && !row[1].special_colour);
    chip.write(reg::RPMD, 1);
    assert_eq!(rotated(&chip).map(|p| p.code), [11, 10, 11, 14]);
    chip.write(reg::RAMCTL, 0x1280);
    assert!(!rotated(&chip)[0].opaque);
}

#[test]
fn rotation_byte_cells_use_craofb_and_can_show_colour_zero() {
    let mut chip = rotating();
    chip.write(reg::RAMCTL, 0x22B0);
    chip.write(reg::CHCTLB, 0x1000);
    poke(&mut chip, 0x4_0000, &[0x00A5, 0x5A00]);
    for (index, blue) in [(0x100, 1), (0x1A5, 2), (0x15A, 3)] {
        assert!(chip.write_colour_ram(4 * index, blue));
    }
    assert!(!rotated(&chip)[0].opaque);
    chip.write(reg::BGON, 0x1010);
    let row = rotated(&chip);
    assert!(row.iter().all(|dot| dot.opaque));
    assert_eq!(row.map(|dot| dot.colour.blue), [1, 2, 3, 1]);
}

/// A pair of equal-priority planes. The first is red and the second blue.
fn two_images() -> Vdp2 {
    picture(3, |chip| {
        chip.write(reg::MPABN1, 1);
        poke(chip, 0, &[0x1000, 0x100]);
        poke(chip, 0x4000, &[0, 0x101]);
        poke(chip, 0x2000, &[0x1110]);
        poke(chip, 0x2020, &[0x2202]);
        assert!(chip.write_colour_ram(2, 0x001F));
        assert!(chip.write_colour_ram(4, 0xFC00));
        chip.write(reg::PRINA, 0x0303);
        chip.write(reg::CCRNA, 0x1F0F);
        chip.write(reg::CCCTL, 1);
    })
}

fn mixed(chip: &Vdp2, sprites: &[u16]) -> [[u8; 3]; 4] {
    let mut line = [Colour::default(); LINE_WIDTH];
    chip.draw_line(sprites, false, chip.back_colour(), &mut line);
    core::array::from_fn(|i| [line[i].red, line[i].green, line[i].blue])
}

#[test]
fn the_top_enables_calculation_even_when_the_second_supplies_the_ratio() {
    let mut chip = two_images();
    chip.write(reg::BKTAL, 0x20);
    poke(&mut chip, 0x40, &[0x03E0]);
    to_field_start(&mut chip);
    assert_eq!(
        mixed(&chip, &[]),
        [[124, 0, 124], [124, 0, 124], [124, 124, 0], [0, 0, 248],]
    );
    chip.write(reg::CCCTL, 0x201);
    chip.write(reg::CCRLB, 0x1F00);
    assert_eq!(mixed(&chip, &[])[0], [0, 0, 248]);
    assert_eq!(mixed(&chip, &[])[2], [0, 248, 0]);
    chip.write(reg::CCCTL, 2);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
    assert_eq!(mixed(&chip, &[])[3], [0, 248, 0]);
}

#[test]
fn the_sprite_compares_resolved_priority_and_uses_its_own_ratio_selector() {
    let mut chip = two_images();
    chip.write(reg::PRISB, 4);
    chip.write(reg::CCCTL, 0x40);
    chip.write(reg::CCRSB, 0x0F00);
    assert!(chip.write_colour_ram(6, 0x03E0));
    // Type 0. Priority register 2, ratio register 3, palette entry 3.
    let sprite = [0x9803];
    for (condition, enabled) in [
        (0x0300, false),
        (0x0400, true),
        (0x1500, false),
        (0x1400, true),
        (0x2300, true),
        (0x2500, false),
        (0x3000, false),
    ] {
        chip.write(reg::SPCTL, condition);
        assert_eq!(
            mixed(&chip, &sprite)[0],
            if enabled { [124, 124, 0] } else { [0, 248, 0] }
        );
    }
    assert!(chip.write_colour_ram(6, 0x83E0));
    assert_eq!(mixed(&chip, &sprite)[0], [124, 124, 0]);
    chip.write(reg::PRISA, 3);
    chip.write(reg::SPCTL, 0x3020);
    chip.write(reg::CCRSA, 0x000F);
    assert_eq!(mixed(&chip, &[0x83E0])[0], [124, 124, 0]);
}

#[test]
fn scroll_calculation_can_depend_on_the_name_code_or_colour_msb() {
    let mut chip = two_images();
    chip.write(reg::SFCCMD, 1);
    assert_eq!(mixed(&chip, &[])[0], [124, 0, 124]);
    chip.write(reg::SFCCMD, 2);
    chip.write(reg::SFSEL, 1);
    chip.write(reg::SFCODE, 1);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
    chip.write(reg::SFCODE, 0x100);
    assert_eq!(mixed(&chip, &[])[0], [124, 0, 124]);
    poke(&mut chip, 0, &[0]);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
    chip.write(reg::SFCCMD, 3);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
    assert!(chip.write_colour_ram(2, 0x801F));
    assert_eq!(mixed(&chip, &[])[0], [124, 0, 124]);
}

#[test]
fn addition_saturates_before_the_top_screens_signed_offset() {
    let mut chip = two_images();
    assert!(chip.write_colour_ram(4, 0x7C1F));
    chip.write(reg::CCCTL, 0x101);
    chip.write(reg::CLOFEN, 3);
    chip.write(reg::CLOFSL, 1);
    chip.write(reg::COBR, 0xFFEC);
    chip.write(reg::COBG, 255);
    chip.write(reg::COBB, 0x100);
    chip.write(reg::COAG, 10);
    assert_eq!(mixed(&chip, &[])[0], [235, 255, 0]);
    assert_eq!(mixed(&chip, &[])[3], [248, 10, 248]);
}

#[test]
fn the_back_screen_latches_the_base_but_reads_each_lines_colour_from_vram() {
    let mut chip = picture(0, |chip| {
        chip.write(reg::BKTAU, 0x8007);
        chip.write(reg::BKTAL, 0xFFFF);
        poke(chip, 0x7_FFFE, &[0x801F]);
    });
    assert_eq!(chip.back_colour(), Colour::from_rgb555(31));
    chip.write(reg::BKTAL, 0x20);
    chip.write(reg::BKTAU, 0x8000);
    poke(&mut chip, 0, &[0x03E0]);
    to_line(&mut chip, 1);
    assert_eq!(mixed(&chip, &[])[0], [0, 248, 0]);
    let saved = *chip.state();
    poke(&mut chip, 2, &[0x7C00]);
    for _ in 0..2 {
        to_line(&mut chip, 2);
        assert_eq!(mixed(&chip, &[])[0], [0, 0, 248]);
        chip.load_scalars(&saved);
    }
    chip.write(reg::BKTAU, 0);
    chip.write(reg::CLOFEN, 0x20);
    chip.write(reg::COAG, 9);
    poke(&mut chip, 0x40, &[0x001F]);
    to_field_start(&mut chip);
    to_line(&mut chip, 3);
    assert_eq!(mixed(&chip, &[])[0], [248, 9, 0]);
}

#[test]
fn ratio_rounds_only_after_summing_and_zero_still_includes_the_second() {
    let mut chip = two_images();
    chip.write(reg::CCRNA, 0);
    assert_eq!(mixed(&chip, &[])[0], [240, 0, 7]);
    assert!(chip.write_colour_ram(4, 0x001F));
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
}

#[test]
fn colour_calculation_does_not_claim_unsupported_operands() {
    let mut chip = two_images();
    for (offset, value) in [
        (reg::WCTLD, 0x200),
        (reg::WCTLD, 0x800),
        (reg::WCTLD, 0x2000),
        (reg::TVMD, 0x8002),
    ] {
        chip.write(offset, value);
        assert!(!chip.state().registers.colour_supported());
        chip.write(reg::CCCTL, 0x0300);
        assert!(chip.state().registers.colour_supported());
        chip.write(offset, 0);
        chip.write(reg::CCCTL, 1);
    }
    chip.write(reg::SFCCMD, 2);
    chip.write(reg::CHCTLA, 0x0030);
    assert!(!chip.state().registers.colour_supported());
    chip.write(reg::CCCTL, 2);
    assert!(chip.state().registers.colour_supported());
}

#[test]
fn the_winner_selects_line_insertion_and_only_the_winner_enables_the_mix() {
    let mut chip = two_images();
    chip.write(reg::RAMCTL, 0x1000);
    chip.write(reg::LCTAL, 0x40);
    chip.write(reg::BKTAL, 0x41);
    poke(&mut chip, 0x80, &[0xFC03]);
    assert!(chip.write_colour_ram(0x806, 0x03E0));
    chip.write(reg::LNCLEN, 1);
    chip.write(reg::CCCTL, 3);
    to_field_start(&mut chip);
    assert!(chip.state().registers.colour_supported());
    // NBG0 beats NBG1 at equal priority. At dot 3 only NBG1 is visible.
    assert_eq!(mixed(&chip, &[])[0], [124, 124, 0]);
    assert_eq!(mixed(&chip, &[])[3], [0, 0, 0]);
    chip.write(reg::CCCTL, 0x20);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
    chip.write(reg::CCCTL, 0x203);
    chip.write(reg::CCRLB, 0x001F);
    chip.write(reg::LNCLEN, 2);
    assert_eq!(mixed(&chip, &[])[0], [0, 0, 248]);
    assert_eq!(mixed(&chip, &[])[3], [0, 248, 0]);
    chip.write(reg::PRISA, 4);
    chip.write(reg::SPCTL, 0x0420);
    chip.write(reg::CCCTL, 0x240);
    chip.write(reg::LNCLEN, 0x20);
    assert_eq!(mixed(&chip, &[0xFC00])[0], [0, 248, 0]);
    chip.write(reg::LNCLEN, 0x40);
    assert_eq!(mixed(&chip, &[0xFC00])[0], [124, 0, 124]);
}

#[test]
fn line_colour_latches_the_base_and_follows_mode_changes_across_vram_wrap() {
    let mut chip = picture(0, |chip| {
        chip.write(reg::LCTAU, 0x8007);
        chip.write(reg::LCTAL, 0xFFFF);
        poke(chip, 0x7_FFFE, &[0xFFFF]);
        assert!(chip.write_colour_ram(0x7FE, 0x001F));
        assert!(chip.write_colour_ram(0, 0x03E0));
    });
    assert_eq!(chip.line_colour(), Colour::from_rgb555(31));
    chip.write(reg::LCTAL, 0x80);
    chip.write(reg::LCTAU, 0x8000);
    let saved = *chip.state();
    for _ in 0..2 {
        to_line(&mut chip, 1);
        assert_eq!(chip.line_colour(), Colour::from_rgb555(0x3E0));
        chip.load_scalars(&saved);
    }
    chip.write(reg::LCTAU, 0);
    to_line(&mut chip, 1);
    assert_eq!(chip.state().line_word, 0x3_FFFF);
    to_field_start(&mut chip);
    to_line(&mut chip, 4);
    assert_eq!(chip.state().line_word, 0x80);
    chip.write(reg::RAMCTL, 0x2000);
    chip.write(reg::CRAOFA, 0x77);
    chip.write(reg::CRAOFB, 0x77);
    poke(&mut chip, 0x100, &[0x401]);
    assert!(chip.write_colour_ram(4, 0x0012));
    assert!(chip.write_colour_ram(6, 0x3456));
    let colour = chip.line_colour();
    assert_eq!([colour.red, colour.green, colour.blue], [0x56, 0x34, 0x12]);
}

#[test]
fn shadow_respects_priority_and_halves_the_result_after_offset() {
    let mut chip = two_images();
    chip.write(reg::CLOFEN, 1);
    chip.write(reg::COAR, 21);
    chip.write(reg::SDCTL, 1);
    for (priority, red) in [(0, 145), (2, 145), (3, 72), (4, 72)] {
        chip.write(reg::PRISA, priority);
        assert_eq!(mixed(&chip, &[0x7FE])[0][0], red);
    }
    chip.write(reg::SPCTL, 2);
    assert_eq!(mixed(&chip, &[0x8000])[0], [145, 0, 124]);
    chip.write(reg::SDCTL, 0x101);
    assert_eq!(mixed(&chip, &[0x8000])[0], [72, 0, 62]);
    chip.write(reg::SDCTL, 0);
    assert_eq!(mixed(&chip, &[0x87FE])[0], [145, 0, 124]);
    assert_eq!(mixed(&chip, &[0x8001])[0], [124, 0, 0]);
    chip.write(reg::SPCTL, 0x12);
    assert_eq!(mixed(&chip, &[0x8001])[0], [248, 0, 0]);
    chip.write(reg::BGON, 0);
    chip.write(reg::SDCTL, 0x20);
    poke(&mut chip, 0, &[0x3E0]);
    chip.write(reg::PRISA, 0);
    assert_eq!(mixed(&chip, &[0x7FE])[0], [0, 248, 0]);
    chip.write(reg::PRISA, 1);
    assert_eq!(mixed(&chip, &[0x7FE])[0], [0, 124, 0]);
}

#[test]
fn extended_calculation_uses_lower_screen_enables_and_the_third_format() {
    let mut chip = two_images();
    chip.write(reg::BKTAL, 0x20);
    poke(&mut chip, 0x40, &[0x03E0]);
    to_field_start(&mut chip);
    chip.write(reg::CCCTL, 0x403);
    chip.write(reg::SFCCMD, 4); // NBG1 has no special bit. Only a winner tests it.
    assert!(chip.state().registers.colour_supported());
    assert_eq!(mixed(&chip, &[])[0], [124, 62, 62]);
    assert_eq!(mixed(&chip, &[])[3], [0, 0, 248]);
    chip.write(reg::CCCTL, 0x401);
    assert_eq!(mixed(&chip, &[])[0], [124, 0, 124]);
    chip.write(reg::CCCTL, 0x603);
    assert_eq!(mixed(&chip, &[])[0], [0, 124, 124]);
    chip.write(reg::CCCTL, 0x503);
    assert_eq!(mixed(&chip, &[])[0], [248, 124, 124]);

    // The sprite uses 0:32 so the result exposes the lower calculation.
    chip.write(reg::PRISA, 4);
    chip.write(reg::SPCTL, 0x420);
    chip.write(reg::CCRSA, 31);
    chip.write(reg::CCCTL, 0x441);
    let sprites = [0x83E0; 4];
    assert_eq!(mixed(&chip, &sprites)[0], [124, 0, 124]);
    chip.write(reg::RAMCTL, 0x1000);
    assert_eq!(mixed(&chip, &sprites)[0], [248, 0, 0]); // palette third
    assert_eq!(mixed(&chip, &sprites)[2], [124, 124, 0]); // RGB BACK third
    // When the sprite ranks third its own format decides if it contributes.
    chip.write(reg::CCCTL, 0x603);
    chip.write(reg::PRISA, 2);
    assert!(chip.write_colour_ram(6, 0x03E0));
    assert_eq!(mixed(&chip, &sprites)[0], [0, 124, 124]);
    assert_eq!(mixed(&chip, &[3])[0], [0, 0, 248]);
    chip.write(reg::PRISA, 4);
    chip.write(reg::CCCTL, 0x441);
    chip.write(reg::RAMCTL, 0x2000);
    assert!(chip.write_colour_ram(4, 0));
    assert!(chip.write_colour_ram(6, 251));
    assert!(chip.write_colour_ram(8, 255));
    assert!(chip.write_colour_ram(10, 0));
    assert_eq!(mixed(&chip, &sprites)[0], [251, 0, 0]);
    assert_eq!(mixed(&chip, &sprites)[2], [125, 124, 0]);
    chip.write(reg::CCCTL, 0x401);
    assert_eq!(mixed(&chip, &sprites)[0], [0, 248, 0]);
}

#[test]
fn gradation_filters_the_designated_screen_before_priority() {
    let mut chip = two_images();
    poke(&mut chip, 0x2000, &[0x1231]);
    assert!(chip.write_colour_ram(6, 0x03E0));
    chip.write(reg::CCRNA, 31);
    // NBG0 first, with EXCCEN also set. Repeat dot zero at the left edge (M9).
    chip.write(reg::CCCTL, 0xA403);
    assert!(chip.state().registers.colour_supported());
    assert_eq!(
        mixed(&chip, &[]),
        [[248, 0, 0], [124, 0, 124], [62, 124, 62], [124, 62, 62]]
    );
    // NBG0 behind both the sprite and NBG1 at dot 0, then second.
    chip.write(reg::PRINA, 0x0403);
    chip.write(reg::PRISA, 5);
    chip.write(reg::SPCTL, 0x520);
    chip.write(reg::CCRSA, 31);
    chip.write(reg::CCRNA, 0x1F1F);
    chip.write(reg::CCCTL, 0xA043);
    assert_eq!(
        mixed(&chip, &[0x83E0]),
        [[0, 0, 248], [124, 0, 124], [62, 124, 62], [124, 62, 62]]
    );
    // A sprite can itself be the selected screen.
    chip.write(reg::CCCTL, 0x8040);
    assert_eq!(mixed(&chip, &[0x801F, 0xFC00])[1], [124, 0, 124]);
}

#[test]
fn gradation_requires_a_valid_selection_in_normal_display_and_cram_zero() {
    let mut chip = two_images();
    for selection in 0..8 {
        chip.write(reg::CCCTL, 0x8001 | selection << 12);
        assert_eq!(
            chip.state().registers.colour_supported(),
            !matches!(selection, 3 | 7)
        );
    }
    chip.write(reg::CCCTL, 0xA001);
    for mode in [0x1000, 0x2000] {
        chip.write(reg::RAMCTL, mode);
        assert!(!chip.state().registers.colour_supported());
    }
    chip.write(reg::RAMCTL, 0);
    chip.write(reg::TVMD, 0x8002);
    assert!(!chip.state().registers.colour_supported());
    chip.write(reg::CCCTL, 0x401);
    assert!(!chip.state().registers.colour_supported());
}

#[test]
fn inserting_line_colour_changes_the_lower_weights_in_table_12_2() {
    let mut chip = two_images();
    chip.write(reg::LCTAL, 0x40);
    chip.write(reg::BKTAL, 0x41);
    poke(&mut chip, 0x80, &[3, 0x001F]);
    assert!(chip.write_colour_ram(6, 0x03E0));
    chip.write(reg::LNCLEN, 1);
    chip.write(reg::CCRLB, 31);
    to_field_start(&mut chip);
    // The line ratio exposes the entire lower calculation. Green LNCL,
    // blue NBG1, red BACK. In mode 0 the denominator stays four.
    for (control, expected) in [
        (0x603, [0, 248, 0]),
        (0x621, [0, 124, 124]),
        (0x623, [0, 124, 62]),
    ] {
        chip.write(reg::CCCTL, control);
        assert!(chip.state().registers.colour_supported());
        assert_eq!(mixed(&chip, &[])[0], expected);
        // BACK is third here. Bit 5 cannot turn on a fourth contribution.
        assert_eq!(
            mixed(&chip, &[])[2],
            if control == 0x603 {
                [0, 248, 0]
            } else {
                [124, 124, 0]
            }
        );
    }
    chip.write(reg::RAMCTL, 0x1000);
    assert_eq!(mixed(&chip, &[])[0], [0, 248, 0]); // palette third
    // Put a direct blue sprite between the planes. The fourth image
    // is a palette dot at x=0 and RGB BACK at x=2.
    chip.write(reg::PRINA, 0x0103);
    chip.write(reg::PRISA, 2);
    chip.write(reg::SPCTL, 0x20);
    chip.write(reg::CCCTL, 0x661);
    let row = mixed(&chip, &[0xFC00; 4]);
    assert_eq!(row[0], [0, 124, 124]);
    assert_eq!(row[2], [62, 124, 62]);
    chip.write(reg::CCCTL, 0x621);
    assert_eq!(mixed(&chip, &[0xFC00; 4])[2], [0, 124, 124]);
    // Gradation excludes both line insertion and extended calculation.
    chip.write(reg::RAMCTL, 0);
    chip.write(reg::CCCTL, 0xA623);
    assert_eq!(mixed(&chip, &[])[0], [248, 0, 0]);
}

#[test]
fn double_density_line_colour_alternates_parity_and_steps_two_words() {
    let mut chip = picture(0, |chip| {
        chip.write(reg::TVMD, 0x80C0);
        chip.write(reg::LCTAU, 0x8003);
        chip.write(reg::LCTAL, 0xFFFE);
    });
    let first = chip.state().odd_field;
    for odd in [first, !first] {
        assert_eq!(chip.state().odd_field, odd);
        let parity = u32::from(!odd);
        assert_eq!(chip.state().line_word, 0x3_FFFE + parity);
        to_line(&mut chip, 1);
        assert_eq!(chip.state().line_word, parity);
        to_line(&mut chip, 2);
        assert_eq!(chip.state().line_word, 2 + parity);
        to_field_start(&mut chip);
    }
}
