// SPDX-License-Identifier: MPL-2.0
//! CPS-A, CPS-B-21 and CPS-2 OBJ display logic.
//!
//! ## Overview and register map
//! Production two-board cabinets scan one dot per 30 board ticks. Maps
//! and palette source share 192 KiB. OBJ has two 8 KiB banks plus a
//! separate display list. A and B have identical aliases at 8001xx.
//!
//! ```text
//! A 804100 W   +02/04/06 map bases  +08 line table  +0a palette transfer
//!              +0c..16 X/Y offsets  +20 table start +22 flip/gates/rows
//! B 804140 RW  +00/02 factors       +04/06 product  +0e horizontal
//!              +10/12 raster        +26 layers      +28..2e legacy masks
//!              +30 palette pages    +32 ID (ffff)
//! 400000..0b   +04 priority nibbles +08/0a OBJ offsets
//! ```
//!
//! ## Behaviour and quirks
//! 1. Reload nine-bit counters at line zero, otherwise count down. A
//!    match samples the horizontal delay at the start of the line. Both
//!    matches share the same request. Single-source \[1].
//! 2. Map columns restart in 256-pixel bands. A fetch selects even or odd
//!    eight-byte groups within one 2 MiB socket block. The two halves of
//!    a Scroll 1 row belong to different columns. Single-source \[2].
//! 3. Palette holes consume a page only after copying has begun. Scale
//!    RGB444 by (15 + 2 * intensity) / 45. Backdrop is black. Single-source
//!    \[2], provisional intensity curve.
//! 4. Capture the selected bank at line 240. Later opaque records own
//!    overlaps even when priority hides them. Compare against just the
//!    frontmost visible map using all four threshold bits. Cross-checked
//!    comparator, single-source overlap and threshold width \[3,4].
//! 5. Only unflipped blocks wrap the low code nibble on a horizontal
//!    step. Follow the reference over the FPGA on flipped blocks \[3,4].
//!
//! ## Known unknowns
//! U-5641 unbacked addresses, U-5650 latch phase, U-5651 OBJ controls,
//! arbitration and line limits, U-5652 colour response.
//!
//! ## References
//! docs/research/cps2/README.md:61-101,228-362. MAME
//! ec9abd86c6c9029f67e9cf4908ef5426b78d3eab, src/mame/capcom/:
//! - \[1] cps1.cpp:368-420,14854-14862 and cps1_v.cpp:2187-2228.
//! - \[2] cps1_v.cpp:2119-2153,2410-2569,2641-2680,3044-3103,
//!   cps2.cpp:773-801,1816-1847 and cps1.cpp:3862-3911.
//! - \[3] cps2.cpp:765-770,804-1125,1346-1347,1840-1843.
//! - \[4] JTCORES 559abcd0394fe5dc089321dde3a4717b1f26e77c,
//!   jtcps2_obj_scan.v:83-92,130-160 and jtcps2_colmix.v:25-66.

use crate::state::ram;
use top_state::{MemBlock, Pod};

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 224;
const LAYERS: usize = 0x26 / 2;
const PAGES: usize = 0x30 / 2;
const FLIP: u16 = 0x8000;

#[derive(Clone, Copy, Pod)]
pub(super) struct Control {
    #[id(1)]
    a: [u16; 32],
    #[id(2)]
    b: [u16; 32],
    #[id(3)]
    pub output: [u16; 6],
    #[id(4)]
    pub selected: bool,
    #[id(5)]
    vertical: [u16; 2],
    #[id(6)]
    horizontal: u16,
    #[id(7)]
    pending: bool,
    #[id(8)]
    pub ipl: u8,
}

impl Control {
    pub const RESET: Self = {
        let mut b = [0; 32];
        b[8] = 511;
        b[9] = 511;
        Self {
            a: [0; 32],
            b,
            output: [0; 6],
            selected: false,
            vertical: [511; 2],
            horizontal: 0,
            pending: false,
            ipl: 0,
        }
    };

    pub fn valid(&self, x: u16) -> bool {
        self.vertical.iter().all(|&count| count <= 511)
            && self.b[8] <= 511
            && self.b[9] <= 511
            && self.horizontal & !0x1fe == 0
            && (!self.pending || x < self.horizontal)
            && self.ipl & !6 == 0
    }

    pub fn read_b(&self, reg: usize, x: u16) -> u16 {
        match reg {
            2 | 3 => {
                let product = u32::from(self.b[0]) * u32::from(self.b[1]);
                let [lo, mid, high, top] = product.to_le_bytes();
                if reg == 2 {
                    u16::from_le_bytes([lo, mid])
                } else {
                    u16::from_le_bytes([high, top])
                }
            }
            7 => (self.horizontal.wrapping_sub(x & !1) & 0x1fe) | (self.b[7] & 1),
            8 | 9 => self.vertical[reg - 8],
            _ => 0xffff,
        }
    }

    pub fn write_b(&mut self, reg: usize, value: u16, mask: u16) {
        let merged = (self.b[reg] & !mask) | (value & mask);
        match reg {
            8 | 9 => {
                self.b[reg] = merged & 511;
                if value & mask & 0x8000 != 0 {
                    self.vertical[reg - 8] = self.b[reg];
                }
            }
            0 | 1 | 7 | LAYERS..=PAGES => self.b[reg] = merged,
            _ => {}
        }
    }

    fn line(&mut self, y: usize) {
        self.horizontal = self.b[7] & 0x1fe;
        for (i, counter) in self.vertical.iter_mut().enumerate() {
            *counter = if y == 0 {
                self.b[8 + i]
            } else {
                counter.wrapping_sub(1) & 511
            };
        }
        self.pending = self.vertical.contains(&0);
    }
}

#[derive(Clone, Copy, Default)]
struct Object {
    color: usize,
    priority: u16,
}

pub(super) struct Video {
    pub control: Control,
    pub gfx: MemBlock,
    pub palette: MemBlock,
    pub banks: [MemBlock; 2],
    pub display: MemBlock,
    pub frame: MemBlock,
    // Derived solely from captured records, immutable media and offsets.
    row: Option<usize>,
    objects: [Object; WIDTH],
}

pub(super) fn word(bytes: &[u8], offset: usize) -> u16 {
    bytes
        .get(offset..offset + 2)
        .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

fn base(value: u16, alignment: usize) -> usize {
    (usize::from(value) << 8) & (0x4_0000 - alignment)
}

fn tile(column: usize, row: usize, size: usize) -> usize {
    let band = 256 / size;
    (row / band * 64 + column) * band + row % band
}

fn raw_address(decoded: usize) -> usize {
    let block = decoded & !0x1f_ffff;
    let odd = (decoded >> 20) & 1;
    block | ((decoded & 0xf_fff8) << 1) | (odd << 3) | (decoded & 7)
}

fn pen(rom: &[u8], group: usize, x: usize) -> Option<usize> {
    let offset = raw_address(group);
    let planes = rom.get(offset..offset + 4)?;
    let mut ink = 0;
    for (i, plane) in planes.iter().enumerate() {
        ink |= usize::from((plane >> (7 - (x & 7))) & 1) << i;
    }
    (ink != 15).then_some(ink)
}

fn rgb(value: u16) -> [u8; 3] {
    let gain = 15 + 2 * (value >> 12);
    [8_u32, 4, 0].map(|shift| (((value >> shift) & 15_u16) * 17 * gain / 45).to_le_bytes()[0])
}

impl Video {
    pub fn new() -> Self {
        Self {
            control: Control::RESET,
            gfx: ram(4, 0x3_0000),
            palette: ram(5, 6 * 0x400),
            banks: [ram(6, 0x2000), ram(7, 0x2000)],
            display: ram(8, 0x2000),
            frame: ram(9, WIDTH * HEIGHT * 3),
            row: None,
            objects: [Object::default(); WIDTH],
        }
    }

    pub fn invalidate(&mut self) {
        self.row = None;
    }

    pub fn write_a(&mut self, reg: usize, value: u16, mask: u16) {
        let a = &mut self.control.a;
        a[reg] = (a[reg] & !mask) | (value & mask);
        if reg == 5 {
            let pages = self.control.b[PAGES] & 63;
            let source = base(a[5], 0x400);
            let first = pages.trailing_zeros() as usize;
            for page in first..6 {
                if pages & (1 << page) != 0 {
                    let at = source + (page - first) * 0x400;
                    if let Some(data) = self.gfx.bytes().get(at..at + 0x400) {
                        assert!(self.palette.write(page * 0x400, data));
                    }
                }
            }
        }
    }

    pub fn capture(&mut self) {
        let source = &self.banks[usize::from(self.control.selected)];
        assert!(self.display.write(0, source.bytes()));
        self.invalidate();
    }

    /// Returns true on the raster comparator edge, even if IPL4 was held.
    pub fn dot(&mut self, rom: &[u8], x: usize, y: usize) -> bool {
        if x == 0 {
            self.control.line(y);
            if y == 240 {
                self.capture();
                self.control.ipl |= 2;
            }
        }
        let matched = self.control.pending && x == usize::from(self.control.horizontal);
        if matched {
            self.control.pending = false;
            self.control.ipl |= 4;
        }
        if (64..448).contains(&x) && (16..240).contains(&y) {
            let color = self.compose(rom, x, y);
            let pixel = color.map_or([0; 3], |i| rgb(word(self.palette.bytes(), i * 2)));
            assert!(self.frame.write(((y - 16) * WIDTH + x - 64) * 3, &pixel));
        }
        matched
    }

    fn scroll(&self, rom: &[u8], layer: usize, x: usize, y: usize) -> Option<usize> {
        let a = &self.control.a;
        let gate = 1 << layer;
        if self.control.b[LAYERS] & gate == 0 || (layer != 1 && a[17] & gate == 0) {
            return None;
        }
        let map = self.gfx.bytes();
        let delta = if layer == 2 && a[17] & 1 != 0 {
            let row = (y + usize::from(a[16])) & 1023;
            usize::from(word(map, base(a[4], 0x800) + row * 2))
        } else {
            0
        };
        let size = 4 << layer;
        let sx = x + usize::from(a[4 + layer * 2]) + delta;
        let sy = y + usize::from(a[5 + layer * 2]);
        let col = sx / size % 64;
        let index = tile(col, sy / size % 64, size);
        let at = base(a[layer], 0x4000) + index * 4;
        let entry = map.get(at..at + 4)?;
        let code = usize::from(word(entry, 0)) & if layer == 3 { 0x3fff } else { 0xffff };
        let attr = usize::from(word(entry, 2));
        let flip = |v: usize, bit: usize| {
            if attr & bit == 0 {
                v % size
            } else {
                size - 1 - v % size
            }
        };
        let tx = flip(sx, 32);
        let ty = flip(sy, 64);
        let group = if layer == 1 { col & 1 } else { tx / 8 };
        let stride = (size / 2).max(8);
        let address = 0x80_0000 + (code * size + ty) * stride + group * 4;
        Some(layer * 512 + (attr & 31) * 16 + pen(rom, address, tx)?)
    }

    fn object_row(&mut self, rom: &[u8], y: usize) {
        self.row = Some(y);
        self.objects.fill(Object::default());
        let offsets = self.control.output;
        for record in self.display.bytes().chunks_exact(8) {
            let left = usize::from(word(record, 0));
            let top = usize::from(word(record, 2));
            let attr = usize::from(word(record, 6));
            if top & 0x8000 != 0 || attr >> 8 == 0xff {
                break;
            }
            let adjust = |i: usize| {
                if attr & 128 == 0 {
                    usize::from(offsets[i])
                } else {
                    0
                }
            };
            let dy = (y + adjust(5)).wrapping_sub(top + 16) & 1023;
            let height = ((attr >> 12) + 1) * 16;
            if dy >= height {
                continue;
            }
            let width = (((attr >> 8) & 15) + 1) * 16;
            let sy = if attr & 64 == 0 { dy } else { height - 1 - dy };
            let start = usize::from(word(record, 4)) | ((top & 0x6000) << 3);
            let line = start + (sy / 16) * 16;
            let origin = (left + 64).wrapping_sub(adjust(4)) & 1023;
            for dx in 0..width {
                let x = (origin + dx) & 1023;
                if !(64..448).contains(&x) {
                    continue;
                }
                let sx = if attr & 32 == 0 { dx } else { width - 1 - dx };
                let code = if attr & 0x60 == 0 {
                    (line & !15) | ((line + sx / 16) & 15)
                } else {
                    line + sx / 16
                };
                let address = code * 128 + (sy & 15) * 8 + (sx & 8) / 2;
                if let Some(ink) = pen(rom, address, sx) {
                    self.objects[x - 64] = Object {
                        color: (attr & 31) * 16 + ink,
                        priority: word(record, 0) >> 13,
                    };
                }
            }
        }
    }

    fn compose(&mut self, rom: &[u8], x: usize, y: usize) -> Option<usize> {
        let (x, y) = if self.control.a[17] & FLIP != 0 {
            (511 - x, 255 - y)
        } else {
            (x, y)
        };
        if self.row != Some(y) {
            self.object_row(rom, y);
        }
        let object = self.objects[x - 64];
        let order = self.control.b[LAYERS];
        for shift in [12, 10, 8, 6] {
            let layer = usize::from((order >> shift) & 3_u16);
            if layer != 0 {
                if let Some(pixel) = self.scroll(rom, layer, x, y) {
                    let threshold = (self.control.output[2] >> (layer * 4)) & 15;
                    return Some(if object.priority > threshold {
                        object.color
                    } else {
                        pixel
                    });
                }
            }
        }
        (object.priority != 0).then_some(object.color)
    }
}

#[cfg(test)]
mod tests;
