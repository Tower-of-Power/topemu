// SPDX-License-Identifier: MPL-2.0
//! Address-latched discrete board: iNES mapper `216`.
//!
//! # Used in
//!
//! Unlicensed 64 KiB PRG-ROM cartridges on mapper `216` (`tier2::Tier2Board`,
//! `NESC` version 13 without layout changes). Some releases expect Dendy
//! console timing, which is selected by the console profile rather than the
//! board \[1].
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM        CHR                   PRG-RAM  Nametables    Interrupt
//! 216     64 KiB (32K)   64 KiB ROM or 8K RAM  none     header (H/V)  none
//! ```
//!
//! Writes ignore the data bus and have no bus conflicts.
//!
//! # Register map
//!
//! ```text
//! $5000        R  returns $00 (single-source Mesen2 [2], U-3498)
//! $8000–$FFFF  W  address latch: .... .... .... CCCP
//!                   P    bit 0: 32 KiB PRG-ROM bank at $8000–$FFFF
//!                   CCC  bits 3..1: 8 KiB CHR bank at PPU $0000–$1FFF
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Address latching (`single-source (Mesen2)` \[2]).** Only CPU address
//!    bits `3..0` are latched on writes to `$8000–$FFFF`; the data byte is
//!    ignored and no bus conflict is applied.
//! 2. **`$5000` read (`single-source (Mesen2)` \[2], `U-3498`).** Reads from
//!    `$5000` return `$00` rather than open bus. The exact hardware circuit
//!    driving this address is not documented.
//! 3. **Optional CHR-RAM (`nes20db.xml`).** Four releases use 64 KiB CHR-ROM;
//!    one uses 8 KiB CHR-RAM (in which case bank bits wrap inside 8 KiB).
//! 4. **Power-on and reset (`TopEmu policy`).** Latches start at `0` at
//!    power-on and retain their value across a console reset.
//! 5. **Register storage.** `regs.prg[0]` holds `P` (`0..=1`) and
//!    `regs.chr[0]` holds `CCC` (`0..=7`).
//!
//! # Known unknowns
//!
//! - `U-3498` (`docs/unknowns/U-3498-nes-mapper-216-5000-read.md`): hardware
//!   origin of the `$5000` read returning `$00` and exact address decode mask.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 216**,
//!    <https://www.nesdev.org/wiki/INES_Mapper_216>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Unlicensed/Mapper216.h:1-30`.

use super::{CpuReadResult, Tier2Board};

impl Tier2Board {
    pub(super) fn write_mapper216(&mut self, addr: u16) {
        if addr >= 0x8000 {
            self.state.regs.prg[0] = u8::from(addr & 1 != 0);
            self.state.regs.chr[0] = ((addr & 0x0e) >> 1) as u8;
        }
    }

    pub(super) const fn mapper216_read(&self, addr: u16) -> Option<CpuReadResult> {
        if self.config.mapper == 216 && addr == 0x5000 {
            Some(CpuReadResult::Driven(0))
        } else {
            None
        }
    }
}
