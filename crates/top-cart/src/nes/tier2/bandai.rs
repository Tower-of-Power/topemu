// SPDX-License-Identifier: MPL-2.0
//! Bandai FCG and LZ93D50, including EEPROM wiring. See the parent module §1.

use super::{Tier2Board, vh_screen};

impl Tier2Board {
    pub(super) fn write_bandai(&mut self, addr: u16, value: u8, m2_cycle: u64) {
        let submapper = self.config.submapper;
        let early = self.config.mapper == 16 && submapper == 4;
        let legacy = self.config.mapper == 16 && submapper == 0;
        if addr < 0x6000 || (addr < 0x8000 && !early && !legacy) || (addr >= 0x8000 && early) {
            return;
        }
        let regs = &mut self.state.regs;
        match addr & 15 {
            index @ 0..=7 if self.config.mapper == 157 => self.datach_clock(index, value, m2_cycle),
            index @ 0..=7 => {
                regs.chr[usize::from(index)] = value;
                if self.config.mapper == 153 {
                    regs.outer = u8::from(regs.chr.iter().any(|bank| bank & 1 != 0));
                }
            }
            8 => regs.prg[0] = value & 15,
            9 => self.set_mirroring(vh_screen(value)),
            10 => self.state.irq.bandai_control(value, early),
            register @ (11 | 12) => self.state.irq.bandai_byte(register == 12, value, early),
            13 if self.config.mapper == 153 => regs.ram_control = (value >> 5) & 1,
            13 if self.config.mapper == 157 => self.datach_control(value, m2_cycle),
            13 => {
                self.advance_eeprom(m2_cycle);
                if let Some((chip, mem)) = self.eeprom.zip(self.prg_ram.as_ref()) {
                    self.state.serial.lines(
                        chip,
                        value & 0x20 != 0,
                        value & 0xc0 != 0,
                        m2_cycle,
                        mem,
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn advance_eeprom(&mut self, m2_cycle: u64) {
        if let Some((chip, mem)) = self.eeprom.zip(self.prg_ram.as_mut()) {
            self.state.serial.advance(chip, m2_cycle, mem);
        }
    }
}
