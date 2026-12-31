// SPDX-License-Identifier: MPL-2.0
//! Tier-2 discrete latches and Action 53. See the parent module §§2.3–2.5,
//! 3.7, 3.9, 3.11, 3.13 and 3.15–3.20 for pin maps and references.

use super::{KIB, Mirroring, Tier2Board, hv, one_screen};

impl Tier2Board {
    pub(super) fn write_discrete(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        let regs = &mut self.state.regs;
        match mapper {
            28 => self.write_action53(addr, value),
            79 | 113 if addr & 0xe100 == 0x4100 => {
                regs.prg[0] = (value >> 3) & if mapper == 79 { 1 } else { 7 };
                regs.chr[0] = value & 7;
                if mapper == 113 {
                    regs.chr[0] |= (value >> 3) & 8;
                    self.set_mirroring(hv(value & 0x80 == 0));
                }
            }
            77 if addr >= 0x8000 => {
                regs.prg[0] = value & 15;
                regs.chr[0] = value >> 4;
            }
            148 if addr >= 0x8000 => {
                regs.prg[0] = (value >> 3) & 1;
                regs.chr[0] = value & 7;
            }
            13 if addr >= 0x8000 => regs.chr[1] = value & 3,
            89 if addr >= 0x8000 => {
                regs.prg[0] = (value >> 4) & 7;
                regs.chr[0] = ((value >> 4) & 8) | (value & 7);
                self.set_mirroring(one_screen(value & 8 != 0));
            }
            97 if (0x8000..0xc000).contains(&addr) => {
                regs.prg[0] = value & 15;
                self.set_mirroring(hv(value & 0x80 == 0));
            }
            96 if addr >= 0x8000 => regs.latch_oeka(value),
            188 if addr >= 0x8000 => regs.latch_karaoke(value),
            185 if addr >= 0x8000 => regs.chr[0] = value & 3,
            87 | 140 | 184 if (0x6000..0x8000).contains(&addr) => match mapper {
                87 => regs.chr[0] = ((value & 1) << 1) | ((value & 2) >> 1),
                140 => {
                    regs.prg[0] = (value >> 4) & 3;
                    regs.chr[0] = value & 15;
                }
                _ => {
                    regs.chr[0] = value & 7;
                    regs.chr[1] = ((value >> 4) & 3) | 4;
                }
            },
            70 | 152 if addr >= 0x8000 => {
                regs.prg[0] = (value >> 4) & 7;
                regs.chr[0] = value & 15;
                if mapper == 152 {
                    self.set_mirroring(one_screen(value & 0x80 != 0));
                }
            }
            78 if addr >= 0x8000 => {
                regs.prg[0] = value & 7;
                regs.chr[0] = value >> 4;
                let bit = value & 8 != 0;
                let mirroring = if self.config.submapper == 3 {
                    hv(!bit)
                } else {
                    one_screen(bit)
                };
                self.set_mirroring(mirroring);
            }
            93 if addr >= 0x8000 => {
                regs.prg[0] = (value >> 4) & 7;
                regs.ram_control = value & 1;
            }
            94 if addr >= 0x8000 => regs.prg[0] = (value >> 2) & 7,
            180 if addr >= 0x8000 => {
                // Retail UNROMA decodes three bits. Allow the full latch
                // byte on oversize images, then wrap to the populated ROM.
                regs.prg[0] = if self.prg.len() <= 128 * KIB {
                    value & 7
                } else {
                    value
                };
            }
            232 if (0x8000..0xc000).contains(&addr) => {
                let outer = (value >> 3) & 3;
                regs.outer = if self.config.submapper == 1 {
                    (outer >> 1) | ((outer & 1) << 1)
                } else {
                    outer
                };
            }
            232 if addr >= 0xc000 => regs.prg[0] = value & 3,
            _ => {}
        }
    }

    fn write_action53(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        if (0x5000..0x6000).contains(&addr) {
            regs.select = ((value >> 6) & 2) | (value & 1);
        } else if addr >= 0x8000 {
            if regs.select != 0 {
                regs.ram_control = 0;
            }
            match regs.select {
                0 => regs.chr[0] = value & 3,
                1 => regs.prg[0] = value & 15,
                2 => regs.mode = value & 0x3f,
                _ => regs.outer = value,
            }
            let mirroring = match regs.mode & 3 {
                0 | 1 if regs.select < 2 => one_screen(value & 0x10 != 0),
                0 | 1 if regs.select == 2 => one_screen(value & 1 != 0),
                0 | 1 => return,
                2 => Mirroring::Vertical,
                _ => Mirroring::Horizontal,
            };
            self.set_mirroring(mirroring);
        }
    }

    fn action53_bank(&self, upper: bool) -> usize {
        let regs = &self.state.regs;
        if regs.ram_control != 0 {
            return self.prg.len() / (16 * KIB) - 2 + usize::from(upper);
        }
        let outer = usize::from(regs.outer) << 1;
        let mode = (regs.mode >> 2) & 3;
        let mask = (2 << ((regs.mode >> 4) & 3)) - 1;
        let inner = usize::from(regs.prg[0]);
        if mode < 2 {
            (outer & !mask) | (((inner << 1) | usize::from(upper)) & mask)
        } else if upper == (mode & 1 != 0) {
            outer | usize::from(upper)
        } else {
            (outer & !mask) | (inner & mask)
        }
    }

    pub(super) fn prg_offset(&self, addr: u16) -> Option<usize> {
        let regs = &self.state.regs;
        let upper = addr >= 0xc000;
        let bank = usize::from(regs.prg[0]);
        let len = self.prg.len();
        let prg16 = 16 * KIB;
        let (bank, bytes) = match self.config.mapper {
            16 | 70 | 78 | 93 | 94 | 152 | 157 | 159 | 168 => {
                (if upper { len / prg16 - 1 } else { bank }, prg16)
            }
            153 => (
                usize::from(regs.outer) * 16 + if upper { 15 } else { bank },
                prg16,
            ),
            28 => (self.action53_bank(upper), prg16),
            68 => (self.sunsoft_prg_bank(upper)?, prg16),
            104 => (regs.pegasus_bank(upper)?, prg16),
            105 => (self.event_prg_bank(upper), prg16),
            257 => return Some(regs.pec_prg_offset(addr)),
            514 => (bank & 63, 32 * KIB),
            67 => (if upper { len / prg16 - 1 } else { bank }, prg16),
            73 => (if upper { len / prg16 - 1 } else { bank }, prg16),
            180 => (if upper { bank } else { 0 }, prg16),
            167 => (self.mapper167_prg_bank(upper), prg16),
            188 => (self.karaoke_bank(upper)?, prg16),
            515 => return self.noraebang_prg_offset(addr),
            519 => (self.mapper519_prg_bank(upper), prg16),
            232 => (
                usize::from(regs.outer) * 4 + if upper { 3 } else { bank },
                prg16,
            ),
            234 => (self.maxi15_prg_bank(), 32 * KIB),
            79 | 87 | 113 | 140 | 148 | 184 => (bank, 32 * KIB),
            77 | 96 => (bank, 32 * KIB),
            72 => (if upper { len / prg16 - 1 } else { bank }, prg16),
            86 => (bank, 32 * KIB),
            137..=139 | 141 | 150 | 243 => (usize::from(regs.chr[5]), 32 * KIB),
            92 => (if upper { bank } else { 0 }, prg16),
            36 | 132 | 136 | 147 => (bank, 32 * KIB),
            172 | 173 => (0, 32 * KIB),
            38 | 41 | 107 | 133 | 143 | 144 | 145 | 149 => (bank, 32 * KIB),
            81 => (if upper { len / prg16 - 1 } else { bank }, prg16),
            190 => (if upper { 0 } else { bank }, prg16),
            228 | 246 => return self.unlicensed_prg_offset(addr),
            83 | 264 => return Some(self.yoko_prg_offset(addr)),
            90 | 209 | 211 => return Some(self.jy_prg_offset(addr)),
            13 => (0, 32 * KIB),
            89 => (if upper { len / prg16 - 1 } else { bank }, prg16),
            97 => (if upper { bank } else { len / prg16 - 1 }, prg16),
            185 => (0, 32 * KIB),
            162 | 163 | 178 | 551 => return Some(self.waixing_prg_offset(addr)),
            164 | 558 => return Some(self.microwire_prg_offset(addr)),
            208 => (self.prg_bank_208(), 32 * KIB),
            177 | 240 | 241 => (bank, 32 * KIB),
            27 | 355 | 497 | 533 => (0, 32 * KIB),
            244 | 560 => (bank, 32 * KIB),
            285 => (regs.bank_285(self.config.submapper, upper), prg16),
            328 => (0, prg16),
            481 => (if upper { bank | 7 } else { bank }, prg16),
            // The 128 KiB chip wraps independently of the 16 KiB vector ROM.
            521 => (if upper { 8 } else { bank & 7 }, prg16),
            553 if !upper => return None,
            553 => (0, prg16),
            216 => (bank, 32 * KIB),
            227 | 242 => return Some(self.address_latch_prg_offset(addr)),
            176 | 523 => return Some(self.prg_offset_8025(addr)),
            542 if addr < 0x8000 => (15, 8 * KIB),
            91 | 156 | 518 => return Some(self.small_asic_prg_offset(addr)),
            _ => (self.prg_8k_bank(usize::from((addr >> 13) & 3)), 8 * KIB),
        };
        Some((bank * bytes + (usize::from(addr) & (bytes - 1))) % len)
    }

    fn prg_8k_bank(&self, slot: usize) -> usize {
        let count = self.prg.len() / (8 * KIB);
        let regs = &self.state.regs;
        match self.config.mapper {
            547 => regs.qta_prg_bank(slot),
            555 => self.event2_prg_bank(slot),
            4 | 249 => self.t9552_prg_bank(slot),
            513 => self.prg_bank_513(slot),
            14 | 116 => self.state.huang_prg(slot, count),
            118 | 119 | 292 => self.state.mmc3.prg_bank(slot, count),
            165 => self.state.mmc3.prg_bank(slot, count),
            37 => self.multicart37_prg_bank(slot),
            47 => self.multicart47_prg_bank(slot),
            516 => usize::from(regs.outer & 3) * 16 + self.state.mmc3.prg_bank(slot, 16),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.mmc3_clone_prg_bank(slot, count),
            mapper if super::mmc3_variants::handles(mapper) => self.variant_prg_bank(slot, count),
            121 | 195 | 199 => self.mmc3_board_prg_bank(slot, count),
            12 | 187 | 191 | 194 | 245 => self.mmc3_wiring_prg_bank(slot, count),
            224 | 268 => self.aa6023_prg_bank(slot),
            126 | 422 | 534 => self.ing022_prg_bank(slot, count),
            32 if regs.mode != 0 && slot == 2 => usize::from(regs.prg[0]),
            32 if regs.mode != 0 && slot == 0 => count - 2,
            32 | 33 | 48 | 88 | 154 if slot == 2 => count - 2,
            76 if slot == 2 => count - 2,
            193 if slot != 0 => count - 4 + slot,
            95 if slot == 2 => count - 2,
            112 if slot == 2 => count - 2,
            252 | 253 if slot == 2 => count - 2,
            298 | 542 if slot == 0 && regs.swaps_prg() => count - 2,
            298 | 542 if slot == 2 && regs.swaps_prg() => usize::from(regs.prg[0]),
            298 | 542 if slot == 2 => count - 2,
            _ if slot == 3 => count - 1,
            64 | 158 if regs.select & 0x40 != 0 => usize::from(regs.prg[(slot + 2) % 3]),
            _ => usize::from(regs.prg[slot]),
        }
    }
}
