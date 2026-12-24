// SPDX-License-Identifier: MPL-2.0
//! Video output window and texture memory paths. The register values are those
//! `KallistiOS` programs for its modes; the expected windows follow from the mode
//! names (resolution and lines) and the address pairs from Marcus Comstedt's
//! table of both paths.
use top_holly::core_regs::{
    CoreRegs, FB_R_CTRL, FB_R_SIZE, FB_R_SOF1, FB_R_SOF2, FbReadDepth, SPG_CONTROL, SPG_HBLANK,
    SPG_LOAD, SPG_VBLANK, VO_BORDER_COL, VO_CONTROL, VO_STARTX, VO_STARTY,
};
use top_holly::sb::Interrupts;
use top_holly::spg::Spg;
use top_holly::vo::{Dot, Picture, border_colour, clock_divider, dot, pieces};
use top_holly::vram::{self, Path, SIZE};

/// Display enable with the 5-6-5 layout.
const ENABLE_565: u32 = 0x5;
const LINE_DOUBLE: u32 = 0x2;
const VGA_CLOCK: u32 = 0x0080_0000;
const PIXEL_DOUBLE: u32 = 0x0016_0100;
const PIXEL_SINGLE: u32 = 0x0016_0000;

fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

fn size(words: u32, lines: u32, skip: u32) -> u32 {
    (skip << 20) | ((lines - 1) << 10) | (words - 1)
}

fn registers(rows: &[(u32, u32)]) -> CoreRegs {
    let mut regs = CoreRegs::power_on();
    for &(offset, value) in rows {
        assert!(regs.write(offset, value).is_none());
    }
    regs
}

/// 640 by 480 on VGA.
fn vga() -> CoreRegs {
    registers(&[
        (SPG_LOAD, pair(524, 857)),
        (SPG_CONTROL, 0x100),
        (SPG_HBLANK, pair(126, 837)),
        (SPG_VBLANK, pair(36, 516)),
        (VO_STARTX, 172),
        (VO_STARTY, pair(40, 40)),
        (VO_CONTROL, PIXEL_SINGLE),
        (FB_R_CTRL, VGA_CLOCK | ENABLE_565),
        (FB_R_SIZE, size(320, 480, 1)),
        (FB_R_SOF1, 0x20_0000),
        (VO_BORDER_COL, 0x0112_3456),
    ])
}

/// Raster at `line` and `clock` of field 1.
fn at(regs: &CoreRegs, line: u32, clock: u32) -> Spg {
    let mut spg = Spg::default();
    spg.advance(regs, &mut Interrupts::default(), line * 858 + clock);
    assert_eq!((spg.line(), spg.clock()), (line, clock));
    spg
}

#[test]
fn vga_picture() {
    let regs = vga();
    assert_eq!(clock_divider(&regs), 1);
    assert_eq!(border_colour(&regs), 0x0012_3456);
    let picture = Picture::new(&regs, false);
    assert_eq!((picture.width, picture.height), (640, 480));
    assert_eq!((picture.first_clock, picture.end_clock()), (172, 812));
    assert_eq!((picture.first_line, picture.end_line()), (40, 520));
    assert_eq!(picture.stride, 1280);
    assert_eq!(picture.line_start(39), None);
    assert_eq!(picture.line_start(40), Some(0x20_0000));
    assert_eq!(picture.line_start(519), Some(0x20_0000 + 479 * 1280));
    assert_eq!(picture.line_start(520), None);
}

#[test]
fn dots_of_the_vga_picture() {
    let mut regs = vga();
    for (line, clock, expected) in [
        (0, 400, Dot::Black),   // Vertical blanking.
        (38, 125, Dot::Black),  // Horizontal blanking.
        (38, 400, Dot::Border), // Between blanking and picture.
        (40, 126, Dot::Border),
        (40, 171, Dot::Border),
        (40, 172, Dot::Pixel(0x20_0000)),
        (41, 173, Dot::Pixel(0x20_0502)),
        (40, 811, Dot::Pixel(0x20_04FE)),
        (40, 812, Dot::Border),
        (40, 837, Dot::Black),
        // The model's choice for U-5231.
        (519, 172, Dot::Pixel(0x20_0000 + 479 * 1280)),
        (520, 172, Dot::Black),
    ] {
        let spg = at(&regs, line, clock);
        assert_eq!(dot(&regs, &spg), expected, "line {line} clock {clock}");
    }
    let spg = at(&regs, 40, 172);
    regs.write(FB_R_CTRL, VGA_CLOCK);
    assert_eq!(dot(&regs, &spg), Dot::Border);
    regs.write(FB_R_CTRL, VGA_CLOCK | ENABLE_565);
    regs.write(VO_CONTROL, PIXEL_SINGLE | 0x8);
    assert_eq!(dot(&regs, &spg), Dot::Border);
}

#[test]
fn low_resolution_doubles_pixels_and_lines() {
    let mut regs = vga();
    regs.write(VO_CONTROL, PIXEL_DOUBLE);
    regs.write(FB_R_CTRL, VGA_CLOCK | ENABLE_565 | LINE_DOUBLE);
    regs.write(FB_R_SIZE, size(160, 240, 1));
    let picture = Picture::new(&regs, false);
    assert_eq!((picture.width, picture.height), (320, 240));
    // The window on the screen stays that of 640 by 480.
    assert_eq!((picture.end_clock(), picture.end_line()), (812, 520));
    assert_eq!(picture.line_start(41), picture.line_start(40));
    assert_eq!(picture.line_start(42), Some(0x20_0000 + 640));
    for (clock, offset) in [(172, 0), (173, 0), (174, 2), (811, 638)] {
        let spg = at(&regs, 40, clock);
        assert_eq!(dot(&regs, &spg), Dot::Pixel(0x20_0000 + offset));
    }
}

#[test]
fn interlaced_fields() {
    // 640 by 480 interlaced NTSC: each field skips the lines of the other.
    let regs = registers(&[
        (SPG_LOAD, pair(524, 857)),
        (SPG_CONTROL, 0x150),
        (SPG_HBLANK, pair(126, 837)),
        (SPG_VBLANK, pair(36, 516)),
        (VO_STARTX, 164),
        (VO_STARTY, pair(19, 18)),
        (VO_CONTROL, PIXEL_SINGLE),
        (FB_R_CTRL, ENABLE_565),
        (FB_R_SIZE, size(320, 240, 321)),
        (FB_R_SOF1, 0),
        (FB_R_SOF2, 1280),
    ]);
    assert_eq!(clock_divider(&regs), 2);
    let (one, two) = (Picture::new(&regs, false), Picture::new(&regs, true));
    assert_eq!((one.width, one.height, one.stride), (640, 240, 2560));
    assert_eq!((one.first_line, two.first_line), (18, 19));
    assert_eq!(
        (one.line_start(18), one.line_start(19)),
        (Some(0), Some(2560))
    );
    assert_eq!((two.line_start(18), two.line_start(19)), (None, Some(1280)));
    // Field 2 starts after the 263 lines of field 1.
    let mut spg = Spg::default();
    spg.advance(&regs, &mut Interrupts::default(), (263 + 19) * 858 + 164);
    assert!(spg.field2());
    assert_eq!(dot(&regs, &spg), Dot::Pixel(1280));
}

#[test]
fn width_follows_the_layout() {
    let mut regs = vga();
    for (layout, words, depth) in [
        (0x0, 320, FbReadDepth::Rgb0555),
        (0x4, 320, FbReadDepth::Rgb565),
        (0x8, 480, FbReadDepth::Rgb888),
        (0xC, 640, FbReadDepth::Rgb0888),
    ] {
        regs.write(FB_R_CTRL, layout | 1);
        regs.write(FB_R_SIZE, size(words, 480, 1));
        let picture = Picture::new(&regs, false);
        assert_eq!((picture.width, picture.depth), (640, depth));
        assert_eq!(picture.stride, words * 4);
    }
}

#[test]
fn texture_memory_paths() {
    // 64-bit offset and 32-bit offset of the same cell.
    for (wide, narrow) in [
        (0x00_0000, 0x00_0000),
        (0x00_0004, 0x40_0000),
        (0x00_0008, 0x00_0004),
        (0x7F_FFF8, 0x3F_FFFC),
        (0x7F_FFFC, 0x7F_FFFC),
    ] {
        assert_eq!(Path::Wide.place(wide), Path::Narrow.place(narrow));
        assert_eq!(Path::Wide.place(wide + 3), Path::Narrow.place(narrow + 3));
        assert_eq!(
            Path::Narrow.place(narrow + SIZE),
            Path::Narrow.place(narrow)
        );
    }

    let mut memory = vec![0; SIZE as usize];
    vram::write(&mut memory[..], Path::Wide, 8, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(vram::read(&memory, Path::Narrow, 0x00_0004), [1, 2, 3, 4]);
    assert_eq!(vram::read(&memory, Path::Narrow, 0x40_0004), [5, 6, 7, 8]);
    assert_eq!(vram::read(&memory, Path::Narrow, 0x40_0006), [7, 8]);
    assert_eq!(vram::read(&memory, Path::Narrow, 0x40_0007), [8]);

    // A burst on the 32-bit path stays inside its bank.
    let burst: Vec<u8> = (0..32).collect();
    vram::write(&mut memory[..], Path::Narrow, 0x40_0100, &burst);
    assert_eq!(
        vram::read::<32>(&memory, Path::Narrow, 0x40_0100)[..],
        burst[..]
    );
    assert_eq!(vram::read(&memory, Path::Wide, 0x20C), [4, 5, 6, 7]);
    assert_eq!(vram::read(&memory, Path::Wide, 0x208), [0; 4]);

    // Halfwords change half a word; bytes change nothing (U-5230).
    vram::write(&mut memory[..], Path::Wide, 10, &[9, 9]);
    vram::write(&mut memory[..], Path::Wide, 8, &[7]);
    assert_eq!(vram::read(&memory, Path::Wide, 8), [1, 2, 9, 9]);
}

#[test]
fn pieces_are_the_dots_of_a_line() {
    let vga = vga();
    let mut ntsc = CoreRegs::power_on();
    for (offset, value) in [
        (SPG_LOAD, pair(524, 857)),
        (SPG_CONTROL, 0x150),
        (SPG_HBLANK, pair(126, 837)),
        (SPG_VBLANK, pair(36, 516)),
        (VO_STARTX, 164),
        (VO_STARTY, pair(18, 18)),
        (VO_CONTROL, PIXEL_DOUBLE),
        (FB_R_CTRL, ENABLE_565),
        (FB_R_SIZE, size(320, 240, 321)),
        (FB_R_SOF2, 1280),
    ] {
        ntsc.write(offset, value);
    }
    // A picture that goes on after the end of the line.
    let mut wide = vga;
    wide.write(VO_STARTX, 800);
    for (regs, field2) in [(&vga, false), (&ntsc, false), (&ntsc, true), (&wide, false)] {
        for line in [0, 17, 18, 40, 257, 262, 519, 524] {
            let mut next = 0;
            for piece in pieces(regs, field2, line) {
                assert_eq!(piece.clocks.start, next);
                next = piece.clocks.end;
                let picture = Picture::new(regs, field2);
                for clock in piece.clocks.clone() {
                    let shown = match piece.first {
                        Dot::Pixel(first) => {
                            let pixel = (clock - piece.clocks.start) / picture.pixel_clocks;
                            Dot::Pixel(first + 2 * pixel)
                        }
                        other => other,
                    };
                    assert_eq!(dot(regs, &Spg::at(field2, line, clock)), shown);
                }
            }
            assert_eq!(next, 858, "line {line}");
        }
    }
}

#[test]
fn the_next_field_starts_after_the_lines_that_are_left() {
    let mut regs = vga();
    for (control, fields) in [(0x100, [525, 525, 525]), (0x150, [263, 262, 263])] {
        regs.write(SPG_CONTROL, control);
        let mut spg = Spg::default();
        for lines in fields {
            assert_eq!(spg.clocks_to_field(&regs), lines * 858);
            spg.advance(&regs, &mut Interrupts::default(), 3 * 858 + 5);
            let left = spg.clocks_to_field(&regs);
            assert_eq!(left, (lines - 3) * 858 - 5);
            spg.advance(&regs, &mut Interrupts::default(), left);
            assert_eq!((spg.line(), spg.clock()), (0, 0));
        }
    }
    // A field that became shorter ends with its line.
    let mut spg = Spg::at(false, 300, 850);
    regs.write(SPG_LOAD, pair(261, 857));
    regs.write(SPG_CONTROL, 0x100);
    assert_eq!(spg.clocks_to_field(&regs), 8);
    spg.advance(&regs, &mut Interrupts::default(), 8);
    assert_eq!((spg.line(), spg.clock()), (0, 0));
}
