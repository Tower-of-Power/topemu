// SPDX-License-Identifier: MPL-2.0
//! DL-2729 object and map scanout, SS foreground and colour SRAM.
//!
//! # Register / port map
//! 04000000 sprite/map RAM, 04080000 colours, 040C0000 PPU, 04100000
//! character bank, 05040001 SS bytes and 05050001 SS registers (stride 2).
//! PPU word offsets 00–1E scroll pairs, 20–5E four map banks, 60–80
//! geometry and scale, 82 list strobe, 86 character page, 88 data bank.
//! Reading 0C samples busy flags, writing it changes scroll pair 3.
//!
//! # Behaviour and quirks
//! 1. Capture the groups, children and scroll pairs on the masked 9 to 8
//!    transition. Read map cells, pens, SS and colours live at the dot.
//! 2. Objects grow up in Y. Reverse cell order and texels together.
//!    Size X=0 inserts a live strip into the same priority order.
//! 3. Effect pixels OR high index bits into the previous pixel. SS is
//!    unscaled and comes last. Digital colour uses bits 7..3 of each DAC.
//! 4. Count 2730 crystal periods per line. Wide mode divides the whole
//!    field by four. A 495-dot interval leaves the last nominal dot blank.
//!
//! # Known unknowns
//! U-5690–5695. Geometry is sampled at the active field boundary. Timing
//! defaults, zoom rounding, map offsets and SS scroll follow the comparison
//! where known. No independent line-zoom or whole-screen flip is assumed.
//!
//! # References
//! - `docs/research/cps3/README.md:69–118,322–406,443–479` (single-source),
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:480–581,909–984,1002–1330,1384–1406,
//!   1762–1787,2485–2497.
//! - `docs/research/cps3/plan.md:85–96,118–134` (beam and partial field).

mod dma;

use crate::{Event, Timing, block};
use top_state::{MemBlock, MemClass, Pod};

pub const WIDTH: usize = 384;
pub const WIDE_WIDTH: usize = 496;
pub const HEIGHT: usize = 224;
const LINE: u32 = 2730;
const FIELD: u32 = 264 * LINE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transfer {
    List,
    Character,
    Palette,
}

#[derive(Clone, Copy, Pod)]
pub struct Display {
    #[id(1)]
    io: [u8; 176],
    #[id(2)]
    ss: [u8; 22],
    #[id(3)]
    offsets: [u8; 32],
    #[id(4)]
    beam: u32,
    #[id(5)]
    pub(super) wide: bool,
    #[id(6)]
    dma: dma::Engine,
    #[id(7)]
    horizontal: [u16; 2],
    #[id(8)]
    vertical: [u16; 2],
}

fn word(bytes: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([bytes[i], bytes[i + 1]])
}
fn long(bytes: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
}

impl Display {
    fn new() -> Self {
        let mut io = [0; 176];
        for (reg, value) in [
            (0x60, 42_u16),
            (0x62, 111),
            (0x64, 495),
            (0x66, 454),
            (0x6e, 64),
            (0x70, 3),
            (0x72, 21),
            (0x74, 245),
            (0x76, 262),
            (0x7e, 64),
            (0x80, 3),
        ] {
            io[reg..reg + 2].copy_from_slice(&value.to_be_bytes());
        }
        Self {
            io,
            ss: [0; 22],
            offsets: [0; 32],
            beam: 0,
            wide: false,
            dma: dma::Engine::IDLE,
            horizontal: [111, 495],
            vertical: [21, 245],
        }
    }

    pub(super) fn valid(&self, tick: u64, crystal: u64, timing: Timing) -> bool {
        u64::from(self.beam) == crystal % u64::from(FIELD)
            && self.dma.valid(tick, timing)
            && self.vertical[0] < self.vertical[1]
            && self.vertical[1] <= 263
            && self.horizontal[0] < self.horizontal[1]
            && self.horizontal[1] <= 683
    }

    pub(super) fn occupied(&self) -> bool {
        self.dma.occupied()
    }

    fn geometry(&mut self) {
        self.wide = self.io[0x81] & 7 == 5;
        let h = [word(&self.io, 0x62), word(&self.io, 0x64)];
        if h[0] < h[1] && h[1] <= 683 {
            self.horizontal = h;
        }
        let v = [word(&self.io, 0x72), word(&self.io, 0x74)];
        if v[0] < v[1] && v[1] <= 263 {
            self.vertical = v;
        }
    }
}

pub(super) struct Video {
    pub(super) regs: Display,
    pub(super) sprite: MemBlock,
    pub(super) captured: MemBlock,
    pub(super) chars: MemBlock,
    pub(super) palette: MemBlock,
    pub(super) ss: MemBlock,
    pub(super) frame: MemBlock,
}

impl Video {
    pub(super) fn new() -> Self {
        let ram = |key, len| block(3, key, MemClass::Volatile, len);
        Self {
            regs: Display::new(),
            sprite: ram(1, 0x8_0000),
            captured: ram(2, 0x8_0000),
            chars: ram(3, 0x80_0000),
            palette: ram(4, 0x4_0000),
            ss: ram(5, 0x8000),
            frame: ram(6, WIDE_WIDTH * HEIGHT * 3),
        }
    }

    pub(super) fn bank(&self) -> u16 {
        word(&self.regs.io, 0x88)
    }

    fn page(&self, a: usize) -> usize {
        (usize::from(self.regs.io[0x87] & 7) << 20) | (a & 0xf_ffff)
    }

    pub(super) fn read(&self, a: usize, floating: u8) -> u8 {
        match a {
            0x0400_0000..=0x0407_ffff => self.sprite.bytes()[a & 0x7_ffff],
            0x0408_0000..=0x040b_ffff => self.palette.bytes()[a & 0x3_ffff],
            0x040c_000c => 0,
            0x040c_000d => self.regs.dma.status(),
            0x0410_0000..=0x041f_ffff => self.chars.bytes()[self.page(a)],
            0x0504_0000..=0x0504_ffff if a & 1 != 0 => self.ss.bytes()[(a & 65535) >> 1],
            _ => floating,
        }
    }

    pub(super) fn write(&mut self, a: usize, b: u8, at: u64, list_cycles: u16) {
        match a {
            0x0400_0000..=0x0407_ffff => assert!(self.sprite.set(a & 0x7_ffff, b)),
            0x0408_0000..=0x040b_ffff => assert!(self.palette.set(a & 0x3_ffff, b)),
            0x040c_0000..=0x040c_00af => {
                let i = a & 255;
                let old = core::mem::replace(&mut self.regs.io[i], b);
                self.trigger(i, old, at, list_cycles);
            }
            0x0410_0000..=0x041f_ffff => assert!(self.chars.set(self.page(a), b)),
            0x0504_0000..=0x0504_ffff if a & 1 != 0 => assert!(self.ss.set((a & 65535) >> 1, b)),
            0x0505_0000..=0x0505_002b if a & 1 != 0 => self.regs.ss[(a & 255) >> 1] = b,
            _ => (),
        }
    }

    pub(super) fn crystal(&mut self, at: u64, emit: &mut impl FnMut(u64, Event)) -> bool {
        self.regs.beam = (self.regs.beam + 1) % FIELD;
        let beam = self.regs.beam;
        let line = u16::try_from(beam / LINE).unwrap_or(0);
        let phase = beam % LINE;
        if phase == 0 {
            emit(at, Event::Raster(line));
            if line == self.regs.vertical[1] {
                emit(at, Event::VBlank);
                return true;
            }
            if line == 0 || line == self.regs.vertical[0] {
                self.regs.geometry();
            }
        }
        let [start, end] = self.regs.vertical;
        let (divider, width) = if self.regs.wide {
            (4, WIDE_WIDTH)
        } else {
            (5, WIDTH)
        };
        if !(start..end).contains(&line) || beam % divider != 0 {
            return false;
        }
        let y = usize::from(line - start);
        let [first, last] = self.regs.horizontal.map(usize::from);
        let dot = (phase / divider) as usize;
        if dot < first || dot - first >= width || y >= HEIGHT {
            return false;
        }
        let x = dot - first;
        let rgb = if dot < last { self.pixel(x, y) } else { [0; 3] };
        assert!(self.frame.write((y * width + x) * 3, &rgb));
        false
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let scale = |i| usize::from(word(&self.regs.io, i).min(128));
        let sx = x * scale(0x6e) / 64;
        let sy = y * scale(0x7e) / 64;
        let mut index = 0;
        let list = self.captured.bytes();
        for group in list[..0x2000].chunks_exact(16) {
            let header = long(group, 0);
            if header >> 31 != 0 {
                break;
            }
            let count = ((header >> 16) & 511) as usize;
            if count == 0 {
                continue;
            }
            let base = ((header & 0x7ff0) as usize) * 16;
            let position = long(group, 4);
            let flags = long(group, 8);
            let scroll = ((header >> 28) & 7) as usize * 4;
            let gx = ((position >> 16) & 1023) as usize
                + usize::from(word(&self.regs.offsets, scroll) & 1023);
            let gy = (position & 1023) as usize
                + usize::from(word(&self.regs.offsets, scroll + 2) & 1023);
            for child in list[base..].chunks_exact(16).take(count) {
                let size = long(child, 8) as usize;
                let rows = (size >> 2) & 3;
                if rows == 0 {
                    continue;
                }
                let pos = long(child, 4) as usize;
                let height = ((size >> 24) & 127) + 1;
                let cy = pos & 1023;
                let columns = size & 3;
                if columns == 0 {
                    let top = 1005_usize.wrapping_sub(cy + gy) & 1023;
                    if sy.wrapping_sub(top) & 1023 < height {
                        self.map((size >> 4) & 3, sx, sy, &mut index);
                    }
                    continue;
                }
                let width = ((size >> 16) & 127) + 1;
                let left = (gx + ((pos >> 16) & 1023) + 1).wrapping_sub(width / 2) & 1023;
                let top = 1006_usize.wrapping_sub(gy + cy + height / 2) & 1023;
                let dx = sx.wrapping_sub(left) & 1023;
                let dy = sy.wrapping_sub(top) & 1023;
                if dx >= width || dy >= height {
                    continue;
                }
                let mut attr = long(child, 0) ^ ((flags >> 16) & 0x1800);
                attr |= (flags >> 16) & 0x400;
                for (enable, mask) in [(30, 0x200), (29, 0x1ff)] {
                    if flags & (1 << enable) != 0 {
                        attr = (attr & !mask) | ((flags >> 16) & mask);
                    }
                }
                let nx = 8 << columns;
                let ny = 8 << rows;
                let mut u = dx * nx / width;
                let mut v = dy * ny / height;
                if attr & 0x1000 != 0 {
                    u = nx - 1 - u;
                }
                if attr & 0x800 != 0 {
                    v = ny - 1 - v;
                }
                let tile = (u / 16) * (ny / 16) + v / 16;
                self.paint(attr & !0x1800, tile, u, v, &mut index);
            }
        }
        let index = self.overlay(x, y).unwrap_or(index);
        let colour = word(self.palette.bytes(), index * 2);
        [0, 5, 10].map(|shift| (((colour >> shift) & 31) << 3).to_le_bytes()[0])
    }

    fn map(&self, layer: usize, x: usize, y: usize, index: &mut usize) {
        let io = &self.regs.io[0x20 + 16 * layer..];
        let flags = word(io, 6);
        if flags & 0x8000 == 0 {
            return;
        }
        let mut v = (y + usize::from(word(io, 2)) + 4) & 1023;
        let mut u = x + usize::from(word(io, 0));
        if flags & 0x400 != 0 {
            v ^= 1023;
        }
        let ram = self.sprite.bytes();
        if flags & 0x4000 != 0 {
            let line = usize::from(io[8] & 127) * 4096 + ((v + 16) & 1023) * 4;
            u += usize::from(word(ram, line) & 1023);
        }
        if flags & 0x800 != 0 {
            u ^= 1023;
        }
        let cell = (((v / 16 + 1) & 63) * 64 + ((u / 16) & 63)) * 4;
        let offset = (usize::from(io[9] & 127) * 4096 + cell) & 0x7_ffff;
        self.paint(long(ram, offset), 0, u, v, index);
    }

    fn paint(&self, attr: u32, tile: usize, u: usize, v: usize, index: &mut usize) {
        let code = ((attr >> 17) as usize + tile) & 0x7fff;
        let x = (u & 15) ^ if attr & 0x1000 != 0 { 15 } else { 0 };
        let y = (v & 15) ^ if attr & 0x800 != 0 { 15 } else { 0 };
        let pen = usize::from(self.chars.bytes()[code * 256 + y * 16 + x]);
        if pen == 0 {
            return;
        }
        let group = (attr & 511) as usize;
        let narrow = attr & 512 != 0;
        if attr & 1024 == 0 {
            *index = group * if narrow { 64 } else { 256 } + pen;
        } else if narrow {
            *index |= (pen & 15) << 13;
        } else {
            *index |= ((pen & 1) << 15) | ((group & 1) << 16);
        }
    }

    fn overlay(&self, x: usize, y: usize) -> Option<usize> {
        let io = &self.regs.ss;
        let ram = self.ss.bytes();
        let le = |i| usize::from(u16::from_le_bytes([ram[i], ram[i + 1]]));
        let y = y + usize::from(io[0x11] & 1) * 256;
        let shift = le(0x2000 + ((y + 511) & 511) * 2);
        let x = (x + shift + usize::from(u16::from_le_bytes([io[7], io[8]]))) & 511;
        let cell = le((y / 8 * 64 + x / 8) * 2);
        let u = (x & 7) ^ if cell & 0x8000 != 0 { 7 } else { 0 };
        let v = (y & 7) ^ if cell & 0x4000 != 0 { 7 } else { 0 };
        let packed = ram[0x4000 + (cell & 511) * 32 + v * 4 + u / 2];
        let pen = usize::from((packed >> ((u & 1) * 4)) & 15);
        let group = ((cell >> 9) & 31) + usize::from(io[0x12]) * 32;
        (pen != 0).then_some(group * 16 + pen)
    }
}
