// SPDX-License-Identifier: MPL-2.0
//! `RacerMate` Challenge II (mapper 168).
//!
//! ## Used in
//!
//! Unlicensed North American exercise-bike cartridge (six revisions in \[1]):
//! 64 KiB PRG-ROM, 64 KiB CHR-RAM (32 KiB volatile U1 + 32 KiB battery-backed
//! U2 on delivered boards; J1+J4 jumper makes all 64 KiB battery-backed),
//! hardwired vertical mirroring, no PRG-RAM, no bus conflicts \[2].
//!
//! ## Overview
//!
//! Discrete logic combines UNROM-style 16 KiB PRG banking, CPROM-style 4 KiB
//! CHR-RAM banking, a battery-RAM protection latch, and a free-running
//! 74HCT4040 binary M2 IRQ counter \[2]. Register evidence is single-source
//! (`NESdev`) \[2]. The exercise-bike expansion peripheral (NES 2.0 device
//! `0x2C`) is unimplemented; the loader records it as an unsupported
//! peripheral diagnostic.
//!
//! ## Register map
//!
//! ```text
//! CPU write     Bits        Function
//! $8000-$BFFF   PP.. CCCC   PP = 16 KiB PRG bank at $8000-$BFFF ($C000 fixed 3)
//!                           CCCC = 4 KiB CHR-RAM bank at $1000-$1FFF ($0000 fixed 0)
//! $C000-$FFFF   .... .Z..   Z (D2 on reworked production PCBs):
//!                             1 = freeze IRQ counter at 0 and ack /IRQ
//!                             0 = allow IRQ counter to count M2 cycles
//!                             1 -> 0 edge clears battery CHR-RAM protection
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Reworked control bit (`single-source` \[2]).** Original PCB traces
//!    routed `A7`, but all five inspected boards were factory-reworked to use
//!    `D2`; firmware writes `$FF` to `$F080` and `$00` to `$F000`. Model `D2`
//!    as the active control input (`U-3913`).
//! 2. **Battery CHR-RAM protection (`single-source` \[2]).** Power-on starts
//!    with `Z = 0` (IRQ counting enabled) and protection set (`1`). While
//!    protected, reads from battery-backed CHR-RAM return open bus (low PPU
//!    address byte) and writes are ignored; volatile U1 banks `0..7` (when
//!    `chr_ram == 32 KiB`) always remain accessible. A `1 -> 0` transition on
//!    `Z` clears protection until power removal.
//! 3. **Periodic 1024-cycle M2 IRQ (`single-source` \[2]).** While `Z = 0`, an
//!    11-bit counter increments every M2 cycle and wraps modulo 2048. `/IRQ`
//!    is asserted whenever bit 10 (`>= 1024`) is set, self-acknowledging after
//!    1024 cycles if software does not clear it via `Z = 1`.
//! 4. **CHR bank numbering (`single-source` \[2]).** The discrete NAND and
//!    bit-permutation (`3012`) wiring on the PCB is invisible to NES software
//!    because only this register accesses the RAM chips, provided the fixed
//!    `$0000` bank stays in non-battery U1 (bank `0`) and battery U2 occupies
//!    banks `8..15`.
//! 5. **Reset (`policy`, `U-3913`).** Console M2-only reset preserves battery
//!    CHR-RAM protection and bank latches and resets the IRQ counter to zero
//!    with counting enabled.
//!
//! ## Known unknowns
//!
//! `U-3913` covers the original `A7` PCB wiring, console reset effect on the
//! IRQ disable latch, and exact open-bus value on protected CHR-RAM reads.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:28878-28931`.
//!
//! \[2] [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item),
//! iNES Mapper 168, revision `22805`, `mapper__ines-mapper-168.html:24-110`.

use super::{Mirroring, Registers, Tier2Board};

const PROTECTED: u8 = 1;

impl Registers {
    pub(super) fn power_racermate(&mut self) {
        self.ram_control = PROTECTED;
    }

    pub(super) fn valid_racermate(mut self) -> bool {
        if self.ram_control > PROTECTED || self.mirroring != Mirroring::Vertical as u8 {
            return false;
        }
        self.ram_control = 0;
        self.only_latches(3, [15, 0])
    }
}

impl Tier2Board {
    pub(super) fn write_racermate(&mut self, addr: u16, value: u8) {
        if (0x8000..0xc000).contains(&addr) {
            self.state.regs.prg[0] = value >> 6;
            self.state.regs.chr[0] = value & 0x0f;
        } else if addr >= 0xc000 {
            let disable = value & 0x04 != 0;
            let unlocked = self.state.irq.write_racermate(disable);
            if unlocked {
                self.state.regs.ram_control = 0;
            }
        }
    }

    /// Whether a byte offset inside the 64 KiB CHR-RAM is currently blocked by
    /// the battery-RAM protection latch.
    pub(super) const fn racermate_chr_blocked(&self, offset: usize) -> bool {
        self.config.mapper == 168
            && self.state.regs.ram_control != 0
            && offset >= self.config.chr_ram
    }

    pub(super) fn racermate_chr_bank(&self, slot: usize) -> usize {
        if slot < 4 {
            slot
        } else {
            usize::from(self.state.regs.chr[0]) * 4 + (slot & 3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn racermate_state_rejects_out_of_range_banks_and_mirroring() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        regs.power_racermate();
        assert!(regs.valid_racermate());
        regs.prg[0] = 3;
        regs.chr[0] = 15;
        assert!(regs.valid_racermate());
        regs.prg[0] = 4;
        assert!(!regs.valid_racermate());
        regs.prg[0] = 0;
        regs.chr[0] = 16;
        assert!(!regs.valid_racermate());
        regs.chr[0] = 0;
        regs.ram_control = 2;
        assert!(!regs.valid_racermate());
        regs.ram_control = 0;
        regs.mirroring = Mirroring::Horizontal as u8;
        assert!(!regs.valid_racermate());
    }
}
