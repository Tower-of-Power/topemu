// SPDX-License-Identifier: MPL-2.0
//! `TxSROM`, TQROM, RAMBO-1 and Namco controllers. See the parent module
//! §§2.1–2.2, 3.4, 3.12 and 3.14 for register and PCB wiring.

use super::{Mirroring, Tier2Board, hv, one_screen, paired_chr_bank};

impl Tier2Board {
    pub(super) fn write_namco_tengen(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        match self.config.mapper {
            64 => self.write_rambo(addr, value),
            88 | 154 => self.write_namco108(addr, value),
            118 | 119 => {
                let fixed =
                    self.config.mapper == 118 || self.config.mirroring == Mirroring::FourScreen;
                self.state.mmc3.write_tier2(fixed, addr, value);
            }
            210 => self.write_namco175_340(addr, value),
            _ => {}
        }
    }

    fn write_rambo(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        let reg = addr & 0xe001;
        match reg {
            0x8000 => regs.select = value & 0xef,
            0x8001 => match regs.select & 15 {
                index @ 0..=5 => regs.chr[usize::from(index)] = value,
                index @ (6 | 7) => regs.prg[usize::from(index - 6)] = value,
                index @ (8 | 9) => regs.chr[usize::from(index - 2)] = value,
                15 => regs.prg[2] = value,
                _ => {}
            },
            0xa000 => self.set_mirroring(hv(value & 1 != 0)),
            _ => self.state.irq.write_rambo(reg, value),
        }
    }

    pub(super) fn rambo_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        let mapped = slot ^ usize::from((regs.select & 0x80) >> 5);
        if regs.select & 0x20 != 0 {
            usize::from(regs.chr[[0, 6, 1, 7, 2, 3, 4, 5][mapped]])
        } else if mapped < 4 {
            usize::from(regs.chr[mapped / 2] & 0xfe) | (mapped & 1)
        } else {
            paired_chr_bank(regs.chr, mapped)
        }
    }

    fn write_namco108(&mut self, addr: u16, value: u8) {
        if self.config.mapper == 154 {
            self.set_mirroring(one_screen(value & 0x40 != 0));
        }
        let regs = &mut self.state.regs;
        match addr & 0xe001 {
            0x8000 => regs.select = value & 7,
            0x8001 => match regs.select {
                index @ 0..=1 => regs.chr[usize::from(index)] = value & 0x3e,
                index @ 2..=5 => regs.chr[usize::from(index)] = value & 0x3f,
                index => regs.prg[usize::from(index - 6)] = value & 15,
            },
            _ => {}
        }
    }

    fn write_namco175_340(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xf800 {
            0x8000..=0xb800 => regs.chr[usize::from((addr >> 11) & 7)] = value,
            0xc000 if self.config.submapper == 1 => regs.ram_control = value & 1,
            reg @ (0xe000 | 0xe800 | 0xf000) => {
                regs.prg[usize::from((reg - 0xe000) >> 11)] = value & 0x3f;
                if reg == 0xe000 && self.config.submapper == 2 {
                    let mirroring = match value >> 6 {
                        0 => Mirroring::OneScreenLow,
                        1 => Mirroring::Vertical,
                        2 => Mirroring::OneScreenHigh,
                        _ => Mirroring::Horizontal,
                    };
                    self.set_mirroring(mirroring);
                }
            }
            _ => {}
        }
    }
}
