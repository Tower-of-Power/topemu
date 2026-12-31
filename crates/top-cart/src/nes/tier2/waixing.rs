// SPDX-License-Identifier: MPL-2.0
//! Banking chips of Chinese role-playing cartridges: iNES mappers `162`
//! (Waixing `FS304`), `163` (Nanjing `FC-001`) and `178` (Waixing `FS305`,
//! Nanjing `NJ0430`), and NES 2.0 mapper `551` (Jncota).
//!
//! # Overview
//!
//! All four decode their registers between `$4800` and `$53FF`, below the work
//! RAM, and none has an IRQ or a bus conflict. Mappers `162` and `163` add an
//! automatic switch of the pattern table that follows the nametable half being
//! drawn, so that a full screen of text can use 512 tiles.
//!
//! ```text
//! Mapper  PRG-ROM               CHR                    Mirroring  RAM at $6000-$7FFF
//! 162.0   2 MiB, 32 KiB banks   8 KiB RAM, auto 4 KiB  header     8 KiB, one bank
//! 163.0   2 MiB, 32 KiB banks   8 KiB RAM, auto 4 KiB  header     8 KiB, one bank
//! 178.0   8 MiB, 16/32 KiB      8 KiB RAM              register   up to 32 KiB, 8 KiB banks
//! 178.1   8 MiB, 16/32 KiB      8 KiB RAM              register   none (IR sensor at $5000/$6000)
//! 178.2   as 178.0, with an LPC speech chip at $5000-$5FFF
//! 551.0   8 MiB, 16/32 KiB      ROM, 8 KiB banks       header     8 KiB, one bank
//! ```
//!
//! # Register map
//!
//! ```text
//! 162, 163: decode addr & $FF00
//! $5000 W  C... PPPP  PRG A18-A15, C = automatic pattern-table switch
//! $5100 W  162: .... ..p.  alternative PRG A15
//!          163: .... .F.E  A0 = 0: load F.  A0 = 1: flip F when E = 1
//! $5200 W  .... ..PP  PRG A20-A19
//! $5300 W  .... .A.B  mode, see quirks 1 and 2
//! $5100 R  163 only, decode addr & $F300: bit 2 = inverted F, other bits open
//!
//! 178, 551
//! $4800 W  .... .SSM  SS = PRG mode, M = 1 horizontal mirroring (178 only)
//! $4801 W  .... .LLL  PRG A16-A14
//! $4802 W  HHHH HHHH  PRG A24-A17
//! $4803 W  BBBB BBBB  178: 8 KiB RAM bank.  551: 8 KiB CHR-ROM bank
//! $5000-$5FFF, 178.2 only
//!       R  .R.. ....  R = 1: the speech chip takes data
//!       W  .R.R DDDD  D = LPC data, both R set: run, both clear: reset the chip
//!
//! SS   $8000-$BFFF   $C000-$FFFF
//! 0    32 KiB bank, CPU A14 replaces PRG A14
//! 1    bank HL       bank H, inner bank 7
//! 2    bank HL       bank HL
//! 3    bank HL       bank H, inner bank 6 or 7 (bit 0 of L)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Mode of mapper `162` (`single-source` \[1]).** `A` = 0 forces PRG A16
//!    to 1; `A` = 1 takes it from `$5000` bit 1. `B` = 0 takes PRG A15 from
//!    `$5100` bit 1. `B` = 1 takes it from `$5000` bit 0 when `A` = 1 and
//!    forces it to 1 when `A` = 0. After a reset the CPU reads 32 KiB bank 2.
//! 2. **Mode of mapper `163` (`single-source` \[2]).** `A` = 0 forces PRG
//!    A16 and A15 to 1, so the CPU reads bank 3 after a reset. `B` = 1 swaps
//!    data bits 0 and 1 of later writes to `$5000–$52FF`. `$5300` itself is
//!    never swapped, and a stored value does not change when `B` changes.
//! 3. **1 MiB images on mapper `163`.** Those boards join the A19 and A20
//!    outputs to ROM A19 \[2]. TopEmu reads A19 as the OR of the two bits
//!    (`TopEmu policy`): the page gives the wiring, not the level when the
//!    outputs differ.
//! 4. **Protection latch of mapper `163` (`single-source` \[2]).** Games
//!    write `F`, read it back inverted, and some flip it through `$5101`. The
//!    value of `E` that counts is the one in the same write. `F` is data bit 2,
//!    so the bit swap does not reach it, but it does reach `E`.
//! 5. **Automatic pattern-table switch (`single-source` \[1]\[2]).** The chip
//!    latches PPU A9 when PPU A13 rises. With `C` = 1 this level replaces PPU
//!    A12 at the CHR-RAM: the upper half of a nametable uses the first 4 KiB
//!    and the lower half uses the second. The latch works with `C` = 0 too,
//!    but has no effect. It also applies to sprite patterns and to `$2007`.
//! 6. **Reset.** Mappers `162` and `163` clear all registers \[1]\[2]. The
//!    other pages give no reset, so those latches keep their value; at
//!    power-on they are 0 (`TopEmu policy`).
//! 7. **Decode of mappers `178` and `551` (`TopEmu policy`, `U-3478`).** The
//!    pages list four addresses and no mask \[3]\[4]. Only these addresses
//!    respond.
//! 8. **Bank wrap (`TopEmu policy`).** ROM and RAM banks wrap to the populated
//!    size. An iNES 1.0 header cannot state the RAM of mapper `178`; TopEmu
//!    then mounts 32 KiB, so that no bank is lost.
//! 9. **Speech of mapper `178.2`.** The chip takes TMS5220C data \[5]. It stays
//!    silent: writes have no effect, and `R` always reads 1, so that a program
//!    never waits for it (`TopEmu policy`, `U-3913`).
//!
//! Register storage. `162`, `163`: `prg[0]` = `$5000`, `prg[1]` = `$5100` or
//! `F` in bit 2, `outer` = `$5200`, `mode` = `$5300`, and `select` holds PPU
//! A13 in bit 0 and the latched PPU A9 in bit 1. `178`, `551`: `mode` = `$4800`,
//! `prg[0]` = `L`, `outer` = `H`, and `B` is `select` on `178` or `chr[0]` on
//! `551`.
//!
//! # Known unknowns
//!
//! - `U-3478`: the address decode of mappers `178` and `551`.
//! - `U-3913`: the sound and the ready timing of the speech chip of `178.2`.
//! - Submapper `1` of mapper `163` (ADPCM, `U-3923`) and submapper `3` of mapper
//!   `178` (solder pads) are refused. Submapper `1` of mapper `178`
//!   mounts with its `$6000-$7FFF` IR IRQ enable latch (bit 7, set at power-on)
//!   and `$5000-$5FFF` bit-0 sensor readback held idle (`0`, `U-3913`).
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 162, <https://www.nesdev.org/wiki/INES_Mapper_162> (revision `19013`).
//! 2. `NESdev` Wiki, iNES Mapper 163, <https://www.nesdev.org/wiki/INES_Mapper_163> (revision `24182`).
//! 3. `NESdev` Wiki, iNES Mapper 178, <https://www.nesdev.org/wiki/INES_Mapper_178> (revision `22866`).
//! 4. `NESdev` Wiki, NES 2.0 Mapper 551, <https://www.nesdev.org/wiki/NES_2.0_Mapper_551> (revision `8189`).
//! 5. `NESdev` Wiki, iNES Mapper 241, "LPC Speech Chip", <https://www.nesdev.org/wiki/INES_Mapper_241>.
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened.

use super::{KIB, Mirroring, Registers, Tier2Board, hv};

/// Bits of `$5300` on mappers `162` and `163`.
const MODE_B: u8 = 1;
const MODE_A: u8 = 4;
/// `$5000` bit that turns the automatic pattern-table switch on.
const AUTO_CHR: u8 = 0x80;
/// Feedback bit of mapper `163`, at its place on the data bus.
const FEEDBACK: u8 = 4;
/// `Registers::select` bits of the pattern-table switch.
const PPU_A13: u8 = 1;
const LATCHED_A9: u8 = 2;

/// Ready bit of the LPC speech chip on mapper `178.2`.
const SPEECH_READY: u8 = 0x40;

pub(super) const fn speech_ready(addr: u16) -> Option<u8> {
    if matches!(addr, 0x5000..0x6000) {
        Some(SPEECH_READY)
    } else {
        None
    }
}

impl Registers {
    pub(super) fn valid_waixing(self, mapper: u16, submapper: u8) -> bool {
        let two_way = self.mirroring == Mirroring::Horizontal as u8
            || self.mirroring == Mirroring::Vertical as u8;
        let ir_control = if (mapper, submapper) == (178, 1) {
            self.ram_control & !0x80 == 0
        } else {
            self.ram_control == 0
        };
        let rest_cold = Self {
            prg: [0; 3],
            chr: [0; 8],
            select: 0,
            outer: 0,
            mode: 0,
            ram_control: 0,
            ..self
        }
        .only_latches(0, [0, 0]);
        let [low, second, third] = self.prg;
        let own = match mapper {
            162 | 163 => {
                let bit = if mapper == 163 { FEEDBACK } else { 2 };
                low & !(AUTO_CHR | 15) == 0
                    && second & !bit == 0
                    && self.outer <= 3
                    && self.mode & !(MODE_A | MODE_B) == 0
                    && self.select <= PPU_A13 | LATCHED_A9
                    && self.chr[0] == 0
            }
            178 => low <= 7 && second == 0 && self.mode <= 7 && self.chr[0] == 0,
            _ => low <= 7 && second == 0 && self.mode & !6 == 0 && self.select == 0,
        };
        two_way && ir_control && rest_cold && own && third == 0 && self.chr[1..] == [0; 7]
    }
}

impl Tier2Board {
    pub(super) fn write_waixing(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        let regs = &mut self.state.regs;
        if matches!(mapper, 178 | 551) {
            if mapper == 178 && self.config.submapper == 1 && (0x6000..0x8000).contains(&addr) {
                regs.ram_control = value & 0x80;
                return;
            }
            match addr {
                0x4800 if mapper == 178 => {
                    regs.mode = value & 7;
                    self.set_mirroring(hv(value & 1 != 0));
                }
                0x4800 => regs.mode = value & 6,
                0x4801 => regs.prg[0] = value & 7,
                0x4802 => regs.outer = value,
                0x4803 if mapper == 178 => regs.select = value,
                0x4803 => regs.chr[0] = value,
                _ => {}
            }
            return;
        }
        let data = if mapper == 163 && regs.mode & MODE_B != 0 {
            (value & !3) | ((value & 1) << 1) | ((value >> 1) & 1)
        } else {
            value
        };
        match addr & 0xff00 {
            0x5000 => regs.prg[0] = data & (AUTO_CHR | 15),
            0x5100 if mapper == 162 => regs.prg[1] = data & 2,
            0x5100 if addr & 1 == 0 => regs.prg[1] = data & FEEDBACK,
            0x5100 if data & 1 != 0 => regs.prg[1] ^= FEEDBACK,
            0x5200 => regs.outer = data & 3,
            0x5300 => regs.mode = value & (MODE_A | MODE_B),
            _ => {}
        }
    }

    /// Bit 2 of the data bus at the protection port of mapper `163`.
    pub(super) fn waixing_feedback(&self, addr: u16) -> Option<u8> {
        (self.config.mapper == 163 && addr & 0xf300 == 0x5100)
            .then_some(!self.state.regs.prg[1] & FEEDBACK)
    }

    /// Bit 0 of the data bus at `$5000-$5FFF` on mapper `178.1` (idle IR sensor).
    pub(super) const fn waixing_ir_sensor(&self, addr: u16) -> bool {
        self.config.mapper == 178 && self.config.submapper == 1 && matches!(addr, 0x5000..0x6000)
    }

    /// A console reset clears the registers. The PPU address tracker stays.
    pub(super) fn reset_waixing(&mut self) {
        let regs = &mut self.state.regs;
        regs.prg = [0; 3];
        regs.outer = 0;
        regs.mode = 0;
    }

    /// Latch PPU A9 on the rising edge of PPU A13.
    pub(super) fn observe_waixing(&mut self, addr14: u16) {
        let select = &mut self.state.regs.select;
        if addr14 & 0x2000 == 0 {
            *select &= !PPU_A13;
        } else if *select & PPU_A13 == 0 {
            *select = PPU_A13 | if addr14 & 0x0200 != 0 { LATCHED_A9 } else { 0 };
        }
    }

    /// 1 KiB CHR-RAM page of mappers `162` and `163`.
    pub(super) fn waixing_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        if regs.prg[0] & AUTO_CHR == 0 {
            slot
        } else if regs.select & LATCHED_A9 != 0 {
            4 | (slot & 3)
        } else {
            slot & 3
        }
    }

    pub(super) fn waixing_prg_offset(&self, addr: u16) -> usize {
        let regs = &self.state.regs;
        let offset = match self.config.mapper {
            178 | 551 => {
                let upper = addr >= 0xc000;
                let inner = match regs.mode >> 1 {
                    0 => (regs.prg[0] & 6) | u8::from(upper),
                    1 if upper => 7,
                    3 if upper => 6 | (regs.prg[0] & 1),
                    _ => regs.prg[0],
                };
                let bank = usize::from(regs.outer) * 8 + usize::from(inner);
                bank * 16 * KIB + usize::from(addr & 0x3fff)
            }
            mapper => {
                let a = regs.mode & MODE_A != 0;
                let low = if mapper == 163 {
                    if a { regs.prg[0] & 3 } else { 3 }
                } else {
                    let a16 = if a { regs.prg[0] & 2 } else { 2 };
                    let a15 = match (regs.mode & MODE_B != 0, a) {
                        (false, _) => regs.prg[1] >> 1,
                        (true, true) => regs.prg[0] & 1,
                        (true, false) => 1,
                    };
                    a16 | a15
                };
                let high = if mapper == 163 && self.prg.len() <= 1024 * KIB {
                    u8::from(regs.outer != 0)
                } else {
                    regs.outer
                };
                let bank = (high << 4) | (regs.prg[0] & 0x0c) | low;
                usize::from(bank) * 32 * KIB + usize::from(addr & 0x7fff)
            }
        };
        offset % self.prg.len()
    }
}
