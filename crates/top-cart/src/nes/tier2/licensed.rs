// SPDX-License-Identifier: MPL-2.0
//! Jaleco, Irem, Taito, Sunsoft and Konami bank controllers. See the parent
//! module §§3.1–3.6, 3.8 and 3.10 for hardware details and references.

use super::{KIB, Tier2Board, hv, vh_screen};

pub(super) const LICENSING_TICKS: u32 = 107_520;

impl Tier2Board {
    pub(super) fn write_licensed(&mut self, addr: u16, value: u8) {
        match self.config.mapper {
            18 => self.write_ss88006(addr, value),
            32 => self.write_g101(addr, value),
            33 | 48 => self.write_tc0190(addr, value),
            65 => self.write_h3001(addr, value),
            68 => self.write_sunsoft4(addr, value),
            75 => self.write_vrc1(addr, value),
            80 | 207 => self.write_x1005(addr, value),
            _ => {}
        }
    }

    fn write_ss88006(&mut self, addr: u16, value: u8) {
        let reg = addr & 0xf003;
        let value = value & 15;
        let regs = &mut self.state.regs;
        match reg {
            0x8000..=0x8003 | 0x9000..=0x9001 => {
                let index = usize::from(((reg >> 11) & 2) | ((reg >> 1) & 1));
                write_nibble(&mut regs.prg[index], reg, value);
            }
            0xa000..=0xa003 | 0xb000..=0xb003 | 0xc000..=0xc003 | 0xd000..=0xd003 => {
                let index = usize::from(((reg - 0xa000) >> 11) | ((reg >> 1) & 1));
                write_nibble(&mut regs.chr[index], reg, value);
            }
            0xf002 => self.set_mirroring(vh_screen(value ^ u8::from(value & 2 == 0))),
            _ => self.state.irq.write_jaleco(reg, value),
        }
    }

    fn write_g101(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xf000 {
            0x8000 => regs.prg[0] = value & 31,
            0xa000 => regs.prg[1] = value & 31,
            0x9000 if self.config.submapper == 0 => {
                regs.mode = value & 2;
                self.set_mirroring(hv(value & 1 != 0));
            }
            0xb000 => regs.chr[usize::from(addr & 7)] = value,
            _ => {}
        }
    }

    fn write_tc0190(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        let irq = self.config.mapper == 48;
        let reg = addr & if irq { 0xe003 } else { 0xa003 };
        let regs = &mut self.state.regs;
        match reg {
            0x8000 | 0x8001 => {
                regs.prg[usize::from(reg & 1)] = value & 0x3f;
                if !irq && reg == 0x8000 {
                    self.set_mirroring(hv(value & 0x40 != 0));
                }
            }
            0x8002 | 0x8003 => regs.chr[usize::from(reg & 1)] = value,
            0xa000..=0xa003 => regs.chr[2 + usize::from(reg & 3)] = value,
            0xe000 => self.set_mirroring(hv(value & 0x40 != 0)),
            _ => self
                .state
                .irq
                .write_tc0690(reg, value, self.config.submapper),
        }
    }

    fn write_h3001(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr {
            0x8000 => regs.prg[0] = value,
            0xa000 => regs.prg[1] = value,
            0xc000 => regs.prg[2] = value,
            0xb000..=0xb007 => regs.chr[usize::from(addr & 7)] = value,
            0x9001 => self.set_mirroring(hv(value & 0x80 != 0)),
            _ => self.state.irq.write_irem(addr, value),
        }
    }

    fn write_sunsoft4(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xf000 {
            0x6000 | 0x7000 if self.config.submapper == 1 => regs.rom_timer = LICENSING_TICKS,
            0x8000 | 0x9000 | 0xa000 | 0xb000 => regs.chr[usize::from((addr >> 12) & 3)] = value,
            0xc000 | 0xd000 => regs.nametables[usize::from((addr >> 12) & 1)] = value & 0x7f,
            0xe000 => {
                regs.mode = (value >> 4) & 1;
                self.set_mirroring(vh_screen(value));
            }
            0xf000 => {
                regs.prg[0] = value & 7;
                regs.outer = u8::from(
                    self.config.submapper == 1 && self.prg.len() > 128 * KIB && value & 8 == 0,
                );
                regs.ram_control = (value >> 4) & 1;
            }
            _ => {}
        }
    }

    pub(super) fn sunsoft_prg_bank(&self, upper: bool) -> Option<usize> {
        let regs = &self.state.regs;
        let pages = self.prg.len() / (16 * KIB);
        let bank = usize::from(regs.prg[0]);
        if upper {
            Some(pages.min(8) - 1)
        } else if regs.outer == 0 {
            Some(bank % pages.min(8))
        } else {
            (regs.rom_timer != 0).then(|| 8 + bank % (pages - 8))
        }
    }

    fn write_vrc1(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xf000 {
            0x8000 => regs.prg[0] = value,
            0xa000 => regs.prg[1] = value,
            0xc000 => regs.prg[2] = value,
            0x9000 => {
                regs.chr[0] = (regs.chr[0] & 15) | ((value & 2) << 3);
                regs.chr[1] = (regs.chr[1] & 15) | ((value & 4) << 2);
                self.set_mirroring(hv(value & 1 != 0));
            }
            0xe000 | 0xf000 => {
                let index = usize::from((addr >> 12) & 1);
                regs.chr[index] = (regs.chr[index] & 16) | (value & 15);
            }
            _ => {}
        }
    }

    fn write_x1005(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        let variant = self.config.mapper == 207;
        match addr {
            0x7ef0 | 0x7ef1 => {
                let index = usize::from(addr & 1);
                regs.chr[index] = value & 0xfe;
                if variant {
                    regs.nametables[index] = value >> 7;
                }
            }
            0x7ef2..=0x7ef5 => regs.chr[usize::from(addr & 7)] = value,
            0x7ef6 | 0x7ef7 if !variant => self.set_mirroring(hv(value & 1 == 0)),
            0x7ef8 | 0x7ef9 => regs.ram_control = value,
            0x7efa..=0x7eff => regs.prg[usize::from((addr - 0x7efa) >> 1)] = value & 0x3f,
            _ => {}
        }
    }

    pub(super) fn tc_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        if slot < 4 {
            usize::from(regs.chr[slot / 2]) * 2 + slot % 2
        } else {
            usize::from(regs.chr[slot - 2])
        }
    }
}

fn write_nibble(target: &mut u8, reg: u16, value: u8) {
    let shift = (reg & 1) * 4;
    *target = (*target & !(15 << shift)) | (value << shift);
}
