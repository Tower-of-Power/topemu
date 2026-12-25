// SPDX-License-Identifier: MPL-2.0
//! AVE Maxi 15 discrete outer-bank multicart board: iNES mapper `234`.
//!
//! # Used in
//!
//! Unlicensed NES / Famicom multicart releases on the AVE Maxi 15 board
//! (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM              CHR-ROM              PRG-RAM  Nametables         Interrupt
//! 234     512 KiB–1 MiB (32K)  512 KiB–1 MiB (8K)   none     register (H / V)   none
//! ```
//!
//! Clock source: CPU bus cycles only (no IRQ counter, no PPU-address hook, no
//! expansion audio). Both registers are latched from the **data bus on CPU
//! reads** as well as writes; writes meet the PRG-ROM driver (bus conflicts)
//! \[1]\[2].
//!
//! # Register map
//!
//! ```text
//! $FF80–$FF9F  R/W  Outer bank control  MOQq BBBb
//!                    M  bit 7: nametable mirroring (0 = Vertical, 1 = Horizontal)
//!                    O  bit 6: inner mode (0 = CNROM 32K/32K, 1 = NINA-03 64K/64K)
//!                    Q  bit 5: ROM pair select (0 = ROMs 1+2, 1 = ROMs 3+4)
//!                    q  bit 4: disable ROMs 3+4 when set
//!                    BBBB/b bits 3..0: outer block number
//! $FFC0–$FFDF  W    Lockout charge-pump control (no effect on emulation)
//! $FFE8–$FFF8  R/W  Inner bank control  .cCC ...P  (stored masked with $71)
//!                    cCC bits 6..4: 8 KiB CHR bank inside the outer block
//!                    P   bit 0: 32 KiB PRG bank inside the outer block (NINA-03 mode)
//! ```
//!
//! Bank selection:
//! - **CNROM mode (`O = 0`):** 32 KiB PRG bank = `BBB b`, 8 KiB CHR bank = `(BBB b << 2) | CC`.
//! - **NINA-03 mode (`O = 1`):** 32 KiB PRG bank = `(BBB << 1) | P`, 8 KiB CHR bank = `(BBB << 3) | cCC`.
//!
//! # Behaviour and quirks
//!
//! 1. **Read-triggered latching (`consensus` \[1]\[2]).** CPU reads from the
//!    register ranges latch the byte driven by ROM into the register after
//!    driving the read value onto the bus. Writes also latch, subject to bus
//!    conflicts (`value & rom_byte`).
//! 2. **Outer-register lockout (`consensus` \[1]\[2]).** Once any of bits
//!    `Q`, `q`, `BBB`, or `b` (`outer & $3F`) is non-zero, further reads or
//!    writes of `$FF80–$FF9F` cannot change the outer register until reset.
//!    The inner register remains writable and readable-to-latch.
//! 3. **Inner-register upper address bound (`single-source (Mesen2)` \[2]).**
//!    The `NESdev` wiki lists `$FFE8–$FFF7` \[1], while `Mesen2` decodes
//!    `$FFE8–$FFF8` inclusive \[2]. TopEmu follows `Mesen2`.
//! 4. **`Q` / `q` ROM-pair chip select (`single-source (Mesen2)` \[2]).**
//!    The `NESdev` wiki describes an early 3-ROM release where `Q` selects
//!    ROMs 3+4 and `q` disables their output enable \[1]. `Mesen2` ignores
//!    `Q` and `q` for bank calculation while keeping them in the lockout mask
//!    \[2]; TopEmu follows `Mesen2` and wraps bank indices to populated ROM.
//! 5. **Power-on and soft reset (`consensus` \[1]\[2]).** Both registers
//!    clear to `0` at power-on and on console reset, selecting block 0, CNROM
//!    mode, and Vertical mirroring regardless of the header mirroring bit.
//! 6. **Lockout defeat register (`$FFC0–$FFDF`)** drives a physical charge
//!    pump and is ignored \[1].
//! 7. **Register storage.** `regs.outer` holds the outer register,
//!    `regs.prg[0]` holds the inner register masked with `$71`, and
//!    `regs.mirroring` tracks bit 7 (`0 = Vertical`, `1 = Horizontal`).
//!
//! # Known unknowns
//!
//! - `U-3496` (`docs/unknowns/U-3496-nes-maxi15-rom-pair-select.md`): exact
//!   chip-select routing and concatenation order for bits `Q` and `q` on the
//!   early 3-ROM release.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 234**,
//!    <https://www.nesdev.org/wiki/INES_Mapper_234>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Unlicensed/Mapper234.h:1-74`.

use super::{Mirroring, Registers, Tier2Board, hv};

const OUTER_START: u16 = 0xff80;
const OUTER_END: u16 = 0xff9f;
const INNER_START: u16 = 0xffe8;
const INNER_END: u16 = 0xfff8;
const INNER_MASK: u8 = 0x71;
const OUTER_LOCK_MASK: u8 = 0x3f;
const MODE_NINA03: u8 = 0x40;
const MIRROR_HORIZONTAL: u8 = 0x80;

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg[1..] == [0; 2]
        && regs.prg[0] & !INNER_MASK == 0
        && regs.chr == [0; 8]
        && regs.select == 0
        && regs.mode == 0
        && regs.ram_control == 0
        && regs.mirroring == hv(regs.outer & MIRROR_HORIZONTAL != 0) as u8
}

impl Tier2Board {
    pub(super) const fn maxi15_prg_bank(&self) -> usize {
        let outer = self.state.regs.outer;
        let inner = self.state.regs.prg[0];
        let bank = if outer & MODE_NINA03 != 0 {
            (outer & 0x0e) | (inner & 0x01)
        } else {
            outer & 0x0f
        };
        bank as usize
    }

    pub(super) const fn maxi15_chr_bank(&self, slot: usize) -> usize {
        let outer = self.state.regs.outer;
        let inner = self.state.regs.prg[0];
        let bank = if outer & MODE_NINA03 != 0 {
            ((outer << 2) & 0x38) | ((inner >> 4) & 0x07)
        } else {
            ((outer << 2) & 0x3c) | ((inner >> 4) & 0x03)
        };
        (bank as usize) * 8 + slot
    }

    pub(super) fn latch_maxi15(&mut self, addr: u16, value: u8) {
        if (OUTER_START..=OUTER_END).contains(&addr) {
            if self.state.regs.outer & OUTER_LOCK_MASK == 0 {
                self.state.regs.outer = value;
                self.set_mirroring(hv(value & MIRROR_HORIZONTAL != 0));
            }
        } else if (INNER_START..=INNER_END).contains(&addr) {
            self.state.regs.prg[0] = value & INNER_MASK;
        }
    }

    pub(super) fn reset_maxi15(&mut self) {
        self.state.regs.outer = 0;
        self.state.regs.prg[0] = 0;
        self.set_mirroring(Mirroring::Vertical);
    }
}
