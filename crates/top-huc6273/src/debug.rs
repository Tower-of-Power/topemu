// SPDX-License-Identifier: MPL-2.0
//! Passive Aurora register, command FIFO and memory inspection.

use crate::HuC6273;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetiredCommand {
    pub opcode: u8,
    pub option: u8,
    pub words: u8,
    pub prefix: [u16; 4],
}

/// Current host registers and parser state. FIFO words are ordered from the head.
#[derive(Clone, Copy)]
pub struct DebugView {
    pub registers: [u16; 64],
    pub mode: u16,
    pub line: u16,
    pub dot: u16,
    pub front: u8,
    pub irq: bool,
    pub banks: u8,
    pub texel_bits: u8,
    pub fifo: [u16; crate::fifo::CAPACITY as usize],
    pub fifo_len: u8,
    pub packet: Option<(u16, u8, u8)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPlane {
    Display(u8),
    Depth,
    Texture(u8),
}

impl HuC6273 {
    /// Read live host-visible values without draining the FIFO or changing latches.
    #[must_use]
    pub fn debug_view(&self) -> DebugView {
        DebugView {
            registers: core::array::from_fn(|i| {
                self.read16(u32::try_from(i * 2).unwrap_or_default())
            }),
            mode: self.front.regs.mode,
            line: self.front.timing.raster,
            dot: self.front.timing.dot,
            front: self.debug_outputs().0,
            irq: self.irq_line(),
            banks: self.debug_texture_banks(),
            texel_bits: if self.straps.wide_texels { 12 } else { 9 },
            fifo: self.front.fifo.debug_words(),
            fifo_len: crate::fifo::CAPACITY - self.front.fifo.free(),
            packet: self.front.parser.debug_packet(),
        }
    }

    /// The selected display buffer and pending interrupt causes.
    #[must_use]
    pub const fn debug_outputs(&self) -> (u8, u16) {
        (self.pixel.debug_front(), self.front.regs.irq_status)
    }

    fn debug_texture_banks(&self) -> u8 {
        (self.straps.texel_count() >> 16).to_le_bytes()[0]
    }

    /// Dimensions in display order, or the physical dimensions of a texture bank.
    #[must_use]
    pub fn debug_size(&self, plane: DebugPlane) -> Option<(u16, u16)> {
        match plane {
            DebugPlane::Display(0 | 1) | DebugPlane::Depth => Some(self.pixel.active_size()),
            DebugPlane::Texture(bank) if bank < self.debug_texture_banks() => Some((256, 256)),
            _ => None,
        }
    }

    /// Raw word and palette bus value at a pixel. Depth and texture return
    /// the raw word in both positions. Display reads skip hidden clear.
    #[must_use]
    pub fn debug_sample(&self, plane: DebugPlane, x: u16, y: u16) -> Option<(u16, u16)> {
        let (width, height) = self.debug_size(plane)?;
        if x >= width || y >= height {
            return None;
        }
        match plane {
            DebugPlane::Display(buffer) => self.pixel.debug_display(buffer, x, y),
            DebugPlane::Depth => self.pixel.debug_depth(x, y).map(|word| (word, word)),
            DebugPlane::Texture(bank) => {
                let address = (u32::from(bank) << 16) | (u32::from(y) << 8) | u32::from(x);
                let word = self.texture.read(address);
                Some((word, word))
            }
        }
    }
}
