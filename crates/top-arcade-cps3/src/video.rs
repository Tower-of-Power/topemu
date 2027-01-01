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
//! 5. `scan.rs` composes whole lines and draws the passed dots before
//!    each change of the live state.
//! 6. SS scroll counts from the sync, not from the first visible dot:
//!    column = dot + 07/08 - 10 + row shift, row = line + 10/11 + 3, both
//!    modulo 512. The standard picture starts at dot 111 and line 21 with
//!    scroll -101 and -24, so it starts at column 0 and row 0. Scroll -280
//!    selects the other 256 rows. The row shift is the entry of the row
//!    above. Both constants come from that one timing (U-5693).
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
mod scan;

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

    /// Column and row of the SS map at the first dot of the picture,
    /// before the row shift.
    fn text_origin(&self) -> [usize; 2] {
        let scroll = |i| u16::from_le_bytes([self.ss[i], self.ss[i + 1]]);
        let column = self.horizontal[0].wrapping_add(scroll(7)).wrapping_sub(10);
        let row = self.vertical[0].wrapping_add(scroll(0x10)).wrapping_add(3);
        [column, row].map(|v| usize::from(v & 511))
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
    scan: scan::Scan,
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
            scan: scan::Scan::new(),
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
            0x0400_0000..=0x0407_ffff => {
                let i = a & 0x7_ffff;
                self.disturb_map(i);
                assert!(self.sprite.set(i, b));
            }
            0x0408_0000..=0x040b_ffff => {
                self.draw();
                assert!(self.palette.set(a & 0x3_ffff, b));
            }
            0x040c_0000..=0x040c_00af => {
                let i = a & 255;
                let old = self.regs.io[i];
                // Map banks, zoom and the list strobe. Others act through
                // the list copy or at the next geometry sample.
                if old != b && (0x20..0x84).contains(&i) {
                    self.disturb();
                }
                self.regs.io[i] = b;
                self.trigger(i, old, at, list_cycles);
            }
            0x0410_0000..=0x041f_ffff => {
                let i = self.page(a);
                self.disturb_cell(i);
                assert!(self.chars.set(i, b));
            }
            0x0504_0000..=0x0504_ffff if a & 1 != 0 => {
                let i = (a & 65535) >> 1;
                if self.ss.get(i) != Some(b) {
                    self.disturb();
                }
                assert!(self.ss.set(i, b));
            }
            0x0505_0000..=0x0505_002b if a & 1 != 0 => {
                self.disturb();
                self.regs.ss[(a & 255) >> 1] = b;
            }
            _ => (),
        }
    }

    /// Crystal periods up to and including the next line start.
    pub(super) fn line_left(&self) -> u32 {
        LINE - self.regs.beam % LINE
    }

    /// Pass crystal periods that do not start a line.
    pub(super) fn coast(&mut self, periods: u32) {
        self.regs.beam += periods;
    }

    pub(super) fn crystal(&mut self, at: u64, emit: &mut impl FnMut(u64, Event)) -> bool {
        self.step();
        let beam = self.regs.beam;
        if beam % LINE == 0 {
            let line = u16::try_from(beam / LINE).unwrap_or(0);
            emit(at, Event::Raster(line));
            if line == self.regs.vertical[1] {
                emit(at, Event::VBlank);
                return true;
            }
            if line == 0 || line == self.regs.vertical[0] {
                self.regs.geometry();
            }
        }
        false
    }
}

#[cfg(test)]
mod tests;
