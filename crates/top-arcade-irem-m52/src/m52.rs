// SPDX-License-Identifier: MPL-2.0
//! # Irem M52: address map and video
//!
//! ## Used in
//!
//! Moon Patrol and its clones. Alpha One uses a changed board, which this
//! module does not cover yet.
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
//! d000–d7ff W    A1–A0 = 0 sound command, 1 flip (bit 0) and coin meters
//! d000–d7ff R    A2–A0 = 0–2 contacts, 3 and 4 DIP switches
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
//!
//! The coin meters are decoded and go nowhere.
//!
//! ## Known unknowns
//!
//! - [U-6582](../../../docs/unknowns/U-6582-m52-scroll-check.md) — what else the scroll board
//!   checks.
//! - [U-6585](../../../docs/unknowns/U-6585-irem-sprite-limits.md) — sprites for each line, and
//!   whether each half of the table serves one half of the screen.
//! - [U-6595](../../../docs/unknowns/U-6595-irem-m52-dip-functions.md) — DIP switches without
//!   a known function.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/m52.cpp:163-283,310-656,885-965`.

use crate::{HEIGHT, Hardware, RegionError, Regions, TOP, WIDTH};
use alloc::{boxed::Box, vec::Vec};

/// Registers of the video board, in the order of the saved state.
pub(crate) const SCROLL: usize = 0;
pub(crate) const NEAR_X: usize = 1;
pub(crate) const NEAR_Y: usize = 2;
pub(crate) const FAR_X: usize = 3;
pub(crate) const FAR_Y: usize = 4;
pub(crate) const CONTROL: usize = 5;
/// 1 mirrors the picture.
pub(crate) const FLIP: usize = 6;
pub(crate) const REGISTERS: usize = 7;

pub(crate) const TEXT_RAM: usize = 0x800;
pub(crate) const SPRITE_RAM: usize = 0x400;
pub(crate) const WORK_RAM: usize = 0x800;

/// First entry of each layer in [`Art::colours`].
const SPRITE_COLOURS: u16 = 512;
const IMAGE_COLOURS: u16 = SPRITE_COLOURS + 256;
/// Lines of a background image in ROM, and of the picture that it makes.
const IMAGE_LINES: usize = 64;
const IMAGE_SPAN: usize = 256;
/// Screen column 0 in the pixel count of the board.
const LEFT: usize = 136;

/// Graphics with one byte for each pixel, and colours as RGB.
pub(crate) struct Art {
    /// 512 characters of 8 × 8.
    text: Box<[u8]>,
    /// 128 sprites of 16 × 16.
    sprites: Box<[u8]>,
    /// Three images of 256 × 64.
    images: Box<[u8]>,
    /// Text pens, sprite lookup entries, then four pens for each image.
    colours: Box<[[u8; 3]]>,
    /// Lookup entries that show what is behind the sprite.
    clear: [bool; 256],
}

/// Output of one gun for the set bits of `value`. The weights are in units of
/// 1/256.
fn gun(value: u8, weights: &[u32]) -> u8 {
    let sum: u32 = (0..)
        .zip(weights)
        .map(|(bit, weight)| u32::from((value >> bit) & 1) * weight)
        .sum();
    ((sum + 128) >> 8).to_le_bytes()[0]
}

fn tile_colour(prom: u8) -> [u8; 3] {
    const THREE: [u32; 3] = [8_508, 18_101, 38_671];
    const TWO: [u32; 2] = [20_814, 44_466];
    [
        gun(prom, &THREE),
        gun(prom >> 3, &THREE),
        gun(prom >> 6, &TWO),
    ]
}

fn sprite_colour(prom: u8) -> [u8; 3] {
    const THREE: [u32; 3] = [6_661, 14_172, 30_276];
    const TWO: [u32; 2] = [15_782, 33_716];
    [
        gun(prom >> 6, &TWO),
        gun(prom >> 3, &THREE),
        gun(prom, &THREE),
    ]
}

/// Bit 7 first.
fn pixel(high: u8, low: u8, column: usize) -> u8 {
    let shift = 7 - column;
    ((high >> shift) & 1) << 1 | ((low >> shift) & 1)
}

impl Art {
    pub(crate) fn new(regions: &Regions) -> Result<Self, RegionError> {
        for (region, size, error) in [
            (&regions.text, 0x2000, RegionError::Text),
            (&regions.sprites, 0x2000, RegionError::Sprites),
            (&regions.backgrounds, 0x3000, RegionError::Backgrounds),
            (&regions.proms, 0x340, RegionError::Proms),
        ] {
            if region.len() != size {
                return Err(error);
            }
        }
        let (low, high) = regions.text.split_at(0x1000);
        let text = (0..512 * 64)
            .map(|at| pixel(high[at / 8], low[at / 8], at % 8))
            .collect();
        let (high, low) = regions.sprites.split_at(0x1000);
        let sprites = (0..128 * 256)
            .map(|at| {
                // The right half of a sprite follows its left half.
                let (row, column) = (at / 16 % 16, at % 16);
                let byte = at / 256 * 32 + column / 8 * 16 + row;
                pixel(high[byte], low[byte], column % 8)
            })
            .collect();
        let images = (0..3 * IMAGE_LINES * 256)
            .map(|at| {
                let byte = regions.backgrounds[at / 4];
                pixel(byte << 4, byte, at % 4)
            })
            .collect();

        let proms = &regions.proms;
        let (background, sprite, lookup) = (&proms[0x200..], &proms[0x220..], &proms[0x240..]);
        let entries = || lookup.iter().map(|&entry| usize::from(entry & 31));
        let mut colours: Vec<_> = proms[..0x200].iter().map(|&v| tile_colour(v)).collect();
        colours.extend(entries().map(|entry| sprite_colour(sprite[entry])));
        colours.extend(
            [0, 4, 8, 12, 0, 1, 2, 3, 0, 17, 18, 19].map(|entry| tile_colour(background[entry])),
        );
        let mut clear = [false; 256];
        for (clear, entry) in clear.iter_mut().zip(entries()) {
            *clear = entry == 0;
        }
        Ok(Self {
            text,
            sprites,
            images,
            colours: colours.into_boxed_slice(),
            clear,
        })
    }
}

impl Hardware {
    pub(crate) fn read(&self, addr: usize) -> u8 {
        match addr {
            0..=0x3fff => self.main[addr],
            0x8000..=0x87ff => self.text.bytes()[addr & 0x7ff],
            0x8800..=0x8fff => {
                let x = self.regs.video[NEAR_X];
                let ones: u8 = (0..7).map(|bit| (x >> bit) & 1).sum();
                ones ^ (x >> 7)
            }
            0xd000..=0xd7ff => match addr & 7 {
                port @ 0..=2 => !self.regs.contacts[port],
                bank @ 3..=4 => self.dips[bank - 3],
                _ => 0xff,
            },
            0xe000..=0xe7ff => self.work.bytes()[addr & 0x7ff],
            _ => 0xff,
        }
    }

    /// Returns whether the byte is a sound command.
    pub(crate) fn write(&mut self, addr: usize, data: u8) -> bool {
        match addr {
            0x8000..=0x87ff => assert!(self.text.set(addr & 0x7ff, data)),
            0xc800..=0xcfff => assert!(self.sprites.set(addr & 0x3ff, data)),
            0xd000..=0xd7ff => match addr & 3 {
                0 => return true,
                1 => self.regs.video[FLIP] = (data ^ !self.dips[1]) & 1,
                _ => {}
            },
            0xe000..=0xe7ff => assert!(self.work.set(addr & 0x7ff, data)),
            _ => {}
        }
        false
    }

    pub(crate) fn output(&mut self, port: usize, data: u8) {
        let register = match port >> 5 {
            0 => SCROLL,
            2 => NEAR_X,
            3 => NEAR_Y,
            4 => FAR_X,
            5 => FAR_Y,
            6 => CONTROL,
            _ => return,
        };
        self.regs.video[register] = data;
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
    } else if control & 4 == 0 {
        image(art, 2, near, line, pens);
    }
}

fn image(art: &Art, number: u16, [x, y]: [u8; 2], line: usize, pens: &mut Line) {
    let colours = IMAGE_COLOURS + number * 4;
    let Some(row) = line.checked_sub(usize::from(y) + 16) else {
        return;
    };
    if row >= IMAGE_SPAN {
        return;
    }
    if row >= IMAGE_LINES {
        pens.fill(colours + 3);
        return;
    }
    let at = (usize::from(number) * IMAGE_LINES + row) * 256;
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
    let scroll = if row >= 192 {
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
    for group in hw.sprites.bytes()[..0x100].chunks_exact(0x40) {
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
