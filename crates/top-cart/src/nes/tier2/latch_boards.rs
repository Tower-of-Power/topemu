// SPDX-License-Identifier: MPL-2.0
//! Discrete latch boards with optional work RAM: iNES mappers `177`, `227`,
//! `240`, `241` and `242`.
//!
//! # Overview
//!
//! These Famicom boards bank PRG-ROM with one or two latches and have no IRQ.
//! Mappers `177`, `240` and `241` latch the data bus. Mappers `227` and `242`
//! latch the address bus and ignore the data bus. Publishers used them for
//! role-playing games with battery-backed work RAM and for multi-game cartridges.
//!
//! ```text
//! Mapper  Latch    PRG-ROM (max)          CHR             Mirroring   RAM at $6000-$7FFF
//! 177.0   data     1 MiB, 32 KiB banks    8 KiB RAM       bit 5       8, 16 or 32 KiB, 8 KiB banks
//! 241     data     8 MiB, 32 KiB banks    8 KiB RAM       header      8 KiB
//! 240     data     512 KiB, 32 KiB banks  ROM, 128 KiB    header      8 KiB
//! 227     address  1 MiB, 16 KiB banks    8 KiB RAM       bit 1       none (multi-game) or 8 KiB
//! 242     address  512 KiB (+128 KiB)     8 KiB RAM       bit 1       none (multi-game) or 8 KiB
//! ```
//!
//! # Register map
//!
//! ```text
//! 177  $8000-$FFFF write  data WWMP PPPP    W = RAM bank, P = 32 KiB PRG bank
//!                                           M = 0 vertical, 1 horizontal mirroring
//! 241  $8000-$FFFF write  data PPPP PPPP    P = 32 KiB PRG bank
//! 240  $4020-$5FFF write  data PPPP CCCC    P = 32 KiB PRG bank, C = 8 KiB CHR bank
//!      (addr & $E800) == $4800 on one board, (addr & $E100) == $4100 on the other
//!
//! 227  $8000-$FFFF write  addr 1... .xLQ OQQP PPMS
//! 242  $8000-$FFFF write  addr 1... .CLx OQQP PPMS
//!         PPP  inner bank, A16-A14 of PRG-ROM
//!         QQ   outer bank, A18-A17 (227: bit 8 is A19)
//!         S    1 = CPU A14 replaces the low bit of PPP
//!         M    0 = vertical, 1 = horizontal mirroring
//!         O    0 = $C000-$FFFF reads inner bank LLL, 1 = it reads inner bank PPP
//!         x    replaces the low PRG-ROM address lines with solder pads
//!         C    1 = 512 KiB chip, 0 = 128 KiB chip (242 with two chips)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **No bus conflicts.** The page of mapper `177` states it \[1]. The page of
//!    mapper `241` asks for it because many images are conversions that ignore
//!    conflicts (`single-source` \[2]). An address latch does not see the data
//!    bus \[4]\[5]. The registers of mapper `240` are outside ROM space \[3].
//! 2. **RAM banks of mapper `177`.** A smaller RAM chip makes the high bits of
//!    `W` ineffective \[1], so the bank wraps to the populated size.
//! 3. **Mapper `240` decode.** The two known boards decode different addresses
//!    \[3], and no header field tells them apart. TopEmu accepts a write that
//!    matches either decode (`TopEmu policy`, `U-3463`).
//! 4. **Modes of mappers `227` and `242`.** With `O` = 0 the board is like
//!    `UNROM`: `$C000` stays at inner bank 0 or 7, as `L` selects. `O` = 1 gives
//!    one 16 KiB bank twice, or 32 KiB when `S` = 1 (`single-source` \[4]\[5]).
//! 5. **Boards with work RAM.** They do not have the `UNROM`-like modes
//!    \[4]\[5]. TopEmu reads `O` as 1 when RAM is populated.
//! 6. **CHR-RAM write protection.** On the multi-game boards `O` = 1 blocks
//!    writes to CHR-RAM; the boards with work RAM never block them \[4]\[5].
//!    The presence of work RAM makes the choice, because the pages give no
//!    NES 2.0 submapper for it.
//! 7. **Solder pads.** On mapper `242` the `x` bit puts five solder pads on
//!    PRG-ROM A4–A0, and the menu program reads its number of games there \[5].
//!    The pads are not in an image. TopEmu reads them as 0 on the multi-game
//!    board (`TopEmu policy`, `U-3477`). On mapper `227` only submapper `1` has
//!    this bit \[4]; that submapper is refused.
//! 8. **Two PRG chips on mapper `242`.** A 640 KiB image holds a 512 KiB chip
//!    and then a 128 KiB chip. `C` = 0, the power-on value, selects the second
//!    chip, which holds the replacement menu \[5]. Other sizes ignore `C`.
//! 9. **Reset.** All address-latch bits clear at power-on and at a console
//!    reset, so both windows read bank 0 of the selected chip \[4]\[5]. The
//!    pages of the data-latch boards give no reset, so their latches keep their
//!    value, and they are 0 at power-on (`TopEmu policy`).
//! 10. **Bank wrap (`TopEmu policy`).** A bank above the populated ROM wraps.
//!     The width of the latch of mapper `241` is not documented; eight bits are
//!     kept.
//!
//! Register storage: `prg[0]` and `chr[0]` hold the banks and `outer` holds `W`
//! or `Q`. For the address latches `mode` holds `S`, `O`, `L`, `x` and `C` in
//! bits 0 to 4; mapper `227` never sets the last two.
//!
//! # Known unknowns
//!
//! - `U-3463`: which mapper `240` board an image needs.
//! - `U-3477`: the solder pads of mapper `242`.
//! - Submapper `1` of mapper `177` (16 KiB of CHR-RAM switched by nametable
//!   fetches) and submappers `1` and `2` of mapper `227` are refused.
//! - Some cartridges on mappers `177` and `241` carry a speech chip at
//!   `$5000–$5FFF` \[1]\[2]. It is not implemented, and the range is open bus.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 177, <https://www.nesdev.org/wiki/INES_Mapper_177> (revision `24752`).
//! 2. `NESdev` Wiki, iNES Mapper 241, <https://www.nesdev.org/wiki/INES_Mapper_241> (revision `23728`).
//! 3. `NESdev` Wiki, iNES Mapper 240, <https://www.nesdev.org/wiki/INES_Mapper_240> (revision `21944`).
//! 4. `NESdev` Wiki, iNES Mapper 227, <https://www.nesdev.org/wiki/INES_Mapper_227> (revision `23188`).
//! 5. `NESdev` Wiki, iNES Mapper 242, <https://www.nesdev.org/wiki/INES_Mapper_242> (revision `19709`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened. References 2 and 4 mention how two emulators
//! treat these mapper numbers; nothing from those remarks is used.

use super::{KIB, Mirroring, Registers, Tier2Board, hv};

/// `Registers::mode` bits of the address-latch boards.
const PAIR: u8 = 1;
const SINGLE: u8 = 2;
const LAST: u8 = 4;
const PADS: u8 = 8;
const LARGE_CHIP: u8 = 16;

/// Size of the first PRG-ROM chip of a two-chip mapper `242` board.
const LARGE_CHIP_LEN: usize = 512 * KIB;
/// PRG-ROM address lines that the solder pads of mapper `242` replace.
const PAD_LINES: usize = 0x1f;

impl Registers {
    /// Whether the board's latches are in range and all other registers are
    /// cold. Mappers without a latch in this module always pass.
    pub(super) fn valid_latch_board(self, mapper: u16) -> bool {
        let banks = |prg: u8, chr: u8, outer: u8, mode: u8| {
            self.outer <= outer
                && self.mode <= mode
                && Self {
                    outer: 0,
                    mode: 0,
                    ..self
                }
                .only_latches(prg, [chr, 0])
        };
        let two_way = self.mirroring == Mirroring::Horizontal as u8
            || self.mirroring == Mirroring::Vertical as u8;
        match mapper {
            177 => two_way && banks(31, 0, 3, 0),
            227 => two_way && banks(7, 0, 7, PAIR | SINGLE | LAST),
            240 => banks(15, 15, 0, 0),
            241 => banks(u8::MAX, 0, 0, 0),
            242 => two_way && banks(7, 0, 3, PAIR | SINGLE | LAST | PADS | LARGE_CHIP),
            _ => true,
        }
    }
}

impl Tier2Board {
    /// Mappers `177`, `240` and `241`.
    pub(super) fn write_data_latch(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match self.config.mapper {
            177 if addr >= 0x8000 => {
                regs.prg[0] = value & 31;
                regs.outer = value >> 6;
                self.set_mirroring(hv(value & 0x20 != 0));
            }
            240 if addr & 0xe800 == 0x4800 || addr & 0xe100 == 0x4100 => {
                regs.prg[0] = value >> 4;
                regs.chr[0] = value & 15;
            }
            241 if addr >= 0x8000 => regs.prg[0] = value,
            _ => {}
        }
    }

    /// Mappers `227` and `242`.
    pub(super) fn write_address_latch(&mut self, addr: u16) {
        if addr < 0x8000 {
            return;
        }
        let bit = |line: u16, mask: u8| if (addr >> line) & 1 != 0 { mask } else { 0 };
        let mut outer = bit(5, 1) | bit(6, 2);
        let mut mode = bit(0, PAIR) | bit(7, SINGLE) | bit(9, LAST);
        if self.config.mapper == 227 {
            outer |= bit(8, 4);
        } else {
            mode |= bit(8, PADS) | bit(10, LARGE_CHIP);
        }
        let regs = &mut self.state.regs;
        regs.prg[0] = bit(2, 1) | bit(3, 2) | bit(4, 4);
        regs.outer = outer;
        regs.mode = mode;
        self.set_mirroring(hv(addr & 2 != 0));
    }

    /// A console reset clears every bit of the address latch.
    pub(super) fn reset_address_latch(&mut self) {
        self.write_address_latch(0x8000);
    }

    /// Whether `$C000` stays at inner bank 0 or 7.
    fn unrom_like(&self) -> bool {
        self.state.regs.mode & SINGLE == 0 && self.prg_ram.is_none()
    }

    /// Whether the board blocks writes to CHR-RAM.
    pub(super) fn chr_ram_locked(&self) -> bool {
        matches!(self.config.mapper, 227 | 242)
            && self.state.regs.mode & SINGLE != 0
            && self.prg_ram.is_none()
    }

    pub(super) fn address_latch_prg_offset(&self, addr: u16) -> usize {
        let regs = &self.state.regs;
        let upper = addr >= 0xc000;
        let inner = if upper && self.unrom_like() {
            if regs.mode & LAST != 0 { 7 } else { 0 }
        } else if regs.mode & PAIR != 0 {
            (regs.prg[0] & 6) | u8::from(upper)
        } else {
            regs.prg[0]
        };
        let mut offset = usize::from(inner) * 16 * KIB + usize::from(addr & 0x3fff);
        if regs.mode & PADS != 0 && self.prg_ram.is_none() {
            // The pads read as 0 (`U-3477`).
            offset &= !PAD_LINES;
        }
        let two_chips = self.config.mapper == 242 && self.prg.len() > LARGE_CHIP_LEN;
        if two_chips && regs.mode & LARGE_CHIP == 0 {
            offset += LARGE_CHIP_LEN;
        } else {
            offset += usize::from(regs.outer) * 128 * KIB;
        }
        offset % self.prg.len()
    }
}
