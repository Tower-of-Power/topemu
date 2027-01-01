// SPDX-License-Identifier: MPL-2.0
//! # Irem M58: address map and video
//!
//! ## Used in
//!
//! 10-Yard Fight and its versions.
//!
//! ## Overview
//!
//! From back to front: a scrolled field of 64 × 32 cells, 24 tall sprites and
//! a fixed panel at the right edge, for the radar and the score. Everything
//! here is single-source \[1].
//!
//! ## Register / port map
//!
//! ```text
//! 0000–5fff R    program
//! 8000–8fff RW   cells of the field: code, then attribute
//!                (bits 0–4 colour, bit 5 flip X, bits 6–7 code bits 8–9)
//! 9000–9fff W    panel
//! a000, a200 W   field X, low byte and bit 8
//! a400 W         field Y
//! a800 W         a value other than 0 hides the panel
//! c820–c87f RW   sprites
//! e000–efff RW   work RAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Field.** Three bits per pixel, the last ROM is the high plane. The
//!    first 2 KiB are the left half, and the others the right half. The field
//!    wraps on both axes.
//! 2. **Sprites.** Y, attribute (bit 7 flip Y, bit 6 flip X, bit 5 bank,
//!    bits 0–4 colour), code, X. 16 × 32 pixels in two blocks, and bit 6 of
//!    the code selects the lower one, so the register bit has no effect. The
//!    first sprite is in front. The lookup table gives one of 16 colours, and
//!    colour 0 is transparent. A sprite does not wrap.
//! 3. **Panel.** Each byte is four pixels of two bits, the left one in bits 0
//!    and 4. A line has 16 bytes, and bytes 3 to 14 are on the screen. Each
//!    group of four lines has its own four colours.
//! 4. **Flip.** Here the picture is the exact mirror image. The source moves
//!    the field and the panel by some pixels. Model choice.
//! 5. **Colours.** Two PROMs of four bits give each colour of the field and of
//!    the panel. See `colour.rs`.
//!
//! ## Known unknowns
//!
//! - [U-6588](../../../docs/unknowns/U-6588-m58-side-panel.md) — how the board
//!   places the panel.
//! - [U-6589](../../../docs/unknowns/U-6589-m58-flip-offsets.md) — the offsets
//!   of the flipped picture.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/m58.cpp:92-372,500-545`.

use crate::{
    Hardware, Memory, RegionError, Regions, Screen,
    colour::{colour_rgb, pixel, sprite_colour},
    map::FLIP,
};
use alloc::{boxed::Box, vec::Vec};

/// Registers of the video board, in the order of the saved state.
pub(crate) const X_LOW: usize = 0;
pub(crate) const X_HIGH: usize = 1;
pub(crate) const Y: usize = 2;
pub(crate) const PANEL_OFF: usize = 3;

pub(crate) const SCREEN: Screen = Screen {
    width: WIDTH,
    height: HEIGHT,
    top: TOP,
};
pub(crate) const MEMORY: Memory = Memory {
    program: 0x6000,
    work: 0x1000,
    // The field, then the panel.
    text: 0x1000 + PANEL_RAM,
    sprites: 0x60,
};
const PANEL_RAM: usize = 0x1000;
const WIDTH: usize = 256;
const HEIGHT: usize = 224;
const TOP: usize = 42;

/// First entry of each layer in [`Art::colours`].
const PANEL_COLOURS: u16 = 256;
const SPRITE_COLOURS: u16 = 512;
/// The line of the field for register value 0.
const FIELD_TOP: usize = 26;
/// Columns of the panel: the first on the screen, and its place.
const PANEL_LEFT: usize = 208;
const PANEL_ORIGIN: usize = 200;

/// Graphics with one byte for each pixel, and colours as RGB.
pub(crate) struct Art {
    /// 1024 tiles of 8 × 8.
    tiles: Box<[u8]>,
    /// 512 blocks of 16 × 16.
    sprites: Box<[u8]>,
    /// Field pens, panel pens, then sprite lookup entries.
    colours: Box<[[u8; 3]]>,
    /// Lookup entries that show what is behind the sprite.
    clear: [bool; 256],
}

impl Art {
    pub(crate) fn new(regions: &Regions) -> Result<Self, RegionError> {
        for (region, size, error) in [
            (&regions.text, 0x6000, RegionError::Text),
            (&regions.sprites, 0xc000, RegionError::Sprites),
            (&regions.backgrounds, 0, RegionError::Backgrounds),
            (&regions.proms, 0x520, RegionError::Proms),
        ] {
            if region.len() != size {
                return Err(error);
            }
        }
        let planes = |rom: &[u8], byte: usize| {
            let plane = rom.len() / 3;
            [2, 1, 0].map(|number| rom[number * plane + byte])
        };
        let tiles = (0..1024 * 64)
            .map(|at| pixel(planes(&regions.text, at / 8), at % 8))
            .collect();
        let sprites = (0..512 * 256)
            .map(|at| {
                // The right half of a block follows its left half.
                let (row, column) = (at / 16 % 16, at % 16);
                let byte = at / 256 * 32 + column / 8 * 16 + row;
                pixel(planes(&regions.sprites, byte), column % 8)
            })
            .collect();

        let proms = &regions.proms;
        let nibbles = |low: usize| {
            let high = low + 0x100;
            proms[low..high]
                .iter()
                .zip(&proms[high..])
                .map(|(low, high)| colour_rgb(low & 15 | high << 4))
        };
        let lookup = || proms[0x220..0x320].iter().map(|&entry| entry & 15);
        let mut colours: Vec<_> = nibbles(0).chain(nibbles(0x320)).collect();
        colours.extend(lookup().map(|entry| sprite_colour(proms[0x200 + usize::from(entry)])));
        let mut clear = [false; 256];
        for (clear, entry) in clear.iter_mut().zip(lookup()) {
            *clear = entry == 0;
        }
        Ok(Self {
            tiles,
            sprites,
            colours: colours.into_boxed_slice(),
            clear,
        })
    }
}

pub(crate) fn read(hw: &Hardware, addr: usize) -> u8 {
    match addr {
        0x8000..=0x8fff => hw.text.bytes()[addr & 0xfff],
        0xc820..=0xc87f => hw.sprites.bytes()[addr - 0xc820],
        _ => 0xff,
    }
}

pub(crate) fn write(hw: &mut Hardware, addr: usize, data: u8) {
    match addr {
        0x8000..=0x9fff => assert!(hw.text.set(addr & 0x1fff, data)),
        0xa000 => hw.regs.video[X_LOW] = data,
        0xa200 => hw.regs.video[X_HIGH] = data,
        0xa400 => hw.regs.video[Y] = data,
        0xa800 => hw.regs.video[PANEL_OFF] = data,
        0xc820..=0xc87f => assert!(hw.sprites.set(addr - 0xc820, data)),
        _ => {}
    }
}

type Line = [u16; WIDTH];

/// The pixels of a line of the frame, counted from the top of the field.
pub(crate) fn compose(hw: &Hardware, art: &Art, line: usize) -> [[u8; 3]; WIDTH] {
    let flip = hw.regs.video[FLIP] != 0;
    // Draw the upright picture and mirror it at the end.
    let line = if flip {
        2 * TOP + HEIGHT - 1 - line
    } else {
        line
    };
    let mut pens: Line = [0; WIDTH];
    field(hw, art, line, &mut pens);
    sprites(hw, art, line, &mut pens);
    if hw.regs.video[PANEL_OFF] == 0 {
        panel(hw, line, &mut pens);
    }
    if flip {
        pens.reverse();
    }
    pens.map(|pen| art.colours[usize::from(pen)])
}

fn field(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let video = &hw.regs.video;
    let row = (line - FIELD_TOP + usize::from(video[Y])) & 255;
    let scroll = usize::from(video[X_LOW]) | usize::from(video[X_HIGH] & 1) << 8;
    let mut x = 0;
    while x < WIDTH {
        let column = (scroll + x) & 511;
        // 32 × 32 cells for each half.
        let cell = column / 256 * 1024 + row / 8 * 32 + column % 256 / 8;
        let [code, attribute] = [0, 1].map(|byte| hw.text.bytes()[cell * 2 + byte]);
        let code = usize::from(code) | usize::from(attribute & 0xc0) << 2;
        let colours = u16::from(attribute & 0x1f) * 8;
        let mirror = if attribute & 0x20 != 0 { 7 } else { 0 };
        let source = &art.tiles[code * 64 + row % 8 * 8..][..8];
        let first = column % 8;
        for (column, pen) in (first..8).zip(&mut pens[x..]) {
            *pen = colours + u16::from(source[column ^ mirror]);
        }
        x += 8 - first;
    }
}

fn sprites(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    for sprite in hw.sprites.bytes().chunks_exact(4).rev() {
        let &[y, attribute, code, x] = sprite else {
            continue;
        };
        // The top line is 252 - y.
        let row = line + usize::from(y);
        if !(252..252 + 32).contains(&row) {
            continue;
        }
        let row = (row - 252) ^ if attribute & 0x80 != 0 { 31 } else { 0 };
        let mirror = if attribute & 0x40 != 0 { 15 } else { 0 };
        let colours = attribute << 3;
        let block =
            usize::from(attribute & 0x20) << 3 | usize::from(code & 0xbf) | (row / 16 * 0x40);
        let source = &art.sprites[block * 256 + row % 16 * 16..][..16];
        for (column, pen) in (0..16).zip(&mut pens[x.into()..]) {
            let entry = colours | source[column ^ mirror];
            if !art.clear[usize::from(entry)] {
                *pen = SPRITE_COLOURS + u16::from(entry);
            }
        }
    }
}

fn panel(hw: &Hardware, line: usize, pens: &mut Line) {
    let row = line - FIELD_TOP;
    let colours = PANEL_COLOURS + u16::from(row.to_le_bytes()[0] & 0xfc);
    let bytes = &hw.text.bytes()[PANEL_RAM + row * 16..][..16];
    for (x, pen) in (PANEL_LEFT..).zip(&mut pens[PANEL_LEFT..]) {
        let column = x - PANEL_ORIGIN;
        let pair = bytes[1 + column / 4] >> (column % 4);
        *pen = colours + u16::from(pair & 1 | pair >> 3 & 2);
    }
}
