// SPDX-License-Identifier: MPL-2.0
//! Host registers and shared texture apertures (quirks 1–5, 24 and 30).

use top_state::pod_struct;

use crate::{HuC6273, contract::Drawing};

pub(crate) const RHIT: u16 = 1 << 15;
pub(crate) const HBL: u16 = 1 << 14;
pub(crate) const VBL: u16 = 1 << 13;
pub(crate) const HSY: u16 = 1 << 12;
pub(crate) const VSY: u16 = 1 << 11;
pub(crate) const RBDONE: u16 = 1 << 10;
pub(crate) const TESYNC: u16 = 1 << 9;
pub(crate) const SPDONE: u16 = 1 << 8;
pub(crate) const CMDONE: u16 = 1 << 7;
pub(crate) const PESYNC: u16 = 1 << 6;
pub(crate) const AEMP: u16 = 1 << 5;
pub(crate) const CSE: u16 = 1 << 4;
pub(crate) const AFL: u16 = 1 << 3;
pub(crate) const OVF: u16 = 1 << 2;
pub(crate) const FSY: u16 = 1 << 1;
const IRQ_BITS: u16 = !1;

pub(crate) const SEL: u16 = 1 << 15;
pub(crate) const GSTD: u16 = 1 << 14;
pub(crate) const FGST: u16 = 1 << 13;
pub(crate) const NTRM: u16 = 1;

#[derive(Clone, Copy)]
pub(crate) struct Registers {
    pub thresholds: u16,
    pub bank: u8,
    pub macro_start: u16,
    pub macro_count: u16,
    pub irq_mask: u16,
    pub irq_status: u16,
    pub readback: u16,
    pub hblank: u16,
    pub vblank: u16,
    pub sprite_hi: u16,
    pub sprite_lo: u16,
    pub mode: u16,
    pub display: u16,
    pub hold: bool,
    pub raster_compare: u16,
    pub memory_test: u16,
}

impl Registers {
    pub const HBL_RESET: u16 = 0x94a9;
    pub const VBL_RESET: u16 = 0x8193;

    fn fifo_conditions(self, free: u8) -> u16 {
        let free = u16::from(free);
        let empty = if free >= (self.thresholds >> 4) {
            AEMP
        } else {
            0
        };
        let full = if free <= (self.thresholds & 15) {
            AFL
        } else {
            0
        };
        empty | full
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self {
            thresholds: 0x0205,
            bank: 0,
            macro_start: 0,
            macro_count: 0,
            irq_mask: 0,
            irq_status: AEMP,
            readback: 0,
            hblank: Self::HBL_RESET,
            vblank: Self::VBL_RESET,
            sprite_hi: 0,
            sprite_lo: 0,
            mode: 0,
            display: 0x1200,
            hold: false,
            raster_compare: 0,
            memory_test: 0,
        }
    }
}

pod_struct!(Registers {
    1 => thresholds: u16 => 0..1024,
    2 => bank: u8 => 0..32,
    3 => macro_start: u16,
    4 => macro_count: u16,
    5 => irq_mask: u16,
    6 => irq_status: u16,
    7 => readback: u16,
    8 => hblank: u16,
    9 => vblank: u16,
    10 => sprite_hi: u16 => 0..2048,
    11 => sprite_lo: u16,
    12 => mode: u16,
    13 => display: u16,
    14 => hold: bool,
    15 => raster_compare: u16 => 0..512,
    16 => memory_test: u16,
});

impl<B: Drawing> HuC6273<B> {
    /// Read one aligned 16-bit host register or texture-aperture halfword.
    /// The offset is relative to the 1 MiB Aurora decode window.
    #[must_use]
    pub fn read16(&self, offset: u32) -> u16 {
        if offset & 1 != 0 {
            return 0;
        }
        let regs = &self.front.regs;
        match offset {
            0x00 | 0x02 => {
                if self.front.macro_dma.active {
                    0
                } else {
                    u16::from(self.front.fifo.free())
                }
            }
            0x04 => regs.thresholds,
            0x06 => u16::from(regs.bank),
            0x08 => regs.macro_start,
            0x0a => regs.macro_count,
            0x0c => regs.irq_mask & IRQ_BITS,
            0x10 => regs.irq_status & IRQ_BITS,
            0x12 => regs.readback,
            0x14 => regs.hblank,
            0x16 => regs.vblank,
            0x18 => regs.sprite_hi,
            0x1a => regs.sprite_lo,
            0x1c | 0x1e => self.drawing.collision_read(((offset - 0x1c) / 2) as u8),
            0x20..=0x26 => self.drawing.clip_read(((offset - 0x20) / 2) as u8),
            0x28 => self.status(),
            0x2a => self.diagnostics(),
            0x2c => regs.display,
            0x2e => self.straps.bits(),
            0x30 => u16::from(regs.hold),
            0x3c => regs.raster_compare,
            0x42 => regs.memory_test,
            0x60..=0x7e => self.front.te.result[((offset - 0x60) / 2) as usize],
            0x10000..=0x1fffe => self.packed_read(self.direct_address(offset - 0x10000)),
            0x20000..=0x3fffe => self.texture_read(self.direct_address((offset - 0x20000) / 2)),
            _ => 0,
        }
    }

    /// Write one aligned 16-bit host register or texture-aperture halfword.
    /// The offset is relative to the 1 MiB Aurora decode window.
    pub fn write16(&mut self, offset: u32, value: u16) {
        if offset & 1 != 0 || (self.front.timing.recovery != 0 && offset != 0x2e) {
            return;
        }
        let regs = &mut self.front.regs;
        match offset {
            0x00 | 0x02 if !self.front.macro_dma.active => {
                if !self.push_fifo(value) {
                    self.raise(OVF);
                }
            }
            0x04 => {
                let free = self.front.fifo.free();
                let before = regs.fifo_conditions(free);
                regs.thresholds = value & 0x03ff;
                self.fifo_edges(before);
            }
            0x06 => regs.bank = (value & 31) as u8,
            0x08 => regs.macro_start = value & !1,
            0x0a => {
                regs.macro_count = value & !1;
                self.request_macro();
            }
            0x0c => regs.irq_mask = value & IRQ_BITS,
            0x0e if !self.front.timing.irq_override => {
                regs.irq_status &= !(value & !self.front.timing.irq_set);
            }
            0x10 => {
                regs.irq_status = value & IRQ_BITS;
                self.front.timing.irq_override = true;
            }
            0x12 => self.post_readback(value),
            0x14 => regs.hblank = value,
            0x16 => regs.vblank = value,
            0x18 => regs.sprite_hi = value & 0x07ff,
            0x1a => {
                regs.sprite_lo = value;
                self.start_sprites();
            }
            0x1c | 0x1e => self
                .drawing
                .collision_write(((offset - 0x1c) / 2) as u8, value),
            0x20..=0x26 => self.drawing.clip_write(((offset - 0x20) / 2) as u8, value),
            0x28 => regs.mode = value & (SEL | GSTD | FGST | NTRM),
            0x2c => regs.display = value & !0x0040,
            0x2e if value & 2 != 0 => self.hard_reset(),
            0x2e if value & 1 != 0 => self.restart(),
            0x30 => {
                regs.hold = value & 1 != 0;
                self.front.timing.hold_latched |= regs.hold;
            }
            0x3c => {
                let old = regs.raster_compare;
                regs.raster_compare = value & 0x01ff;
                if old != regs.raster_compare && regs.raster_compare == self.front.timing.raster {
                    self.raise(RHIT);
                }
            }
            0x42 => regs.memory_test = value,
            0x10000..=0x1fffe => {
                let address = self.direct_address(offset - 0x10000);
                let [lo, hi] = value.to_le_bytes();
                self.texture_write(address, u16::from(lo));
                self.texture_write(address + 1, u16::from(hi));
            }
            0x20000..=0x3fffe => {
                self.texture_write(self.direct_address((offset - 0x20000) / 2), value)
            }
            _ => {}
        }
    }

    /// V810 aligned FIFO word store. The low halfword reaches the FIFO first.
    /// Other 32-bit stores are unsupported and have no effect.
    pub fn write32(&mut self, offset: u32, value: u32) {
        if offset == 0 {
            let bytes = value.to_le_bytes();
            self.write16(0, u16::from_le_bytes([bytes[0], bytes[1]]));
            self.write16(2, u16::from_le_bytes([bytes[2], bytes[3]]));
        }
    }

    pub(crate) fn raise(&mut self, causes: u16) {
        self.front.timing.irq_set |= causes;
        if !self.front.timing.irq_override {
            self.front.regs.irq_status |= causes;
        }
    }

    pub(crate) fn post_readback(&mut self, value: u16) {
        self.front.regs.readback = value;
        self.raise(RBDONE);
    }

    pub(crate) fn push_fifo(&mut self, word: u16) -> bool {
        let before = self.front.regs.fifo_conditions(self.front.fifo.free());
        let accepted = self.front.fifo.push(word);
        self.fifo_edges(before);
        accepted
    }

    pub(crate) fn pop_fifo(&mut self) -> Option<u16> {
        let before = self.front.regs.fifo_conditions(self.front.fifo.free());
        let word = self.front.fifo.pop();
        self.fifo_edges(before);
        word
    }

    pub(crate) fn fifo_conditions(&self) -> u16 {
        self.front.regs.fifo_conditions(self.front.fifo.free())
    }

    pub(crate) fn fifo_edges(&mut self, before: u16) {
        self.raise(self.fifo_conditions() & !before);
    }

    fn direct_address(&self, offset: u32) -> u32 {
        u32::from(self.front.regs.bank) * 65536 + offset
    }

    pub(crate) fn texture_read(&self, texel: u32) -> u16 {
        self.drawing
            .texture_read(texel & self.straps.address_mask())
            & self.straps.texel_mask()
    }

    fn texture_write(&mut self, texel: u32, value: u16) {
        self.drawing.texture_write(
            texel & self.straps.address_mask(),
            value & self.straps.texel_mask(),
        );
    }

    pub(crate) fn packed_read(&self, address: u32) -> u16 {
        u16::from_le_bytes([
            self.texture_read(address) as u8,
            self.texture_read(address + 1) as u8,
        ])
    }
}
