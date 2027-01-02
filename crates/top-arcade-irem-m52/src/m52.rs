// SPDX-License-Identifier: MPL-2.0
//! # Irem M52: address map and video
//!
//! ## Used in
//!
//! Moon Patrol and its clones, and Alpha One on a changed board (quirk 9).
//!
//! ## Overview
//!
//! From back to front: two of three background images, a text layer of
//! 32 × 32 cells and 64 sprites. Everything here is single-source \[1].
//!
//! ## Register / port map
//!
//! ```text
//! 0000–3fff R    program
//! 8000–83ff RW   text codes
//! 8400–87ff RW   text colours: bits 0–6 colour, bit 7 code bit 8
//! 8800–8fff R    check of the near background position (quirk 1)
//! c800–cfff W    sprites, 1 KiB twice, the first 256 bytes are in use
//! e000–e7ff RW   work RAM
//!
//! I/O, write only, by A7–A5:
//! 00 text scroll, 40 and 60 near background X and Y,
//! 80 and a0 far background X and Y, c0 background control
//!
//! Control, all active low: bit 1 hills, bit 2 city, bit 4 mountains,
//! bit 5 all backgrounds.
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Check.** The read is the number of ones in bits 0–6 of the near
//!    background X, exclusive-or bit 7. The programs compare it.
//! 2. **Text.** Two bits per pixel, the second ROM is the high plane. Cell
//!    rows 0–6 are opaque. In the others pen 0 is transparent. Only the last
//!    64 lines of the map scroll.
//! 3. **Backgrounds.** 256 × 64 pixels, four to a byte: the low nibble is the
//!    high plane. Pen 0 is transparent. Below the image, 192 lines have the
//!    solid colour of pen 3. There is no vertical wrap. Hills and city share
//!    the near position, and hills win.
//! 4. **Background colours.** Mountains take PROM entries 0, 4, 8 and 12,
//!    hills 0–3, city 16–19.
//! 5. **Sprites.** Y, attribute (bit 7 flip Y, bit 6 flip X, bits 0–3
//!    colour), code, X. 16 × 16 pixels, two bits each, the first ROM is the
//!    high plane. The lookup table gives one of 32 colours, and colour 0 is
//!    transparent. In each group of 64 bytes the first sprite is in front.
//!    Later groups are in front of earlier ones.
//! 6. **Backdrop.** Where no layer has a pixel, the colour is lookup entry 0
//!    of the sprites.
//! 7. **Flip.** The bit is exclusive-or with DIP switch 2 bit 0, which is low
//!    when the switch asks for a flip. It mirrors the picture on both axes.
//!    Sprites then sit two lines away from the exact mirror image.
//! 8. **Colours.** Resistors of 1000, 470 and 220 Ω give three bits of red and
//!    green, and 470 and 220 Ω two bits of blue. The sprite PROM has red and
//!    blue exchanged, and a 470 Ω load on each gun.
//! 9. **Alpha One.** 28 KiB of program, 4 KiB of work RAM and 128 sprites with
//!    three bits for each pixel, where the third ROM is the high plane. The
//!    last 80 sprites are one group for the order of quirk 5. All
//!    lines of the text except the first 64 scroll. The mountains and the
//!    hills are star fields of 128 lines without a colour below, and there is
//!    no city. The picture has 256 lines from line 16. DIP switch 2 does not
//!    change the flip. The program reads the check and does not use it. The
//!    source moves each layer by another distance in a flipped picture. Here
//!    the layers stay together as in quirk 7. Model choice.
//!
//! ## Known unknowns
//!
//! - [U-6582](../../../docs/unknowns/U-6582-m52-scroll-check.md) — what else the scroll board
//!   checks.
//! - [U-6583](../../../docs/unknowns/U-6583-alpha-one-board.md) — how the board of Alpha One
//!   differs.
//! - [U-6585](../../../docs/unknowns/U-6585-irem-sprite-limits.md) — sprites for each line, and
//!   whether each half of the table serves one half of the screen.
//! - [U-6595](../../../docs/unknowns/U-6595-irem-m52-dip-functions.md) — DIP switches without
//!   a known function.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/m52.cpp:163-283,310-656,774-965`.

use crate::{
    Hardware, Memory, RegionError, Regions, Screen, Video,
    colour::{colour_bgr, pixel, sprite_colour},
    map::FLIP,
};
use alloc::{boxed::Box, vec::Vec};

/// Registers of the video board, in the order of the saved state.
pub(crate) const SCROLL: usize = 0;
pub(crate) const NEAR_X: usize = 1;
pub(crate) const NEAR_Y: usize = 2;
pub(crate) const FAR_X: usize = 3;
pub(crate) const FAR_Y: usize = 4;
pub(crate) const CONTROL: usize = 5;

pub(crate) const SCREEN: Screen = Screen {
    width: WIDTH,
    height: HEIGHT,
    top: TOP,
};
pub(crate) const MEMORY: Memory = Memory {
    program: 0x4000,
    work: 0x800,
    text: 0x800,
    sprites: 0x400,
};
pub(crate) const ALPHA_SCREEN: Screen = Screen {
    width: WIDTH,
    height: 256,
    top: 16,
};
pub(crate) const ALPHA_MEMORY: Memory = Memory {
    program: 0x7000,
    work: 0x1000,
    text: 0x800,
    sprites: 0x200,
};
const WIDTH: usize = 240;
const HEIGHT: usize = 252;
const TOP: usize = 22;

/// First entry of each layer in [`Art::colours`].
const SPRITE_COLOURS: u16 = 512;
const IMAGE_COLOURS: u16 = SPRITE_COLOURS + 256;
/// Lines of the picture that a background image makes on the M52.
const IMAGE_SPAN: usize = 256;
/// Screen column 0 in the pixel count of the board.
const LEFT: usize = 136;

/// Where the two boards differ.
#[derive(Clone, Copy)]
struct Layout {
    /// Background images, and the lines of each in ROM.
    images: usize,
    image_lines: usize,
    /// Lines of the text before the ones that scroll.
    fixed: usize,
    /// Bytes of the sprite table in use.
    table: usize,
    /// Planes of a sprite.
    planes: usize,
}

const MOON: Layout = Layout {
    images: 3,
    image_lines: 64,
    fixed: 192,
    table: 0x100,
    planes: 2,
};
const ALPHA: Layout = Layout {
    images: 2,
    image_lines: 128,
    fixed: 64,
    table: 0x200,
    planes: 3,
};

/// Graphics with one byte for each pixel, and colours as RGB.
pub(crate) struct Art {
    layout: Layout,
    /// 512 characters of 8 × 8.
    text: Box<[u8]>,
    /// 128 sprites of 16 × 16.
    sprites: Box<[u8]>,
    /// Images of 256 columns.
    images: Box<[u8]>,
    /// Text pens, sprite lookup entries, then four pens for each image.
    colours: Box<[[u8; 3]]>,
    /// Lookup entries that show what is behind the sprite.
    clear: [bool; 256],
}

impl Art {
    pub(crate) fn new(video: Video, regions: &Regions) -> Result<Self, RegionError> {
        let layout = if video == Video::Alpha { ALPHA } else { MOON };
        let images = layout.images * layout.image_lines * 256;
        for (region, size, error) in [
            (&regions.text, 0x2000, RegionError::Text),
            (
                &regions.sprites,
                layout.planes * 0x1000,
                RegionError::Sprites,
            ),
            (&regions.backgrounds, images / 4, RegionError::Backgrounds),
            (&regions.proms, 0x340, RegionError::Proms),
        ] {
            if region.len() != size {
                return Err(error);
            }
        }
        let (low, high) = regions.text.split_at(0x1000);
        let text = (0..512 * 64)
            .map(|at| pixel([high[at / 8], low[at / 8]], at % 8))
            .collect();
        let sprites = (0..128 * 256)
            .map(|at| {
                // The right half of a sprite follows its left half.
                let (row, column) = (at / 16 % 16, at % 16);
                let byte = at / 256 * 32 + column / 8 * 16 + row;
                // The third plane is the high one.
                let planes = [0x2000, 0, 0x1000]
                    .map(|plane| regions.sprites.get(plane + byte).copied().unwrap_or(0));
                pixel(planes, column % 8)
            })
            .collect();
        let images = (0..images)
            .map(|at| {
                let byte = regions.backgrounds[at / 4];
                pixel([byte << 4, byte], at % 4)
            })
            .collect();

        let proms = &regions.proms;
        let (background, sprite, lookup) = (&proms[0x200..], &proms[0x220..], &proms[0x240..]);
        let entries = || lookup.iter().map(|&entry| usize::from(entry & 31));
        let mut colours: Vec<_> = proms[..0x200].iter().map(|&v| colour_bgr(v)).collect();
        colours.extend(entries().map(|entry| sprite_colour(sprite[entry])));
        colours.extend(
            [0, 4, 8, 12, 0, 1, 2, 3, 0, 17, 18, 19].map(|entry| colour_bgr(background[entry])),
        );
        let mut clear = [false; 256];
        for (clear, entry) in clear.iter_mut().zip(entries()) {
            *clear = entry == 0;
        }
        Ok(Self {
            layout,
            text,
            sprites,
            images,
            colours: colours.into_boxed_slice(),
            clear,
        })
    }
}

pub(crate) fn read(hw: &Hardware, addr: usize) -> u8 {
    match addr {
        0x8000..=0x87ff => hw.text.bytes()[addr & 0x7ff],
        0x8800..=0x8fff => {
            let x = hw.regs.video[NEAR_X];
            let ones: u8 = (0..7).map(|bit| (x >> bit) & 1).sum();
            ones ^ (x >> 7)
        }
        _ => 0xff,
    }
}

pub(crate) fn write(hw: &mut Hardware, addr: usize, data: u8) {
    match addr {
        0x8000..=0x87ff => assert!(hw.text.set(addr & 0x7ff, data)),
        0xc800..=0xcfff => {
            // Nothing answers after the end of the RAM of Alpha One.
            let _ = hw.sprites.set(addr & 0x3ff, data);
        }
        _ => {}
    }
}

pub(crate) fn output(hw: &mut Hardware, port: usize, data: u8) {
    let register = match port >> 5 {
        0 => SCROLL,
        2 => NEAR_X,
        3 => NEAR_Y,
        4 => FAR_X,
        5 => FAR_Y,
        6 => CONTROL,
        _ => return,
    };
    hw.regs.video[register] = data;
}

type Line = [u16; WIDTH];

/// The pixels of a line of the frame, counted from the top of the field.
pub(crate) fn compose(hw: &Hardware, art: &Art, line: usize) -> [[u8; 3]; WIDTH] {
    let flip = hw.regs.video[FLIP] != 0;
    // Draw the upright picture and mirror it at the end.
    let Screen { height, top, .. } = hw.video.screen();
    let line = if flip {
        2 * top + height - 1 - line
    } else {
        line
    };
    let mut pens: Line = [SPRITE_COLOURS; WIDTH];
    backgrounds(hw, art, line, &mut pens);
    text(hw, art, line, &mut pens);
    sprites(hw, art, if flip { line + 2 } else { line }, &mut pens);
    if flip {
        pens.reverse();
    }
    pens.map(|pen| art.colours[usize::from(pen)])
}

fn backgrounds(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let video = &hw.regs.video;
    let control = video[CONTROL];
    if control & 0x20 != 0 {
        return;
    }
    if control & 0x10 == 0 {
        image(art, 0, [video[FAR_X], video[FAR_Y]], line, pens);
    }
    let near = [video[NEAR_X], video[NEAR_Y]];
    if control & 2 == 0 {
        image(art, 1, near, line, pens);
    } else if control & 4 == 0 && art.layout.images > 2 {
        image(art, 2, near, line, pens);
    }
}

fn image(art: &Art, number: u16, [x, y]: [u8; 2], line: usize, pens: &mut Line) {
    let colours = IMAGE_COLOURS + number * 4;
    let Some(row) = line.checked_sub(usize::from(y) + 16) else {
        return;
    };
    let lines = art.layout.image_lines;
    if row >= lines {
        if row < IMAGE_SPAN && lines == MOON.image_lines {
            pens.fill(colours + 3);
        }
        return;
    }
    let at = (usize::from(number) * lines + row) * 256;
    let source = &art.images[at..at + 256];
    // Column 0 of the image is at pixel x + 124.
    let start = LEFT + 256 - 124 - usize::from(x);
    for (column, pen) in (start..).zip(pens) {
        let ink = source[column & 255];
        if ink != 0 {
            *pen = colours + u16::from(ink);
        }
    }
}

fn text(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let row = (line - 16) & 255;
    let scroll = if row >= art.layout.fixed {
        usize::from(hw.regs.video[SCROLL])
    } else {
        0
    };
    let opaque = row < 7 * 8;
    let (codes, attributes) = hw.text.bytes().split_at(0x400);
    let start = LEFT + 128 - scroll;
    let mut x = 0;
    while x < WIDTH {
        let column = (start + x) & 255;
        let cell = row / 8 * 32 + column / 8;
        let attribute = attributes[cell];
        let code = usize::from(codes[cell]) | usize::from(attribute & 0x80) << 1;
        let colours = u16::from(attribute & 0x7f) * 4;
        let at = code * 64 + row % 8 * 8;
        let source = &art.text[at + column % 8..at + 8];
        for (pen, &ink) in pens[x..].iter_mut().zip(source) {
            if opaque || ink != 0 {
                *pen = colours + u16::from(ink);
            }
        }
        x += source.len();
    }
}

fn sprites(hw: &Hardware, art: &Art, line: usize, pens: &mut Line) {
    let (first, last) = hw.sprites.bytes()[..art.layout.table].split_at(0xc0);
    for group in first.chunks_exact(0x40).chain([last]) {
        for sprite in group.chunks_exact(4).rev() {
            let &[y, attribute, code, x] = sprite else {
                continue;
            };
            // The top line is 257 - y.
            let row = line + usize::from(y);
            if !(257..257 + 16).contains(&row) {
                continue;
            }
            let row = (row - 257) ^ if attribute & 0x80 != 0 { 15 } else { 0 };
            let mirror = if attribute & 0x40 != 0 { 15 } else { 0 };
            let colours = (attribute & 15) << 3;
            let at = usize::from(code & 0x7f) * 256 + row * 16;
            // The left column is at pixel x + 129.
            for column in 0..16 {
                let Some(pen) = (usize::from(x) + 129 + column)
                    .checked_sub(LEFT)
                    .and_then(|x| pens.get_mut(x))
                else {
                    continue;
                };
                let entry = colours | art.sprites[at + (column ^ mirror)];
                if !art.clear[usize::from(entry)] {
                    *pen = SPRITE_COLOURS + u16::from(entry);
                }
            }
        }
    }
}
