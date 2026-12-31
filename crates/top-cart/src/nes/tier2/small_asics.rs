// SPDX-License-Identifier: MPL-2.0
//! Boards with one small banking chip: iNES mappers `91` submapper 0 (J.Y.
//! Company `JY830623C` and `YY840238C`), `156` (Daou `DIS23C01`) and NES 2.0
//! mapper `518` (Subor `UNL-DANCE2000`).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM  CHR            PRG-RAM  Nametables           Interrupt
//! 91      512 KiB  1 MiB ROM      none     wired on the board   PPU A12
//! 156     2 MiB    1 MiB ROM      8 KiB    register             none
//! 518     2 MiB    8 KiB RAM      8 KiB    register             none
//! ```
//!
//! None of the boards has bus conflicts (documented for `156` only).
//!
//! # Register map (all write only, except `$5300`)
//!
//! ```text
//! 91   $6000-$6003  mask $F003  2 KiB CHR bank at $0000, $0800, $1000, $1800
//!      $7000 $7001  mask $F003  8 KiB PRG bank at $8000, $A000
//!      $7002        mask $F003  stop the counter and acknowledge (value unused)
//!      $7003        mask $F003  start the counter from 0 (value unused)
//!      $8000-$9FFF  address bits: A0 = CHR A19, A2-A1 = PRG A18-A17
//!
//! 156  $C000-$C003  mask $C01F  1 KiB CHR bank, bits 7-0, slots 0-3
//!      $C004-$C007              the same banks, bits 9-8 in D1-D0
//!      $C008-$C00B              bits 7-0, slots 4-7
//!      $C00C-$C00F              bits 9-8, slots 4-7
//!      $C010                    .PPP PPPP  16 KiB PRG bank at $8000
//!      $C014                    .... ...M  0 = PPU A10, 1 = PPU A11
//!
//! 518  $5000        REPP PPPP   PRG bank at $8000
//!      $5200        .... .SBM   M  0 = PPU A10, 1 = PPU A11
//!                               B  1 = automatic CHR-RAM switch
//!                               S  0 = 16 KiB bank, first bank at $C000
//!                                  1 = 32 KiB bank
//!      $5300        speech chip: write data; read R... EEEE
//! ```
//!
//! All facts above are `single-source` (\[1] for `91`, \[2] for `156`, \[3] for
//! `518`).
//!
//! # Behaviour and quirks
//!
//! 1. **Fixed banks.** `91` and `156` have the last 16 KiB at `$C000`. On `91`
//!    TopEmu takes the last 16 KiB of the selected 128 KiB block
//!    (`TopEmu policy`).
//! 2. **Counter of mapper `91` (`single-source` \[1]).** It counts 64 rising
//!    edges of PPU `A12`, without a filter. Then it requests the interrupt.
//!    `TopEmu policy`: it then stops, and a start also acknowledges.
//! 3. **Nametables of mapper `156` (`single-source` \[2]).** One board wires
//!    CIRAM `A10` to ground and never writes `$C014`. One-screen page 0 until the
//!    first write to `$C014` serves that board and the others.
//! 4. **Interrupt pin of mapper `156`.** The chip holds `/IRQ` low, and the games
//!    keep the interrupt masked \[2]. The control is not known, so TopEmu does not
//!    model the pin.
//! 5. **CHR-RAM of mapper `518` (`single-source` \[3]).** `$1000-$1FFF` is always
//!    the second 4 KiB. With `B` set, a read of `$0000-$0FFF` takes the half
//!    given by CIRAM `A10` at the last rising edge of PPU `A13`. A write always
//!    goes to the first half.
//! 6. **32 KiB banks of mapper `518`.** The bank number counts 32 KiB units
//!    (`TopEmu policy`; the reference does not say which bits apply).
//! 7. **`R` of `$5000`** selects a RAM that only a home computer has. TopEmu
//!    ignores the bit.
//! 8. **Speech of mapper `518`.** The chip stays silent. A read of `$5300`
//!    returns ready and energy 15, which is the end of a message, so that a game
//!    does not wait for it (`TopEmu policy`).
//! 9. **Address decode of mapper `518` (`TopEmu policy`).** Only the exact
//!    addresses answer. The reference gives no mask.
//! 10. **Power-on and reset (`TopEmu policy`).** All registers start at 0. A
//!     console reset does not change them.
//!
//! The games on mapper `518` need Dendy timing \[3]. The console setting, not the
//! board, selects it.
//!
//! Register storage. `91`: `prg[0..2]`, `chr[0..4]`, `outer` for the address
//! bits, `Irq::counter`. `156`: `prg[0]`, `chr` for bits 7-0 of the banks,
//! `outer` and `mode` for bits 9-8 of slots 0-3 and 4-7. `518`: `prg[0]`,
//! `mode` for `$5200`, `select` for the latched CIRAM `A10` (bit 0) and the
//! last PPU `A13` (bit 1).
//!
//! # Loader rules (`TopEmu policy`)
//!
//! An iNES 1.0 image of mapper `156` has 8 KiB of PRG-RAM, and so has a UNIF
//! image of `518`. Mapper `91` has none. See `huang.rs` for the different
//! counter and address decode of submapper 1.
//!
//! # Known unknowns
//!
//! - `91` (`U-3482`): the address mask of the outer bank register, and what the counter
//!   does after a request.
//! - `156` (`U-3483`): the control of the `/IRQ` pin.
//! - `518` (`U-3484`): items 6 and 9, and the timing and sound of the speech chip.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 091, <https://www.nesdev.org/wiki/INES_Mapper_091> (revision `22474`).
//! 2. `NESdev` Wiki, iNES Mapper 156, <https://www.nesdev.org/wiki/INES_Mapper_156> (revision `24772`).
//! 3. `NESdev` Wiki, NES 2.0 Mapper 518, <https://www.nesdev.org/wiki/NES_2.0_Mapper_518> (revision `22909`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened. Reference 3 links to emulator sources for the
//! speech chip; the links were not followed.

use super::{KIB, Registers, Tier2Board, hv};

const AUTO_CHR: u8 = 2;
const PRG_32K: u8 = 4;
const LATCHED_A10: u8 = 1;
const PPU_A13: u8 = 2;
/// `$5300`: ready, and the energy field of an end-of-message frame.
const SPEECH_IDLE: u8 = 0x8f;

impl Registers {
    pub(super) fn valid_small_asic(self, mapper: u16) -> bool {
        let mut rest = self;
        let own = match mapper {
            91 => {
                rest.prg[1] = 0;
                rest.chr[..4].fill(0);
                rest.outer = 0;
                self.prg[1] <= 15 && self.prg[0] <= 15 && self.outer <= 7
            }
            156 => {
                rest.chr.fill(0);
                rest.outer = 0;
                rest.mode = 0;
                self.prg[0] <= 127
            }
            _ => {
                rest.mode = 0;
                rest.select = 0;
                self.prg[0] <= 127 && self.mode <= 7 && self.select <= 3
            }
        };
        own && rest.only_latches(127, [0, 0])
    }
}

impl Tier2Board {
    pub(super) fn write_small_asic(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match self.config.mapper {
            91 => match addr & 0xf003 {
                0x6000..=0x6003 => regs.chr[usize::from(addr & 3)] = value,
                0x7000 | 0x7001 => regs.prg[usize::from(addr & 1)] = value & 15,
                0x7002 => self.state.irq.stop_mapper91(),
                0x7003 => self.state.irq.start_mapper91(),
                0x8000..=0x9fff => regs.outer = addr.to_le_bytes()[0] & 7,
                _ => {}
            },
            156 => match addr & 0xc01f {
                reg @ 0xc000..=0xc00f => {
                    let slot = usize::from(reg & 3);
                    let upper = reg & 8 != 0;
                    if reg & 4 == 0 {
                        regs.chr[slot + if upper { 4 } else { 0 }] = value;
                    } else {
                        let high = if upper {
                            &mut regs.mode
                        } else {
                            &mut regs.outer
                        };
                        let shift = slot * 2;
                        *high = (*high & !(3 << shift)) | ((value & 3) << shift);
                    }
                }
                0xc010 => regs.prg[0] = value & 0x7f,
                0xc014 => self.set_mirroring(hv(value & 1 != 0)),
                _ => {}
            },
            _ => match addr {
                0x5000 => regs.prg[0] = value & 0x7f,
                0x5200 => {
                    regs.mode = value & 7;
                    self.set_mirroring(hv(value & 1 != 0));
                }
                _ => {}
            },
        }
    }

    pub(super) fn small_asic_prg_offset(&self, addr: u16) -> usize {
        let regs = &self.state.regs;
        let bank = usize::from(regs.prg[0]);
        let upper = addr >= 0xc000;
        let last = self.prg.len() / (16 * KIB) - 1;
        let (bank, bytes) = match self.config.mapper {
            91 => {
                let inner = match (addr >> 13) & 3 {
                    0 => regs.prg[0],
                    1 => regs.prg[1],
                    2 => 14,
                    _ => 15,
                };
                (
                    usize::from(regs.outer >> 1) * 16 + usize::from(inner),
                    8 * KIB,
                )
            }
            156 => (if upper { last } else { bank }, 16 * KIB),
            _ if regs.mode & PRG_32K != 0 => (bank, 32 * KIB),
            _ => (if upper { 0 } else { bank }, 16 * KIB),
        };
        (bank * bytes + (usize::from(addr) & (bytes - 1))) % self.prg.len()
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn small_asic_prg_fixed(&self) -> [bool; 4] {
        let upper = self.config.mapper != 518 || self.state.regs.mode & PRG_32K == 0;
        [false, false, upper, upper]
    }

    /// 1 KiB CHR bank behind a pattern-table slot.
    pub(super) fn small_asic_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        match self.config.mapper {
            91 => {
                usize::from(regs.chr[slot / 2]) * 2 + slot % 2 + (usize::from(regs.outer & 1) << 9)
            }
            156 => {
                let high = if slot < 4 { regs.outer } else { regs.mode };
                usize::from(regs.chr[slot]) | (usize::from((high >> ((slot & 3) * 2)) & 3) << 8)
            }
            _ if regs.mode & AUTO_CHR != 0 && regs.select & LATCHED_A10 != 0 => slot | 4,
            _ => slot,
        }
    }

    /// Mappers `514` and `518`: latch CIRAM `A10` on the rising edge of PPU `A13`.
    pub(super) fn observe_dance2000(&mut self, addr14: u16) {
        let select = self.state.regs.select;
        self.state.regs.select = if addr14 & 0x2000 == 0 {
            select & !PPU_A13
        } else if select & PPU_A13 == 0 {
            let high = self.nametable_offset(addr14) >= KIB;
            PPU_A13 | if high { LATCHED_A10 } else { 0 }
        } else {
            select
        };
    }

    /// Speech status register of mappers `518` and `178.2`. The chip is silent
    /// and always ready.
    pub(super) fn speech_status(&self, addr: u16) -> Option<u8> {
        match (self.config.mapper, self.config.submapper) {
            (518, _) => (addr == 0x5300).then_some(SPEECH_IDLE),
            (178, 2) => super::waixing::speech_ready(addr),
            _ => None,
        }
    }
}
