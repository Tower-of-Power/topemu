// SPDX-License-Identifier: MPL-2.0
//! Video port, line latch and palette. See crate references 1, 2 and 4.

use crate::{HEIGHT, WIDTH, dma::Dma, ram, word};
use alloc::{sync::Arc, vec};
use top_state::MemBlock;
use top_tms34010::{DPYCTL_ENV, IoReg, Tms34010};

/// Socket organization before the v1 source latch. On the four-bit
/// board the CPU sees duplicated nibbles. Two or three banks of packed
/// pairs drive the four- and six-bit variants. Four byte lanes drive
/// the eight-bit variant. Single-source, crate reference 1.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum YGraphics {
    Planar4 = 4,
    Planar6 = 6,
    Lanes8 = 8,
    /// Already assembled one byte per pixel.
    Unpacked8 = 9,
}

pub(crate) struct Video {
    format: Option<YGraphics>,
    pub gfx: Arc<[u8]>,
    pub vram: MemBlock,
    pub palette: MemBlock,
    pub frame: MemBlock,
    pub shift: MemBlock,
    pub dma: Dma,
}

/// Each socket group contributes two bits per pixel, low pair first.
fn unpack(data: Arc<[u8]>, format: YGraphics) -> Arc<[u8]> {
    let count = match format {
        YGraphics::Planar4 => 2,
        YGraphics::Planar6 => 3,
        YGraphics::Lanes8 => 4,
        YGraphics::Unpacked8 => return data,
    };
    let mut expanded = vec![0; 0x80_0000];
    for (plane, bytes) in data.chunks(0x20_0000).take(count).enumerate() {
        for (group, &packed) in expanded.chunks_exact_mut(4).zip(bytes) {
            if count == 4 {
                group[plane] = packed;
                continue;
            }
            for (lane, pixel) in group.iter_mut().enumerate() {
                *pixel |= ((packed >> (2 * lane)) & 3) << (2 * plane);
            }
        }
    }
    expanded.into()
}

impl Video {
    pub fn new(gfx: Arc<[u8]>, format: Option<YGraphics>) -> Self {
        let y_unit = format.is_some();
        Self {
            format,
            gfx: if let Some(mode) = format {
                unpack(gfx, mode)
            } else {
                gfx
            },
            vram: ram(2, 1, if y_unit { 0x8_0000 } else { 0x10_0000 }),
            palette: ram(2, 2, if y_unit { 0x4000 } else { 0x1_0000 }),
            frame: ram(2, 3, 2 * WIDTH * HEIGHT),
            shift: ram(2, 4, 1024),
            dma: Dma::new(),
        }
    }
    pub fn blit(&mut self, y_unit: bool) {
        self.dma.clock(&mut self.vram, &self.gfx, y_unit);
    }
    pub fn read(&self, byte: usize, pixel: bool) -> u16 {
        let i = 2 * byte + usize::from(!pixel);
        let data = self.vram.bytes();
        u16::from_le_bytes([data[i], data[i + 2]])
    }
    pub fn write(&mut self, byte: usize, pixel: bool, value: u16, mask: u16) {
        let palette = self.dma.palette();
        for (lane, data) in value.to_le_bytes().into_iter().enumerate() {
            if mask.to_le_bytes()[lane] == 0 {
                continue;
            }
            let i = 2 * (byte + lane);
            if pixel {
                assert!(self.vram.write(i, &[data, palette[lane]]));
            } else {
                assert!(self.vram.set(i + 1, data));
            }
        }
    }
    pub fn scan(&mut self, cpu: &Tms34010, y_unit: bool, control: u16) {
        let line = usize::from(cpu.io_reg(IoReg::Vcount));
        if !(20..20 + HEIGHT).contains(&line) {
            return;
        }
        let adr = usize::from(cpu.io_reg(IoReg::Dpyadr));
        let row = (adr >> 4) & 511;
        let start = (((adr & 0x7c) << 4) | usize::from(cpu.io_reg(IoReg::Dpytap))) * 2;
        let output = (line - 20) * WIDTH * 2;
        if cpu.io_reg(IoReg::Dpyctl) & DPYCTL_ENV == 0 {
            assert!(self.frame.fill(output, WIDTH * 2, 0));
            return;
        }
        let mut rgb = [0; WIDTH * 2];
        for (x, pair) in rgb.chunks_exact_mut(2).enumerate() {
            let index = row * 512 + ((start + x) & 511);
            let pen = word(self.vram.bytes(), index * 2);
            let color = match self.format {
                Some(YGraphics::Planar4) => ((pen & 0xf000) >> 8) | (pen & 15),
                Some(YGraphics::Planar6) => (pen & 0xf3f) | ((pen & 0xc000) >> 8),
                Some(YGraphics::Lanes8 | YGraphics::Unpacked8) => pen & 0x1fff,
                None => pen & 0x7fff,
            };
            let value = word(self.palette.bytes(), usize::from(color) * 2) & 0x7fff;
            pair.copy_from_slice(&value.to_le_bytes());
        }
        assert!(self.frame.write(output, &rgb));
        if y_unit && control & 16 == 0 && row < 510 {
            let template = (510 + (row & 1)) * 1024;
            let mut line = [0; 1024];
            line.copy_from_slice(&self.vram.bytes()[template..template + 1024]);
            assert!(self.vram.write(row * 1024, &line));
        }
    }
}
