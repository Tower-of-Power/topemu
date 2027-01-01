// SPDX-License-Identifier: MPL-2.0
//! # Irem Traverse USA board: address map and video
//!
//! ## Used in
//!
//! Traverse USA (Zippy Race, `MotoRace` USA) and Shot Rider.
//!
//! ## Overview
//!
//! A road of 64 × 32 cells that scrolls on one axis, and 128 sprites.
//! Everything here is single-source \[1].
//!
//! ## Register / port map
//!
//! ```text
//! 0000–7fff R    program
//! 8000–8fff RW   cells of the road: code, then attribute (bits 0–3 colour,
//!                bit 4 flip Y, bit 5 flip X, bits 6–7 code bits 8–9)
//! 9000, a000 W   road X, low byte and bit 8
//! c800–c9ff W    sprites
//! e000–efff RW   work RAM
//! I/O 11    R    88 on the Shot Rider bootleg, for a check of the program
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Road.** Three bits per pixel, the last ROM is the high plane. The
//!    first 192 lines scroll. The last 64 do not, and show the instruments.
//! 2. **Sprites.** Y, attribute (bit 7 flip Y, bit 6 flip X, bits 0–3
//!    colour), code, X. 16 × 16 pixels, three bits each. Pen 0 is transparent
//!    and the first sprite is in front. They stay inside the first 192 lines.
//!    X wraps to the left edge.
//! 3. **Tunnel.** Road pixels with pen 6 or 7 of colour 15 cover sprites.
//! 4. **Sprite ROM order.** Traverse USA has the left half of a sprite, then
//!    the right half. Shot Rider has the upper half, then the lower half, and
//!    each half is two cells.
//! 5. **Colours.** One byte has red in bits 6–7, green in bits 3–5 and blue in
//!    bits 0–2. Shot Rider splits the road colours in two PROMs of four bits:
//!    the first has the high two bits of green, then red, and the second has
//!    blue, then the low bit of green. There red also has the network of a
//!    gun with three bits, with the lowest one at 0.
//! 6. **Interrupt.** INT is low for all of vertical blanking, and the
//!    acknowledge cycle does not release it. The countdown of Shot Rider
//!    needs more than one interrupt in each frame.
//! 7. **Flip.** The picture is the exact mirror image on both axes.
//!
//! ## Known unknowns
//!
//! - [U-6581](../../../docs/unknowns/U-6581-shot-rider-cpu-clock.md) — the
//!   clock and the interrupt of Shot Rider.
//! - [U-6585](../../../docs/unknowns/U-6585-irem-sprite-limits.md) — sprites
//!   for each line.
//! - [U-6587](../../../docs/unknowns/U-6587-travrusa-tunnel-priority.md) — the
//!   signal behind the priority of the tunnel.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/travrusa.cpp:17-28,130-460,655-750`.

use crate::{
    Hardware, Memory, RegionError, Regions, Screen, Video,
    colour::{colour_rgb, colour_split, pixel, planes, tiles},
    map::FLIP,
};
use alloc::{boxed::Box, vec::Vec};

/// Registers of the video board, in the order of the saved state.
pub(crate) const X_LOW: usize = 0;
pub(crate) const X_HIGH: usize = 1;

pub(crate) const SCREEN: Screen = Screen {
    width: WIDTH,
    height: HEIGHT,
    top: 0,
};
pub(crate) const MEMORY: Memory = Memory {
    program: 0x8000,
    work: 0x1000,
    text: 0x1000,
    sprites: 0x200,
};
const WIDTH: usize = 240;
const HEIGHT: usize = 256;
/// Screen column 0 in the pixel count of the board.
const LEFT: usize = 8;
/// Lines that scroll and have sprites.
const ROAD_LINES: usize = 192;
/// Pens that cover sprites.
const TUNNEL: [u8; 2] = [0x7e, 0x7f];
/// First sprite entry in [`Art::colours`].
const SPRITE_COLOURS: u8 = 128;

/// Graphics with one byte for each pixel, and colours as RGB.
pub(crate) struct Art {
    /// 1024 tiles of 8 × 8.
    tiles: Box<[u8]>,
    /// 256 sprites of 16 × 16.
    sprites: Box<[u8]>,
    /// Road pens, then sprite lookup entries.
    colours: Box<[[u8; 3]]>,
}

impl Art {
    pub(crate) fn new(video: Video, regions: &Regions) -> Result<Self, RegionError> {
        for (region, size, error) in [
            (&regions.text, 0x6000, RegionError::Text),
            (&regions.sprites, 0x6000, RegionError::Sprites),
            (&regions.backgrounds, 0, RegionError::Backgrounds),
            (&regions.proms, 0x320, RegionError::Proms),
        ] {
            if region.len() != size {
                return Err(error);
            }
        }
        let sprites = (0..256 * 256)
            .map(|at| {
                let (row, column) = (at / 16 % 16, at % 16);
                let byte = if video == Video::Traverse {
                    column / 8 * 16 + row
                } else {
                    row / 8 * 16 + column / 8 * 8 + row % 8
                };
                pixel(planes(&regions.sprites, at / 256 * 32 + byte), column % 8)
            })
            .collect();

        let proms = &regions.proms;
        let split = video == Video::ShotRider;
        let mut colours: Vec<_> = (0..128)
            .map(|pen| {
                if split {
                    let [high, low] = [proms[pen], proms[0x100 + pen]];
                    colour_split((high & 3) << 4 | low & 15, high >> 2)
                } else {
                    colour_rgb(proms[pen])
                }
            })
            .collect();
        colours.extend(proms[0x220..0x2a0].iter().map(|&entry| {
            let value = proms[0x200 + usize::from(entry & 15)];
            if split {
                colour_split(value, value >> 6)
            } else {
                colour_rgb(value)
            }
        }));
        Ok(Self {
            tiles: tiles(&regions.text),
            sprites,
            colours: colours.into_boxed_slice(),
        })
    }
}

pub(crate) fn read(hw: &Hardware, addr: usize) -> u8 {
    match addr {
        0x8000..=0x8fff => hw.text.bytes()[addr & 0xfff],
        _ => 0xff,
    }
}

pub(crate) fn write(hw: &mut Hardware, addr: usize, data: u8) {
    match addr {
        0x8000..=0x8fff => assert!(hw.text.set(addr & 0xfff, data)),
        0x9000 => hw.regs.video[X_LOW] = data,
        0xa000 => hw.regs.video[X_HIGH] = data,
        0xc800..=0xc9ff => assert!(hw.sprites.set(addr & 0x1ff, data)),
        _ => {}
    }
}

type Line = [u8; WIDTH];

/// The pixels of a line of the frame.
pub(crate) fn compose(hw: &Hardware, art: &Art, line: usize) -> [[u8; 3]; WIDTH] {
    let flip = hw.regs.video[FLIP] != 0;
    // Draw the upright picture and mirror it at the end.
    let line = if flip { HEIGHT - 1 - line } else { line };
    let mut pens: Line = [0; WIDTH];
    road(hw, art, line, &mut pens);
    if line < ROAD_LINES {
        sprites(hw, art, line, &mut pens);
    }
    if flip {
        pens.reverse();
    }
    pens.map(|pen| art.colours[usize::from(pen)])
}

fn road(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let video = &hw.regs.video;
    let scroll = if line < ROAD_LINES {
        usize::from(video[X_LOW]) | usize::from(video[X_HIGH] & 1) << 8
    } else {
        0
    };
    let mut x = 0;
    while x < WIDTH {
        let column = (scroll + LEFT + x) & 511;
        let cell = line / 8 * 64 + column / 8;
        let [code, attribute] = [0, 1].map(|byte| hw.text.bytes()[cell * 2 + byte]);
        let code = usize::from(code) | usize::from(attribute & 0xc0) << 2;
        let colours = (attribute & 15) << 3;
        let mirror = if attribute & 0x20 != 0 { 7 } else { 0 };
        let row = (line % 8) ^ if attribute & 0x10 != 0 { 7 } else { 0 };
        let source = &art.tiles[code * 64 + row * 8..][..8];
        let first = column % 8;
        for (column, pen) in (first..8).zip(&mut pens[x..]) {
            *pen = colours | source[column ^ mirror];
        }
        x += 8 - first;
    }
}

fn sprites(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    for sprite in hw.sprites.bytes().chunks_exact(4).rev() {
        let &[y, attribute, code, x] = sprite else {
            continue;
        };
        // The top line is 240 - y.
        let row = line + usize::from(y);
        if !(240..256).contains(&row) {
            continue;
        }
        let row = (row - 240) ^ if attribute & 0x80 != 0 { 15 } else { 0 };
        let mirror = if attribute & 0x40 != 0 { 15 } else { 0 };
        let colours = SPRITE_COLOURS | (attribute & 15) << 3;
        let source = &art.sprites[usize::from(code) * 256 + row * 16..][..16];
        // The left column is at pixel x, from -8 to 247.
        let start = usize::from(x.wrapping_add(8));
        for column in 0..16 {
            let Some(pen) = (start + column)
                .checked_sub(8 + LEFT)
                .and_then(|x| pens.get_mut(x))
            else {
                continue;
            };
            let ink = source[column ^ mirror];
            if ink != 0 && !TUNNEL.contains(pen) {
                *pen = colours | ink;
            }
        }
    }
}
