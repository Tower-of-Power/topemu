// SPDX-License-Identifier: MPL-2.0
//! Unlicensed MMC3 boards with extra address lines and bank registers
//!
//! ## Used in
//!
//! Six submapper-zero boards from the standard-console census in #2131.
//! Populations in KiB are header evidence \[8]. The two pairs for 263
//! are alternatives. A dash means no chip. A star marks battery backing.
//!
//! ```text
//!   ID  Board                    PRG ROM  CHR ROM/RAM  CPU RAM  Nametables
//!  123  Kasheng H2288            128/256      256 / -        -  MMC3
//!  198  Xiangfeng Cartoon            640        - / 8     4+8*  MMC3
//!  219  Kasheng A9461            128/512  128/512 / -        -  MMC3
//!  262  Sachen SHERO                 512      512 / 8        -  four pages
//!  263  Rex Soft KOF97           128/256  256/128 / -        -  MMC3
//!  512  Sachen                       256      128 / 8       8*  MMC3 or four more
//! ```
//!
//! ## Overview
//!
//! The existing MMC3 handles M2 writes, CHR inversion, PRG slot exchange
//! and scanline IRQs \[1]. A rising PPU A12 after three low M2 edges
//! reloads a cleared counter or decrements a running one. Use the standard
//! revision (enabled zero result asserts IRQ) for all six. No audio or
//! write conflicts. Clone revisions and power-up assumptions are U-3909.
//!
//! ## Register map
//!
//! ```text
//! All   CPU write, mask E001 except where specified below
//!       $8000 CP...RRR  CHR/PRG inversion and bank index
//!       $8001 BBBBBBBB  R0/1 paired CHR, R2-5 single CHR, R6/7 PRG
//!       $A000 .......H  vertical/horizontal (ignored on 262)
//!       $A001 EW......  standard RAM control pins, unused on these boards
//!       $C000 LLLLLLLL  latch       $C001 clear and request reload
//!       $E000 disable and ack       $E001 enable
//! 123   $5800 .E31.2P0  mask F800, PRG override E, bank bits 3210, pair P
//! 198   $5000-$5FFF RW  volatile RAM   $6000-$7FFF RW  battery RAM
//! 219   $5002 .......L  mask 5003 below ROM, outer bank bit 0
//!       $5003 ..H.....  mask 5003 below ROM, outer bank bit 1
//!       $8002 CPMRRRRR  mask E003, M selects extended decode
//!       $8000 ..IIIIII  extended index    $8001 extended data
//! 262   $4100 .M..abcd  mask C100, CHR-RAM M, four CHR-ROM A18 bits
//!       $4100 J.......  read jumper on D7 only
//! 263   $8000-$FFFF     mask F000, A12 replaces A0, permuted data
//! 512   $4100 ......MV  mask C100, CHR-RAM M, cartridge VRAM V
//!       $6000-$7FFF RW  battery RAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! Each board description is single-source. The base circuit follows
//! \[1]. The choices beyond that evidence are listed in U-3909.
//!
//! 1. H2288 \[2] routes indices 0–7 to 0,3,1,5,6,7,2,4 as on 114.0,
//!    preserving both inversion bits. The override repeats one 16 KiB
//!    bank or substitutes CPU A14 for its low bit. It affects both
//!    fixed windows. MMC3 writes continue underneath.
//! 2. Xiangfeng \[3] adds a seventh bit to R6 and R7. Bit 6 selects
//!    the 128 KiB chip instead of the 512 KiB chip. Fixed banks are
//!    $4E and $4F, including across PRG inversion. Keep the two RAMs
//!    always accessible and patterns unbanked as on the reissue \[9]
//!    (inference). Only the upper 8 KiB are saved to battery.
//! 3. A9461 \[4] shares one 128 KiB outer bank between PRG and CHR,
//!    initially 3. In MMC3 mode even fixed banks stay inside it.
//!    In extended mode indices $26 down to $23 select successive
//!    8 KiB CPU windows. D2 through D5 supply bank bits 3 down to 0.
//!    Even indices $08–$1E latch D2:0 for CHR bits 6:4. Odd indices
//!    select a 1 KiB slot and OR the latch with D7:1. For $09–$0F,
//!    I2:1 selects slots 0–3 and I1 also sets bank bit 0. For $11–$1F,
//!    I3:2 selects slots 4–7. Only $8002 changes mode. Both index
//!    ports select a register. Inversion applies in MMC3 mode only.
//! 4. SHERO \[5] uses four fixed nametables. In increasing order of
//!    PPU address, each 2 KiB region takes CHR A18 from D3, D2, D0,
//!    D1. These lines stay with the region across MMC3 inversion.
//!    The jumper reads low. Other data lines float.
//! 5. KOF97 \[6] samples CPU D7,D6,D2,D4,D3,D0,D5,D1 as MMC3 D7–0.
//!    The permutation affects every register, including the IRQ latch.
//! 6. Sachen 512 \[7] switches all four nametables to separate cartridge
//!    VRAM only in mode 1. Modes 2 and 3 select CHR-RAM and console
//!    CIRAM. The MMC3 mirror latch remains writable in all modes.
//!    Work RAM stays enabled. On both Sachen boards the pattern RAM
//!    uses the low three MMC3 bank outputs (inference).
//! 7. The two Sachen boards decode $4100 whenever A15:A14 = 01
//!    and A8 is high. On 512 a write in the RAM window can therefore
//!    reach both chips (probable mask in \[5]\[7], U-3909).
//! 8. The existing tier-2 state holds all latches. `outer` stores the
//!    extra bank or mode bits. On 198 it holds R6/R7 bit 6. On 219
//!    `select` holds the extended flag and index, `mode` the CHR latch,
//!    `prg` and `ram_control` the four extended PRG banks, and `chr`
//!    the eight extended CHR banks. Console reset clears the IRQ unit
//!    and retains the latches. Extra volatile blocks use existing
//!    cartridge memory keys 3 (198) and 4 (512).
//!
//! ## Known unknowns
//!
//! U-3909 covers reset levels, RAM wiring, A9461 transitions, Sachen
//! decode masks and jumper, and clone IRQ revisions.
//!
//! ## References
//!
//! [NESdev Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[1] MMC3, rev 24445, `mapper__mmc3.html:148-233,282-351`.
//!
//! \[2] iNES 123, rev 4940, `mapper__ines-mapper-123.html:24-59`.
//!
//! \[3] iNES 198, rev 23191, `mapper__ines-mapper-198.html:24-25`.
//!
//! \[4] iNES 219, rev 21696, `mapper__ines-mapper-219.html:24-153`.
//!
//! \[5] NES 2.0 262, rev 7640, `mapper__nes-2-0-mapper-262.html:24-51`.
//!
//! \[6] NES 2.0 263, rev 7642, `mapper__nes-2-0-mapper-263.html:24-52`.
//!
//! \[7] NES 2.0 512, rev 8073, `mapper__nes-2-0-mapper-512.html:24-42`.
//!
//! \[8] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:21229-21236,
//! 21422-21429,21800-21807,22232-22240,22409-22416,22457-22464,22571-22580,
//! 27975-27984,78620-78627`. The last entry is a multicart outside the census.
//!
//! \[9] iNES 199, rev 23199, `mapper__ines-mapper-199.html:24-29`.
//! Shared counter and bank rules in `crates/top-cart/src/nes/mmc3.rs:2-31`.

use super::{KIB, Mirroring, Registers, Tier2Board, Tier2State, mmc3_clones};

const EXTENDED: u8 = 0x80;

pub(super) const fn handles(mapper: u16) -> bool {
    matches!(mapper, 123 | 198 | 219 | 262 | 263 | 512)
}

impl Registers {
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(super) const fn cold_variant(mirroring: Mirroring, mapper: u16) -> Self {
        let mut regs = Self::cold(Mirroring::Horizontal);
        if mapper == 262 {
            regs.mirroring = mirroring as u8;
        } else if mapper == 219 {
            regs.outer = 3;
            regs.prg[2] = 14;
            regs.ram_control = 15;
        }
        regs
    }

    fn write_a9461_data(&mut self, data: u8) {
        let index = self.select & 0x3f;
        match index {
            0x23..=0x26 => {
                let bank = (data.reverse_bits() >> 2) & 15;
                if index == 0x23 {
                    self.ram_control = bank;
                } else {
                    self.prg[usize::from(0x26 - index)] = bank;
                }
            }
            8..=31 if index & 1 == 0 => self.mode = data & 7,
            9..=31 => {
                let bank = (self.mode << 4) | (data >> 1);
                if index < 16 {
                    let slot = (index >> 1) & 3;
                    self.chr[usize::from(slot)] = bank | (slot & 1);
                } else {
                    self.chr[usize::from(index >> 2)] = bank;
                }
            }
            _ => {}
        }
    }
}

impl Tier2State {
    pub(super) fn valid_mmc3_variant(&self) -> bool {
        let mut rest = self.regs;
        rest.outer = 0;
        let mask = match self.mapper {
            123 => 0x77,
            219 => {
                if (rest.select != 0 && rest.select & 0xc0 != EXTENDED)
                    || rest.mode > 7
                    || rest.ram_control > 15
                    || rest.prg.iter().any(|&v| v > 15)
                    || rest.chr.iter().any(|&v| v > 127)
                {
                    return false;
                }
                rest.select = 0;
                rest.mode = 0;
                rest.ram_control = 0;
                rest.prg = [0; 3];
                rest.chr = [0; 8];
                3
            }
            198 | 512 => 3,
            262 => 0x4f,
            _ => 0,
        };
        let four = self.mapper == 262;
        let mirror = if four {
            Mirroring::FourScreen
        } else {
            Mirroring::Horizontal
        };
        rest == Registers::cold(mirror)
            && self.regs.outer & !mask == 0
            && self.mmc3.valid_tier2()
            && (self.mmc3.mirroring == Mirroring::FourScreen as u8) == four
    }
}

/// The Rex Soft data inputs in order from the least significant output.
fn kof97_data(value: u8) -> u8 {
    let mut result = 0;
    for (out, input) in [1, 5, 0, 3, 4, 2, 6, 7].into_iter().enumerate() {
        result |= ((value >> input) & 1) << out;
    }
    result
}

impl Tier2Board {
    pub(super) fn write_mmc3_variant(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        if addr < 0x8000 {
            let outer = &mut self.state.regs.outer;
            match mapper {
                123 if addr & 0xf800 == 0x5800 => *outer = value & 0x77,
                219 if addr & 0x5003 == 0x5002 => *outer = (*outer & 2) | (value & 1),
                219 if addr & 0x5003 == 0x5003 => *outer = (*outer & 1) | ((value >> 4) & 2),
                262 if addr & 0xc100 == 0x4100 => *outer = value & 0x4f,
                512 if addr & 0xc100 == 0x4100 => *outer = value & 3,
                _ => {}
            }
            return;
        }
        let (port, data) = match mapper {
            123 if addr & 0xe001 == 0x8000 => {
                let index = mmc3_clones::SCRAMBLED_INDEX[0][usize::from(value & 7)];
                (addr, (value & 0xc0) | index)
            }
            198 => return self.write_mmc3_board(addr, value),
            219 if addr < 0xa000 => return self.write_a9461_indexed(addr, value),
            263 => ((addr & 0xe000) | ((addr >> 12) & 1), kof97_data(value)),
            _ => (addr, value),
        };
        self.state.mmc3.write_tier2(mapper == 262, port, data);
    }

    fn write_a9461_indexed(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        if addr & 3 == 2 {
            regs.select = if value & 0x20 == 0 { 0 } else { EXTENDED };
        }
        if regs.select == 0 {
            self.state.mmc3.write_tier2(false, addr, value);
        } else if addr & 1 == 0 {
            regs.select = EXTENDED | (value & 0x3f);
        } else {
            regs.write_a9461_data(value);
        }
    }

    pub(super) fn variant_prg_bank(&self, slot: usize, count: usize) -> usize {
        let regs = &self.state.regs;
        let outer = usize::from(regs.outer);
        match self.config.mapper {
            123 if outer & 0x40 != 0 => {
                let low = if outer & 2 == 0 { outer & 1 } else { slot >> 1 };
                let bank = ((outer >> 2) & 8) | ((outer >> 3) & 2) | (outer & 4) | low;
                bank * 2 + (slot & 1)
            }
            198 => {
                let bank = self.mmc3_board_prg_bank(slot, count);
                if bank < 64 { bank } else { 64 + (bank & 15) }
            }
            219 => {
                let bank = if regs.select == 0 {
                    self.state.mmc3.prg_bank(slot, 16)
                } else if slot == 3 {
                    usize::from(regs.ram_control)
                } else {
                    usize::from(regs.prg[slot])
                };
                outer * 16 + bank
            }
            _ => self.state.mmc3.prg_bank(slot, count),
        }
    }

    pub(super) const fn variant_prg_fixed(&self) -> [bool; 4] {
        let regs = &self.state.regs;
        if (self.config.mapper == 123 && regs.outer & 0x40 != 0)
            || (self.config.mapper == 219 && regs.select != 0)
        {
            return [false; 4];
        }
        let swap = self.state.mmc3.select & 0x40 != 0;
        [swap, false, !swap, true]
    }

    pub(super) fn variant_chr_location(&self, slot: usize) -> (bool, usize) {
        let regs = &self.state.regs;
        let inner = usize::from(self.state.mmc3.chr_bank(slot));
        let bank = match self.config.mapper {
            198 => return (true, slot * KIB),
            219 => {
                let page = if regs.select == 0 {
                    inner & 127
                } else {
                    usize::from(regs.chr[slot])
                };
                usize::from(regs.outer) * 128 + page
            }
            262 if regs.outer & 0x40 != 0 => return (true, (inner & 7) * KIB),
            262 => {
                let line = [3, 2, 0, 1][slot / 2];
                inner + usize::from((regs.outer >> line) & 1) * 256
            }
            512 if regs.outer & 2 != 0 => return (true, (inner & 7) * KIB),
            _ => inner,
        };
        (false, bank * KIB % self.chr.len())
    }
}
