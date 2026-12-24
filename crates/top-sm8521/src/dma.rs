// SPDX-License-Identifier: MPL-2.0
//! The block-copy unit (crate header, quirks 10 and 11).
//!
//! The registers are `official` \[2] pp. 35 to 40; line lengths and wrapping
//! are `single-source (MAME)` \[4]. How long a copy takes, and whether the
//! core stops for it, is U-4433.

use top_state::Pod;

/// Control bit 7: start. It reads as zero when the copy is done.
pub const START: u8 = 0x80;
/// Control bit 4: the source rows go up.
pub const SOURCE_ROWS_UP: u8 = 0x10;
/// Control bit 3: the source pixels go left.
pub const SOURCE_PIXELS_LEFT: u8 = 0x08;
/// Control bit 0: pixels of value zero are copied too.
pub const OVERWRITE: u8 = 0x01;

/// Bytes of a line in ROM and in extended RAM.
const WIDE_LINE: u32 = 64;

/// A memory the unit reads or writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Space {
    /// Video RAM. The offset includes the page.
    VideoRam,
    /// The external bus: system ROM or cartridge.
    External,
    /// Extended RAM at `E000h`.
    ExtendedRam,
}

/// What the unit asks of the board: one byte at a time.
pub trait DmaBus {
    /// Read a byte. The offset counts from the start of the space.
    fn read(&mut self, space: Space, offset: u32) -> u8;
    /// Write a byte. The space is never [`Space::External`].
    fn write(&mut self, space: Space, offset: u32, value: u8);
}

/// The registers `0034h..003Dh`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Dma {
    /// DMC: start, directions, transfer mode and overwrite.
    #[id(1)]
    pub control: u8,
    /// DMX1, DMY1: the first source pixel.
    #[id(2)]
    pub source: [u8; 2],
    /// DMDX, DMDY: width and height, each less one.
    #[id(3)]
    pub size: [u8; 2],
    /// DMX2, DMY2: the first destination pixel.
    #[id(4)]
    pub destination: [u8; 2],
    /// DMPL: the new value of each pixel value, two bits each.
    #[id(5)]
    pub palette: u8,
    /// DMBR: the 16 KiB page of the external bus.
    #[id(6)]
    pub bank: u8,
    /// DMVP: bit 0 is the source page of video RAM, bit 1 the
    /// destination page.
    #[id(7)]
    pub pages: u8,
}

impl Dma {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        source: [0; 2],
        size: [0; 2],
        destination: [0; 2],
        palette: 0,
        bank: 0,
        pages: 0,
    };
}

/// One end of a copy: where a block lies in a space.
#[derive(Clone, Copy)]
struct Surface {
    space: Space,
    base: u32,
    mask: u32,
    line: u32,
}

impl Surface {
    /// The byte offset and the shift of the pixel at (`x`, `y`). A
    /// coordinate that went below zero has wrapped; the mask keeps the
    /// offset inside the surface.
    const fn locate(self, x: u32, y: u32) -> (u32, u32) {
        let bytes = y.wrapping_mul(self.line).wrapping_add(x >> 2);
        (self.base + (bytes & self.mask), 6 - 2 * (x & 3))
    }
}

impl Dma {
    fn video(self, page_bit: u8, video_line: u32) -> Surface {
        Surface {
            space: Space::VideoRam,
            base: if self.pages & page_bit == 0 {
                0
            } else {
                0x2000
            },
            mask: 0x1fff,
            line: video_line,
        }
    }

    /// Run the copy that a write of [`START`] requested, and clear that
    /// bit. Returns the number of pixels, or `None` when the bit is
    /// clear. The board raises the DMA interrupt after a copy.
    ///
    /// `video_line` is the length in bytes of a video RAM line, which the
    /// LCD horizontal register selects ([`crate::lcd`]).
    pub fn run<B: DmaBus>(&mut self, bus: &mut B, video_line: u32) -> Option<u32> {
        if self.control & START == 0 {
            return None;
        }
        let extended = Surface {
            space: Space::ExtendedRam,
            base: 0,
            mask: 0x1fff,
            line: WIDE_LINE,
        };
        let external = Surface {
            space: Space::External,
            base: u32::from(self.bank & 0x7f) << 14,
            mask: 0x3fff,
            line: WIDE_LINE,
        };
        let mode = (self.control >> 1) & 3;
        let source = match mode {
            1 => external,
            2 => extended,
            _ => self.video(1, video_line),
        };
        let destination = if mode == 3 {
            extended
        } else {
            self.video(2, video_line)
        };
        let [source_x, source_y] = self.source.map(u32::from);
        let [target_x, target_y] = self.destination.map(u32::from);
        let [width, height] = self.size.map(u32::from);
        for row in 0..=height {
            let from_y = if self.control & SOURCE_ROWS_UP == 0 {
                source_y + row
            } else {
                source_y.wrapping_sub(row)
            };
            for column in 0..=width {
                let from_x = if self.control & SOURCE_PIXELS_LEFT == 0 {
                    source_x + column
                } else {
                    source_x.wrapping_sub(column)
                };
                let (offset, shift) = source.locate(from_x, from_y);
                let pixel = (bus.read(source.space, offset) >> shift) & 3;
                if pixel == 0 && self.control & OVERWRITE == 0 {
                    continue;
                }
                let colour = (self.palette >> (2 * pixel)) & 3;
                let (offset, shift) = destination.locate(target_x + column, target_y + row);
                let old = bus.read(destination.space, offset);
                let new = (old & !(3 << shift)) | (colour << shift);
                bus.write(destination.space, offset, new);
            }
        }
        self.control &= !START;
        Some((width + 1) * (height + 1))
    }
}
