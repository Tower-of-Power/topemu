// SPDX-License-Identifier: MPL-2.0
//! PC-FX interrupt controller, ports E00–EFF. See [board notes 8–10](super::board)
//! (level lines, priority and the all-masked write lock). U-1714 tracks reset defaults
//! and the address-error input.

use top_state::Pod;
use top_v810::InterruptLines;

use super::board::PCFX_IRQ_LEVEL_BASE;

#[derive(Clone, Copy, Pod)]
pub(super) struct Interrupt {
    #[id(1)]
    mask: u16,
    #[id(2)]
    level0: u16,
    #[id(3)]
    level1: u16,
}

impl Interrupt {
    /// Reset masks every source and clears both level registers (board note 21).
    /// The manual gives nonzero levels (U-1714).
    pub const RESET: Self = Self {
        mask: 0xffff,
        level0: 0,
        level1: 0,
    };

    pub fn fxga() -> Self {
        Self {
            level0: 7,
            ..Self::RESET
        }
    }

    pub fn read(self, port: u32, lines: u8) -> u16 {
        match port & 0xc0 {
            0 => u16::from(lines),
            0x40 => self.mask,
            0x80 => self.level0,
            _ => self.level1,
        }
    }

    pub const fn write(&mut self, port: u32, value: u16) {
        match port & 0xc0 {
            0x40 => self.mask = value & 0x7f,
            0x80 if self.mask == 0x7f => self.level0 = value & 0xfff,
            0xc0 if self.mask == 0x7f => self.level1 = value & 0x1ff,
            _ => {}
        }
    }

    pub fn pins(self, lines: u8) -> InterruptLines {
        let active = u16::from(lines) & !self.mask;
        let levels = u32::from(self.level0) | (u32::from(self.level1) << 12);
        let irq = (0..7)
            .filter(|&bit| active & (1 << bit) != 0)
            .map(|bit| ((levels >> (3 * bit)) & 7).to_le_bytes()[0] + PCFX_IRQ_LEVEL_BASE)
            .max();
        InterruptLines { irq, nmi: false }
    }

    pub const fn valid(self) -> bool {
        (self.mask <= 0x7f || self.mask == 0xffff) && self.level0 <= 0xfff && self.level1 <= 0x1ff
    }
}
