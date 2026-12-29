// SPDX-License-Identifier: MPL-2.0
//! # Holly video output: picture window, border and pixel doubling
//!
//! ## Overview
//!
//! For every pixel clock the output shows one of three things: black during
//! blanking, the border colour, or a pixel of the frame buffer. This module
//! works out which one, and where the pixel is in texture memory (32-bit
//! path). It does not convert pixels to colours: the frame-buffer read-out is
//! a separate step.
//!
//! The raster position comes from [`crate::spg::Spg`].
//!
//! ## Register map
//!
//! No register of its own. It reads, all from `core_regs.rs`:
//!
//! | Register | Use |
//! |---|---|
//! | `FB_R_CTRL` | display enable, line doubling, pixel layout, clock select |
//! | `FB_R_SOF1`, `FB_R_SOF2` | first pixel of field 1 and of field 2 |
//! | `FB_R_SIZE` | words per line, lines per field, distance between lines |
//! | `VO_STARTX`, `VO_STARTY` | first clock and first line of the picture |
//! | `VO_CONTROL` | blank picture, pixel doubling |
//! | `VO_BORDER_COL` | border colour |
//!
//! ## Behaviour and quirks
//!
//! 1. **The cable decides nothing here.** VGA, NTSC and PAL differ only in the
//!    register values that the program writes after it read the cable sense
//!    lines. (official \[1], confidence high)
//! 2. **Pixel clock.** 27 MHz with `FB_R_CTRL` bit 23 set, half of it
//!    otherwise. (official \[1], confidence high)
//! 3. **Pixel doubling** (`VO_CONTROL` bit 8) makes a pixel two clocks wide.
//!    (official \[1], \[2], confidence high)
//! 4. **Line doubling** (`FB_R_CTRL` bit 1) shows every line twice, so the
//!    picture has twice the lines of `FB_R_SIZE`. (community \[2], and \[3]
//!    programs 240 lines for a VGA picture of 480; confidence medium)
//! 5. **Fields.** Field 2 of an interlaced frame uses `FB_R_SOF2` and the high
//!    half of `VO_STARTY`; everything else uses `FB_R_SOF1` and the low half.
//!    `FB_R_SIZE` counts the lines of one field. (community \[2], confidence
//!    high)
//! 6. **Distance between lines.** `FB_R_SIZE` holds the words of a line minus
//!    one and the words to skip plus one, so the sum of the two fields is the
//!    distance. (official \[1], confidence high)
//! 7. **Display off.** Without `FB_R_CTRL` bit 0, or with `VO_CONTROL` bit 3
//!    set, the border colour fills the picture window. (community \[2],
//!    confidence medium)
//! 8. **Picture over blanking.** Public software programs windows that end
//!    after the start of blanking. This model shows the picture there; the
//!    border stops at the blanking. (provisional, U-5231)
//!
//! ## Known unknowns
//!
//! - U-5231, for quirk 8.
//! - U-5841, for 16 MiB NAOMI narrow-view page and bank addressing during
//!   scanout.
//! - The strip buffer (`FB_R_CTRL` bits 22:16), the chroma key and the clock
//!   delay of `VO_CONTROL` are not implemented.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, §8.4.2 "CORE registers".
//! 2. Marcus Comstedt, *Dreamcast Programming*, "`PowerVR`".
//!    <https://mc.pp.se/dc/pvr.html>
//! 3. `KallistiOS`, `kernel/arch/dreamcast/hardware/video.c`,
//!    <https://github.com/KallistiOS/KallistiOS>: register values of the
//!    NTSC, PAL and VGA modes.
//! 4. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

use core::ops::Range;

use crate::core_regs::{
    CoreRegs, FB_R_CTRL, FB_R_SIZE, FB_R_SOF1, FB_R_SOF2, FbRCtrl, FbRSize, FbReadDepth,
    SPG_HBLANK, SpgPair, VO_BORDER_COL, VO_CONTROL, VO_STARTX, VO_STARTY, VoControl,
};
use crate::spg::{Spg, line_clocks};
use crate::vram::VramGeometry;

/// Bytes of a pixel in the frame buffer.
#[must_use]
pub const fn pixel_bytes(depth: FbReadDepth) -> u32 {
    match depth {
        FbReadDepth::Rgb0555 | FbReadDepth::Rgb565 => 2,
        FbReadDepth::Rgb888 => 3,
        FbReadDepth::Rgb0888 => 4,
    }
}

/// Clocks of the 27 MHz video clock per pixel clock (quirk 2).
#[must_use]
pub fn clock_divider(regs: &CoreRegs) -> u32 {
    if FbRCtrl(regs.read(FB_R_CTRL)).vclk_undivided() {
        1
    } else {
        2
    }
}

/// Border colour, 8 bits each of red, green and blue from bit 23 down.
#[must_use]
pub fn border_colour(regs: &CoreRegs) -> u32 {
    regs.read(VO_BORDER_COL) & 0x00FF_FFFF
}

/// The picture window of one field and the frame buffer behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// First pixel clock of the line that shows the picture.
    pub first_clock: u32,
    /// Pixel clocks per pixel, 1 or 2.
    pub pixel_clocks: u32,
    /// Pixels per line.
    pub width: u32,
    /// First line of the field that shows the picture.
    pub first_line: u32,
    /// Raster lines per frame-buffer line, 1 or 2.
    pub line_repeat: u32,
    /// Frame-buffer lines per field.
    pub height: u32,
    /// Texture memory offset (32-bit path) of the first pixel.
    pub start: u32,
    /// Bytes from one line to the next.
    pub stride: u32,
    /// Pixel layout.
    pub depth: FbReadDepth,
}

impl Picture {
    /// The window the registers describe. `field2` is true in field 2 of an
    /// interlaced frame.
    #[must_use]
    pub fn new(regs: &CoreRegs, field2: bool) -> Self {
        let control = FbRCtrl(regs.read(FB_R_CTRL));
        let size = FbRSize(regs.read(FB_R_SIZE));
        let start_y = SpgPair(regs.read(VO_STARTY));
        let depth = control.depth();
        let (first_line, start) = if field2 {
            (start_y.high(), regs.read(FB_R_SOF2))
        } else {
            (start_y.low(), regs.read(FB_R_SOF1))
        };
        Self {
            first_clock: regs.read(VO_STARTX) & 0x3FF,
            pixel_clocks: 1 + u32::from(VoControl(regs.read(VO_CONTROL)).pixel_double()),
            width: (size.x_size() + 1) * 4 / pixel_bytes(depth),
            first_line,
            line_repeat: 1 + u32::from(control.line_double()),
            height: size.y_size() + 1,
            // The address counts bytes and is aligned to a word.
            start: start & 0x00FF_FFFC,
            stride: (size.x_size() + size.modulus()) * 4,
            depth,
        }
    }

    /// The window the registers describe, wrapping [`Self::start`] to
    /// `geometry` (`8 MiB` Dreamcast or `16 MiB` NAOMI).
    #[must_use]
    pub fn new_with(regs: &CoreRegs, field2: bool, geometry: VramGeometry) -> Self {
        let mut picture = Self::new(regs, field2);
        picture.start = geometry.wrap_word(picture.start);
        picture
    }

    /// First clock after the picture.
    #[must_use]
    pub const fn end_clock(&self) -> u32 {
        self.first_clock + self.width * self.pixel_clocks
    }

    /// First raster line after the picture.
    #[must_use]
    pub const fn end_line(&self) -> u32 {
        self.first_line + self.height * self.line_repeat
    }

    /// Offset of the first pixel of the frame-buffer line that raster line
    /// `line` of the field shows, or `None` outside the picture.
    #[must_use]
    pub const fn line_start(&self, line: u32) -> Option<u32> {
        if line < self.first_line || line >= self.end_line() {
            return None;
        }
        let row = (line - self.first_line) / self.line_repeat;
        Some(self.start.wrapping_add(row * self.stride))
    }

    /// As [`Self::line_start`], wrapping the resulting 32-bit-path offset to
    /// `geometry`.
    #[must_use]
    pub const fn line_start_with(&self, line: u32, geometry: VramGeometry) -> Option<u32> {
        match self.line_start(line) {
            Some(offset) => Some(geometry.wrap(offset)),
            None => None,
        }
    }
}

/// What the output shows during one pixel clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    /// Blanking.
    Black,
    /// The colour of [`border_colour`].
    Border,
    /// The frame-buffer pixel at this offset on the 32-bit path.
    Pixel(u32),
}

/// What the output shows at the position of `spg`.
#[must_use]
pub fn dot(regs: &CoreRegs, spg: &Spg) -> Dot {
    let picture = Picture::new(regs, spg.field2());
    if (picture.first_clock..picture.end_clock()).contains(&spg.clock()) {
        if let Some(start) = picture.line_start(spg.line()) {
            let shown = FbRCtrl(regs.read(FB_R_CTRL)).enable()
                && !VoControl(regs.read(VO_CONTROL)).blank_video();
            if shown {
                let pixel = (spg.clock() - picture.first_clock) / picture.pixel_clocks;
                return Dot::Pixel(start.wrapping_add(pixel * pixel_bytes(picture.depth)));
            }
            return Dot::Border;
        }
    }
    if spg.blank(regs) {
        Dot::Black
    } else {
        Dot::Border
    }
}

/// As [`dot`], wrapping pixel addresses into `geometry`.
#[must_use]
pub fn dot_with(regs: &CoreRegs, spg: &Spg, geometry: VramGeometry) -> Dot {
    match dot(regs, spg) {
        Dot::Pixel(address) => Dot::Pixel(geometry.wrap(address)),
        other => other,
    }
}

/// Pixel clocks of a line in a row that show the same thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub clocks: Range<u32>,
    /// What the first clock shows. In the picture the following pixels are
    /// behind that one in the frame buffer.
    pub first: Dot,
}

/// The pieces of raster line `line` of a field, from its first clock to its
/// last.
pub fn pieces(regs: &CoreRegs, field2: bool, line: u32) -> impl Iterator<Item = Piece> {
    pieces_inner(regs, field2, line, None)
}

/// As [`pieces`], wrapping pixel addresses into `geometry`.
pub fn pieces_with(
    regs: &CoreRegs,
    field2: bool,
    line: u32,
    geometry: VramGeometry,
) -> impl Iterator<Item = Piece> {
    pieces_inner(regs, field2, line, Some(geometry))
}

fn pieces_inner(
    regs: &CoreRegs,
    field2: bool,
    line: u32,
    geometry: Option<VramGeometry>,
) -> impl Iterator<Item = Piece> {
    let length = line_clocks(regs);
    let picture = Picture::new(regs, field2);
    let blank = SpgPair(regs.read(SPG_HBLANK));
    // The picture covers the blanking. An edge there would cut a pixel that
    // is wider than a clock.
    let covered = picture.line_start(line).is_some();
    let edge = |clock| {
        if covered && (picture.first_clock..picture.end_clock()).contains(&clock) {
            picture.first_clock
        } else {
            clock
        }
    };
    let mut edges = [
        0,
        edge(blank.low()),
        edge(blank.high()),
        picture.first_clock,
        picture.end_clock(),
        length,
    ]
    .map(|clock| clock.min(length));
    edges.sort_unstable();
    let mut pieces = [const { None::<Piece> }; 5];
    let mut count = 0;
    for ends in edges.windows(2) {
        let clocks = ends[0]..ends[1];
        if clocks.is_empty() {
            continue;
        }
        let spg = Spg::at(field2, line, clocks.start);
        let first = match geometry {
            Some(geometry) => dot_with(regs, &spg, geometry),
            None => dot(regs, &spg),
        };
        match pieces[..count].last_mut() {
            Some(Some(last)) if last.first == first => last.clocks.end = clocks.end,
            _ => {
                pieces[count] = Some(Piece { clocks, first });
                count += 1;
            }
        }
    }
    pieces.into_iter().flatten()
}
