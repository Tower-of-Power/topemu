// SPDX-License-Identifier: MPL-2.0
//! # Irem M57: address map and video
//!
//! ## Used in
//!
//! Tropical Angel.
//!
//! ## Overview
//!
//! A sea of 32 × 32 cells whose lower half has an offset for each line, and 56
//! sprites. Everything here is single-source \[1].
//!
//! ## Register / port map
//!
//! ```text
//! 0000–7fff R    program
//! 8000–87ff RW   cells of the sea: attribute (bits 0–3 colour, bit 4 flip Y,
//!                bit 5 flip X, bits 6–7 code bits 8–9), then code
//! 9000–90ff RW   offsets, low bytes: 40 for lines 64–127, then one for each
//!                line from 128
//! 9100–91ff RW   offsets, high bytes
//! c820–c8ff W    sprites
//! e000–e7ff RW   work RAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Sea.** Three bits per pixel, the last ROM is the high plane. Lines
//!    0–63 do not move. Lines 64–127 share one offset of eight bits, and wrap.
//! 2. **Perspective.** From line 128 each line has a signed offset of 16 bits.
//!    There a line does not wrap. Past each side of the screen the pixel of
//!    that side repeats.
//! 3. **Sprites.** Y, attribute (bit 7 flip Y, bit 6 flip X, bit 5 code bit 8,
//!    bits 0–4 colour), code (bit 6 has no function), X. 16 × 32 pixels, three
//!    bits each, and here the first ROM is the high plane. The first sprite is
//!    in front. They do not wrap. The lower half of a sprite is 64 blocks
//!    after its upper half.
//! 4. **Lookup.** The sprite lookup table gives the complement of a colour
//!    number. A pixel with colour 15 is transparent.
//! 5. **Colours.** Two PROMs of four bits have the sea colours: the first has
//!    blue, then the low bit of green, and the second has the high two bits of
//!    green, then red. A byte of the sprite colours has red in bits 6–7, green
//!    in bits 3–5 and blue in bits 0–2. Red has the network of a gun with
//!    three bits, with the lowest one at 0.
//! 6. **Flip.** The picture is the exact mirror image on both axes. In the
//!    source the offsets keep their lines, and it calls that result faulty.
//!    Model choice.
//!
//! ## Known unknowns
//!
//! - [U-6585](../../../docs/unknowns/U-6585-irem-sprite-limits.md) — sprites
//!   for each line.
//! - [U-6586](../../../docs/unknowns/U-6586-m57-line-scroll-edges.md) — the
//!   picture past the sides of a line.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/m57.cpp:11-24,119-388,499-558`.

use crate::{
    Hardware, Memory, RegionError, Regions, Screen,
    colour::{colour_split, pixel, planes, tiles},
    map::FLIP,
};
use alloc::{boxed::Box, vec::Vec};

pub(crate) const SCREEN: Screen = Screen {
    width: WIDTH,
    height: HEIGHT,
    top: TOP,
};
pub(crate) const MEMORY: Memory = Memory {
    program: 0x8000,
    work: 0x800,
    // The cells, then the offsets.
    text: OFFSETS + 0x200,
    sprites: 0xe0,
};
const OFFSETS: usize = 0x800;
const WIDTH: usize = 240;
const HEIGHT: usize = 240;
const TOP: usize = 8;
/// Screen column 0 in the pixel count of the board.
const LEFT: usize = 8;
/// First line with its own offset.
const HORIZON: usize = 128;
/// First sprite entry in [`Art::colours`].
const SPRITE_COLOURS: u16 = 128;

/// Graphics with one byte for each pixel, and colours as RGB.
pub(crate) struct Art {
    /// 1024 tiles of 8 × 8.
    tiles: Box<[u8]>,
    /// 512 blocks of 16 × 16.
    sprites: Box<[u8]>,
    /// Sea pens, then sprite lookup entries.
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
            (&regions.proms, 0x320, RegionError::Proms),
        ] {
            if region.len() != size {
                return Err(error);
            }
        }
        let sprites = (0..512 * 256)
            .map(|at| {
                let (row, column) = (at / 16 % 16, at % 16);
                let [low, middle, high] =
                    planes(&regions.sprites, at / 256 * 32 + column / 8 * 16 + row);
                pixel([high, middle, low], column % 8)
            })
            .collect();

        let proms = &regions.proms;
        let mut colours: Vec<_> = (0..128)
            .map(|pen| {
                let [low, high] = [proms[pen], proms[0x100 + pen]];
                colour_split((high & 3) << 4 | low & 15, high >> 2)
            })
            .collect();
        let lookup = || proms[0x220..].iter().map(|&entry| !entry & 15);
        colours.extend(lookup().map(|colour| {
            let value = proms[0x200 + usize::from(colour)];
            colour_split(value, value >> 6)
        }));
        let mut clear = [false; 256];
        for (clear, colour) in clear.iter_mut().zip(lookup()) {
            *clear = colour == 15;
        }
        Ok(Self {
            tiles: tiles(&regions.text),
            sprites,
            colours: colours.into_boxed_slice(),
            clear,
        })
    }
}

/// The place of an address in the memory for cells and offsets.
fn cell_or_offset(addr: usize) -> Option<usize> {
    match addr {
        0x8000..=0x87ff => Some(addr - 0x8000),
        0x9000..=0x91ff => Some(addr - 0x9000 + OFFSETS),
        _ => None,
    }
}

pub(crate) fn read(hw: &Hardware, addr: usize) -> u8 {
    cell_or_offset(addr).map_or(0xff, |at| hw.text.bytes()[at])
}

pub(crate) fn write(hw: &mut Hardware, addr: usize, data: u8) {
    if let Some(at) = cell_or_offset(addr) {
        assert!(hw.text.set(at, data));
    } else if (0xc820..=0xc8ff).contains(&addr) {
        assert!(hw.sprites.set(addr - 0xc820, data));
    }
}

type Line = [u16; WIDTH];

/// The pixels of a line of the frame, counted from the top of the sea.
pub(crate) fn compose(hw: &Hardware, art: &Art, line: usize) -> [[u8; 3]; WIDTH] {
    let flip = hw.regs.video[FLIP] != 0;
    // Draw the upright picture and mirror it at the end.
    let line = if flip { 255 - line } else { line };
    let mut pens: Line = [0; WIDTH];
    sea(hw, art, line, &mut pens);
    sprites(hw, art, line, &mut pens);
    if flip {
        pens.reverse();
    }
    pens.map(|pen| art.colours[usize::from(pen)])
}

fn sea(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let (cells, offsets) = hw.text.bytes().split_at(OFFSETS);
    let mut still = [0; 256];
    let row = &cells[line / 8 * 64..][..64];
    for (cell, pens) in row.chunks_exact(2).zip(still.chunks_exact_mut(8)) {
        let (attribute, code) = (cell[0], cell[1]);
        let code = usize::from(code) | usize::from(attribute & 0xc0) << 2;
        let colours = u16::from(attribute & 15) << 3;
        let mirror = if attribute & 0x20 != 0 { 7 } else { 0 };
        let row = (line % 8) ^ if attribute & 0x10 != 0 { 7 } else { 0 };
        let source = &art.tiles[code * 64 + row * 8..][..8];
        for (column, pen) in pens.iter_mut().enumerate() {
            *pen = colours | u16::from(source[column ^ mirror]);
        }
    }
    let offset = match line {
        0..64 => 0,
        64..HORIZON => i32::from(offsets[0x40]),
        _ => i32::from(i16::from_le_bytes([offsets[line], offsets[line + 0x100]])),
    };
    for (column, pen) in (8..).zip(pens) {
        let mut column: i32 = column + offset;
        if line >= HORIZON {
            column = column.clamp(8, 247);
        }
        // The low byte wraps.
        *pen = still[usize::from(column.to_le_bytes()[0])];
    }
}

fn sprites(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    for sprite in hw.sprites.bytes().chunks_exact(4).rev() {
        let &[y, attribute, code, x] = sprite else {
            continue;
        };
        let top = 32 + usize::from(192_u8.wrapping_sub(y));
        if !(top..top + 32).contains(&line) {
            continue;
        }
        let row = (line - top) ^ if attribute & 0x80 != 0 { 31 } else { 0 };
        let mirror = if attribute & 0x40 != 0 { 15 } else { 0 };
        let colours = attribute << 3;
        let block =
            usize::from(attribute & 0x20) << 3 | usize::from(code & 0xbf) | (row / 16 * 0x40);
        let source = &art.sprites[block * 256 + row % 16 * 16..][..16];
        for column in 0..16 {
            let Some(pen) = (usize::from(x) + column)
                .checked_sub(LEFT)
                .and_then(|x| pens.get_mut(x))
            else {
                continue;
            };
            let entry = colours | source[column ^ mirror];
            if !art.clear[usize::from(entry)] {
                *pen = SPRITE_COLOURS + u16::from(entry);
            }
        }
    }
}
