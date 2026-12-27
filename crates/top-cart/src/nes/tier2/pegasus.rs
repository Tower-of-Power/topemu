// SPDX-License-Identifier: MPL-2.0
//! Pegasus Golden Five (mapper 104)
//!
//! ## Used in
//!
//! Two- and four-ROM versions of the Polish 5-in-1 cartridge \[1].
//!
//! ## Overview
//!
//! A PAL and two latches address five 256 KiB PRG blocks. The catalogued
//! board has vertical mirroring and 8 KiB fixed CHR-RAM, no work RAM,
//! battery, IRQ or audio \[2]. Evidence is single-source per reference.
//!
//! ## Register map
//!
//! ```text
//! CPU           Write      Read (16 KiB units)
//! $8000-$BFFF   .... LBBB  BBB:IIII
//! $C000-$FFFF   .... IIII  BBB:1111
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. L locks only the outer latch, including L itself. Both latches
//!    clear at power-on and survive console reset \[1].
//! 2. The RC network holds both latches clear through at least M2 cycle
//!    101077 \[1]. Count from zero and release after this observed lower
//!    bound (model choice). Save the remaining M2 ticks in `rom_timer`.
//! 3. Treat unpopulated block selects 5–7 as open bus. Model writes as
//!    uncontended (policy).
//!
//! ## Known unknowns
//!
//! U-3912 covers RC release, absent selects and bus contention.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, PEGASUS 5 IN 1, revision 9567,
//! [archived article](https://github.com/skt001/muse/blob/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item/misc__pegasus-5-in-1.html),
//! `misc__pegasus-5-in-1.html:41-77`.
//!
//! \[2] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob 6984216187b7e7aa7d903f9a177645dcbf402b1f, `nes20db.xml:30227-30234`.

use super::Registers;

pub(super) const POWER_HOLD: u32 = 101_078;
const LOCK: u8 = 8;

impl Registers {
    pub(super) fn write_pegasus(&mut self, addr: u16, value: u8) {
        if self.rom_timer != 0 {
            return;
        }
        match addr {
            0x8000..=0xbfff if self.outer & LOCK == 0 => self.outer = value & 15,
            0xc000.. => self.prg[0] = value & 15,
            _ => {}
        }
    }

    pub(super) fn pegasus_bank(&self, upper: bool) -> Option<usize> {
        let block = self.outer & 7;
        let bank = if upper { 15 } else { self.prg[0] };
        (block < 5).then_some(usize::from(block * 16 + bank))
    }

    pub(super) fn valid_pegasus(mut self) -> bool {
        if self.rom_timer > POWER_HOLD
            || self.outer > 15
            || (self.rom_timer != 0 && (self.outer != 0 || self.prg[0] != 0))
        {
            return false;
        }
        self.rom_timer = 0;
        self.outer = 0;
        self.only_latches(15, [0, 0])
    }
}
