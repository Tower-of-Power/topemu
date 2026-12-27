// SPDX-License-Identifier: MPL-2.0
//! Internal memory decode, serial flags and request arbitration.

use crate::{Lines, MASK, OV, OV_ENABLE, Width};

const MODE: u16 = 1;
const ENABLE: u16 = 2;
const LEVEL1: u16 = 4;
const LEVEL3: u16 = 8;
const LEVEL4: u16 = 16;
const FLAGS: u16 = 0x1ee0 / 2;
const MID: u16 = 0x1fda / 2;

/// Priority order from TI table 2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interrupt {
    Reset,
    Mid,
    Nmi,
    Int1,
    Overflow,
    Decrementer,
    Int4,
}

impl Interrupt {
    pub(crate) fn vector(self) -> u16 {
        match self {
            Self::Reset => 0,
            Self::Nmi => 0xfffc,
            Self::Int1 => 4,
            Self::Mid | Self::Overflow => 8,
            Self::Decrementer => 12,
            Self::Int4 => 16,
        }
    }

    pub(crate) fn mask(self) -> u16 {
        match self {
            Self::Reset | Self::Nmi | Self::Int1 => 0,
            Self::Mid | Self::Overflow => 1,
            Self::Decrementer => 2,
            Self::Int4 => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Peripherals {
    ram: [u8; 256],
    pub flags: u16,
    pub mid: bool,
    pub count: u16,
    reload: u16,
    divider: u8,
    int4: bool,
    nmi_serviced: bool,
}

top_state::pod_struct!(Peripherals {
    1 => ram: [u8; 256], 2 => flags: u16, 3 => mid: bool, 4 => count: u16,
    5 => reload: u16, 6 => divider: u8 => 0..4, 7 => int4: bool, 8 => nmi_serviced: bool,
});

impl Peripherals {
    pub fn valid(&self) -> bool {
        self.divider < 4 && self.count <= self.reload && (self.count == 0) == (self.reload == 0)
    }

    pub fn new() -> Self {
        Self {
            ram: [0; 256],
            flags: 0,
            mid: false,
            count: 0,
            reload: 0,
            divider: 0,
            int4: false,
            nmi_serviced: false,
        }
    }

    pub fn reset(&mut self, lines: Lines) {
        self.flags &= !(MODE | ENABLE | LEVEL1 | LEVEL3 | LEVEL4);
        self.mid = false;
        self.divider = 0;
        self.int4 = lines.int4;
        self.nmi_serviced = false;
    }

    pub fn internal(address: u16) -> bool {
        matches!(address, 0xf000..=0xf0fb | 0xfffa..=0xffff)
    }

    pub fn load(&self, address: u16, width: Width) -> Option<u16> {
        if !Self::internal(address) {
            return None;
        }
        let index = usize::from(address & 0xfe);
        let pair = if address & !1 == 0xfffa {
            self.count.to_be_bytes()
        } else {
            [self.ram[index], self.ram[index + 1]]
        };
        Some(match width {
            Width::Word => u16::from_be_bytes(pair),
            Width::Byte => u16::from(pair[usize::from(address & 1)]),
        })
    }

    pub fn store(&mut self, address: u16, width: Width, data: u16) {
        let low = data.to_le_bytes()[0];
        if address & !1 == 0xfffa {
            self.reload = match width {
                Width::Word => data,
                Width::Byte => u16::from_be_bytes([low; 2]),
            };
            self.count = self.reload;
            self.divider = 0;
        } else {
            let index = usize::from(address & 0xff);
            match width {
                Width::Word => self.ram[index..=index + 1].copy_from_slice(&data.to_be_bytes()),
                Width::Byte => self.ram[index] = low,
            }
        }
    }

    pub fn internal_bit(bit: u16) -> bool {
        bit == MID || (FLAGS..FLAGS + 16).contains(&bit)
    }

    pub fn cru(&mut self, bit: u16, output: Option<bool>) -> bool {
        if bit == MID {
            if let Some(value) = output {
                self.mid = value;
            }
            return self.mid;
        }
        let mask = 1 << (bit - FLAGS);
        if let Some(value) = output.filter(|_| mask & (LEVEL1 | LEVEL3 | LEVEL4) == 0) {
            if value {
                self.flags |= mask;
            } else {
                self.flags &= !mask;
            }
        }
        self.flags & mask != 0
    }

    /// Run even while the CPU is idle, held or waiting on READY.
    pub fn sample(&mut self, lines: Lines) {
        if !lines.nmi {
            self.nmi_serviced = false;
        }
        if lines.int1 {
            self.flags |= LEVEL1;
        }
        let event = lines.int4 && !self.int4;
        self.int4 = lines.int4;
        let counter = self.flags & MODE != 0;
        if !counter && lines.int4 {
            self.flags |= LEVEL4;
        }
        if self.flags & ENABLE == 0 || self.reload == 0 {
            return;
        }
        let tick = if counter {
            event
        } else {
            self.divider = (self.divider + 1) & 3;
            self.divider == 0
        };
        if tick {
            self.count -= 1;
            if self.count == 0 {
                self.flags |= LEVEL3;
                self.count = self.reload;
            }
        }
    }

    pub fn nmi_requested(&self, asserted: bool) -> bool {
        asserted && !self.nmi_serviced
    }

    pub fn pending(&self, st: u16, nmi: bool, overflow: bool) -> Option<Interrupt> {
        let mask = st & MASK;
        if self.nmi_requested(nmi) {
            Some(Interrupt::Nmi)
        } else if mask >= 1 && self.flags & LEVEL1 != 0 {
            Some(Interrupt::Int1)
        } else if mask >= 2 && overflow && st & (OV_ENABLE | OV) == (OV_ENABLE | OV) {
            Some(Interrupt::Overflow)
        } else if mask >= 3 && self.flags & LEVEL3 != 0 {
            Some(Interrupt::Decrementer)
        } else if mask >= 4 && self.flags & (LEVEL4 | MODE) == LEVEL4 {
            Some(Interrupt::Int4)
        } else {
            None
        }
    }

    pub fn accept(&mut self, interrupt: Interrupt) {
        match interrupt {
            Interrupt::Mid => self.mid = true,
            Interrupt::Nmi => self.nmi_serviced = true,
            Interrupt::Int1 => self.flags &= !LEVEL1,
            Interrupt::Decrementer => self.flags &= !LEVEL3,
            Interrupt::Int4 => self.flags &= !LEVEL4,
            Interrupt::Reset | Interrupt::Overflow => {}
        }
    }
}
