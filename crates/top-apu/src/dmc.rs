// SPDX-License-Identifier: MPL-2.0
//! Delta modulation output, buffered reader, and DMA handoff (S-NES-APU §4).

use top_state::Pod;

use crate::NesApuRevision;

const NTSC_PERIODS: [u16; 16] = [
    428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54,
];
const PAL_PERIODS: [u16; 16] = [
    398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50,
];

pub(crate) const BUFFER_FULL: u8 = 1;
pub(crate) const SILENT: u8 = 2;
pub(crate) const IRQ: u8 = 4;
pub(crate) const REQUESTED: u8 = 8;
pub(crate) const IMPLICIT_STOP: u8 = 16;

pub(crate) fn rate_period(revision: NesApuRevision, control: u8) -> u16 {
    let index = usize::from(control & 0x0f);
    if revision.pal() {
        PAL_PERIODS[index]
    } else {
        NTSC_PERIODS[index]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmcDmaKind {
    /// Initial fetch after the phase-dependent enable delay.
    Load,
    /// Fetch after the output unit takes the buffered byte.
    Reload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmcDmaAction {
    /// Attempt halt on the upcoming bus cycle, using the current reader address.
    Start(DmcDmaKind),
    /// Cancel an outstanding reader request if it has yet to commit.
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Dmc {
    #[id(1)]
    pub(crate) control: u8,
    #[id(2)]
    pub(crate) address_latch: u8,
    #[id(3)]
    pub(crate) length_latch: u8,
    #[id(4)]
    pub(crate) address: u16,
    #[id(5)]
    pub(crate) remaining: u16,
    #[id(6)]
    pub(crate) timer: u16,
    #[id(7)]
    pub(crate) level: u8,
    #[id(8)]
    pub(crate) buffer: u8,
    #[id(9)]
    pub(crate) shifter: u8,
    #[id(10)]
    pub(crate) bits: u8,
    #[id(11)]
    pub(crate) flags: u8,
    #[id(12)]
    pub(crate) load_delay: u8,
    #[id(13)]
    pub(crate) disable_delay: u8,
}

impl Dmc {
    pub(crate) const fn cold(revision: NesApuRevision) -> Self {
        Self {
            control: 0,
            address_latch: 0,
            length_latch: 0,
            address: 0xc000,
            remaining: 0,
            timer: if revision.pal() {
                PAL_PERIODS[0]
            } else {
                NTSC_PERIODS[0]
            },
            level: 0,
            buffer: 0,
            shifter: 0,
            bits: 8,
            flags: SILENT,
            load_delay: 0,
            disable_delay: 0,
        }
    }

    pub(crate) fn reset(&mut self, revision: NesApuRevision) {
        let address_latch = self.address_latch;
        let length_latch = self.length_latch;
        *self = Self::cold(revision);
        self.address_latch = address_latch;
        self.length_latch = length_latch;
    }

    pub(crate) const fn address(self) -> u16 {
        self.address
    }

    pub(crate) const fn irq(self) -> bool {
        self.flags & IRQ != 0
    }

    pub(crate) const fn status(self) -> u8 {
        (if self.remaining != 0 { 0x10 } else { 0 }) | (if self.irq() { 0x80 } else { 0 })
    }

    pub(crate) fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0x4010 => {
                self.control = value & 0xcf;
                if value & 0x80 == 0 {
                    self.flags &= !IRQ;
                }
            }
            0x4011 => self.level = value & 0x7f,
            0x4012 => self.address_latch = value,
            0x4013 => self.length_latch = value,
            _ => {}
        }
    }

    fn restart(&mut self) {
        self.address = 0xc000 | (u16::from(self.address_latch) << 6);
        self.remaining = (u16::from(self.length_latch) << 4) | 1;
    }

    pub(crate) fn enable(&mut self, enabled: bool, is_put: bool) {
        self.flags &= !IRQ;
        if enabled {
            self.disable_delay = 0;
            self.flags &= !IMPLICIT_STOP;
            if self.remaining == 0 {
                self.restart();
                // This cycle is counted at its trailing edge. The halt is
                // eligible on the GET at write+4 or write+3 respectively.
                self.load_delay = if is_put { 3 } else { 4 };
            }
        } else if self.disable_delay == 0 && self.remaining != 0 {
            self.disable_delay = if is_put { 3 } else { 2 };
        }
    }

    pub(crate) fn tick(&mut self, revision: NesApuRevision, is_put: bool) -> Option<DmcDmaAction> {
        let load_due = self.load_delay == 1;
        self.load_delay = self.load_delay.saturating_sub(1);
        let disable_due = self.disable_delay == 1;
        self.disable_delay = self.disable_delay.saturating_sub(1);

        // These are even CPU-cycle periods. Clock the output on GET so that
        // a reload can halt on the immediately following PUT.
        let mut emptied = false;
        if !is_put {
            self.timer -= 2;
            if self.timer == 0 {
                let table = if revision.pal() {
                    PAL_PERIODS
                } else {
                    NTSC_PERIODS
                };
                self.timer = table[usize::from(self.control & 15)];
                emptied = self.clock_output();
            }
        }

        if disable_due {
            self.remaining = 0;
            self.load_delay = 0;
            self.flags &= !(REQUESTED | IMPLICIT_STOP);
            return Some(DmcDmaAction::Abort);
        }

        if self.remaining == 0 || self.flags & (BUFFER_FULL | REQUESTED) != 0 {
            return None;
        }
        let kind = if load_due {
            DmcDmaKind::Load
        } else if emptied && self.load_delay == 0 {
            DmcDmaKind::Reload
        } else {
            return None;
        };
        if self.flags & IMPLICIT_STOP != 0 {
            self.flags &= !IMPLICIT_STOP;
            self.disable_delay = 1;
        }
        self.flags |= REQUESTED;
        Some(DmcDmaAction::Start(kind))
    }

    fn clock_output(&mut self) -> bool {
        if self.flags & SILENT == 0 {
            if self.shifter & 1 != 0 {
                if self.level <= 125 {
                    self.level += 2;
                }
            } else if self.level >= 2 {
                self.level -= 2;
            }
            self.shifter >>= 1;
        }
        self.bits -= 1;
        if self.bits != 0 {
            return false;
        }
        self.bits = 8;
        if self.flags & BUFFER_FULL == 0 {
            self.flags |= SILENT;
            return false;
        }
        self.shifter = self.buffer;
        self.flags &= !(BUFFER_FULL | SILENT);
        true
    }

    pub(crate) fn deliver(&mut self, byte: u8, revision: NesApuRevision) {
        if self.flags & REQUESTED == 0 {
            return;
        }
        self.flags &= !REQUESTED;
        if self.remaining == 0 {
            return;
        }
        self.buffer = byte;
        self.flags |= BUFFER_FULL;
        self.address = self.address.wrapping_add(1) | 0x8000;
        self.remaining -= 1;
        if self.remaining != 0 {
            return;
        }
        if self.control & 0x40 != 0 {
            self.restart();
            return;
        }
        if self.control & 0x80 != 0 {
            self.flags |= IRQ;
        }

        // DMA delivers on GET, before the output timer sees that GET edge.
        // In the two one-byte windows, the upcoming handoff exposes an extra
        // reader request. The earlier window stops it after the halt strobe.
        if self.length_latch == 0 && self.bits == 1 {
            if self.timer == 2 && revision == NesApuRevision::Rp2a03H {
                self.restart();
            } else if self.timer == 4 {
                self.shifter = byte;
                self.restart();
                self.flags |= IMPLICIT_STOP;
            }
        }
    }

    pub(crate) fn valid(self, revision: NesApuRevision) -> bool {
        let max_period = if revision.pal() {
            PAL_PERIODS[0]
        } else {
            NTSC_PERIODS[0]
        };
        self.control & 0x30 == 0
            && self.address >= 0x8000
            && self.remaining <= 4081
            && self.timer > 0
            && self.timer <= max_period
            && self.timer & 1 == 0
            && self.level <= 127
            && (1..=8).contains(&self.bits)
            && self.flags & !0x1f == 0
            && (self.control & 0x80 != 0 || !self.irq())
            && self.load_delay <= 4
            && self.disable_delay <= 3
            && (self.flags & REQUESTED == 0
                || (self.remaining != 0 && self.load_delay == 0 && self.flags & BUFFER_FULL == 0))
            && (self.flags & IMPLICIT_STOP == 0 || self.remaining == 1)
    }
}
