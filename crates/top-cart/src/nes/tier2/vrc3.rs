// SPDX-License-Identifier: MPL-2.0
//! Konami `VRC3` cartridge board (iNES mapper `73`, issue `#2131`).
//!
//! # Overview
//!
//! The `VRC3` (part `051958`, 18-pin DIP) switches one 16 KiB PRG-ROM bank and
//! drives `/IRQ` from a 16-bit counter that `M2` clocks. The only known board,
//! Konami `350685`, holds 128 KiB PRG-ROM, 8 KiB CHR-RAM and 8 KiB PRG-RAM and
//! has no battery (`consensus` \[1]\[3]). The chip has four data inputs, `D3–D0`;
//! its address inputs are `A14–A12` and `/ROMSEL` (`hw-measured` \[2]).
//!
//! # Memory map (`consensus` \[1])
//!
//! ```text
//! CPU $6000-$7FFF  8 KiB PRG-RAM (optional)
//! CPU $8000-$BFFF  16 KiB PRG-ROM, switched
//! CPU $C000-$FFFF  16 KiB PRG-ROM, fixed to the last bank
//! PPU $0000-$1FFF  8 KiB CHR-RAM, not banked
//! ```
//!
//! # Register map (`consensus` \[1]\[2])
//!
//! Every register is write-only, decodes `addr & $F000` and sees only `D3–D0`.
//!
//! ```text
//! $8000  .... LLLL  IRQ latch bits 3-0
//! $9000  .... LLLL  IRQ latch bits 7-4
//! $A000  .... LLLL  IRQ latch bits 11-8
//! $B000  .... LLLL  IRQ latch bits 15-12
//! $C000  .... .MEA  IRQ control: M = 8-bit mode, E = enable, A = enable after acknowledge
//! $D000  .... ....  IRQ acknowledge, the data has no effect
//! $E000  .... ....  no documented register
//! $F000  .... .PPP  16 KiB PRG-ROM bank at $8000
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **The counter counts up** by one on each `M2` cycle while `E` is set. With
//!    `E` clear it holds its value (`consensus` \[1]).
//! 2. **16-bit mode (`M` = 0):** the clock that finds `$FFFF` raises the IRQ and
//!    loads all 16 latch bits in place of the increment. A latch value `L` gives
//!    a period of `$10000 - L` cycles (`consensus` \[1]).
//! 3. **8-bit mode (`M` = 1):** only the low byte counts. The clock that finds
//!    `$FF` there raises the IRQ and loads latch bits 7–0. The high byte neither
//!    counts nor reloads (`consensus` \[1]).
//! 4. **Control write:** acknowledges a pending IRQ and stores `M`, `E` and `A`.
//!    With `E` set it also loads all 16 counter bits from the latch, in both
//!    modes. With `E` clear the counter does not change (`consensus` \[1]).
//! 5. **Acknowledge write:** clears the pending IRQ and copies `A` into `E`. `A`
//!    keeps its value and the counter does not change. The `VRC3` page says that
//!    the bit "moves"; the page of the later VRC chips, whose IRQ registers it
//!    calls very similar, says "copied" (`consensus` \[1]\[4]).
//! 6. **Latch writes** do not touch the counter. The next reload uses the new
//!    value (`consensus` \[1]).
//! 7. **The IRQ does not disable the counter.** It stays enabled after the
//!    reload, so an unacknowledged IRQ keeps `/IRQ` low while the count goes on
//!    (`consensus` \[1]).
//! 8. **No bus conflicts** (`consensus` \[1]).
//! 9. **PRG-RAM has no protection register.** It answers every read and write
//!    in its window (`consensus` \[1]).
//! 10. **Mirroring** is horizontal or vertical, set by solder pads
//!     (`consensus` \[1]).
//! 11. **Bank wrap:** the PRG bank number wraps at the populated ROM size
//!     (`TopEmu policy`).
//! 12. **Power-on:** every register and the counter start at 0 with the IRQ off
//!     (`TopEmu policy`, `U-1147`).
//! 13. **Console reset:** the chip has no reset input \[2]. Bank latch and RAM
//!     survive. The IRQ unit restarts cold, as on the other tier-2 boards
//!     (`TopEmu policy`, `U-3470`).
//!
//! # Loader rules (`TopEmu policy`)
//!
//! Submapper 0; PRG-ROM 32–128 KiB in 16 KiB units; no CHR-ROM and 8 KiB
//! CHR-RAM; no PRG-RAM or 8 KiB. An iNES 1.0 or UNIF header cannot state that
//! the RAM is present, so it gets the 8 KiB of the known board \[3].
//!
//! # Saved state
//!
//! No field is added. `Registers::prg[0]` holds the PRG bank, 0–7. `Irq::latch`
//! and `Irq::counter` hold the two 16-bit values, `Irq::flags` holds `E` and the
//! pending bit, and `Irq::width` holds `M` in bit 2 and `A` in bit 0.
//!
//! # Known unknowns
//!
//! - `U-3470`: effect of a write to `$E000–$EFFF`, whether the cycle of a control
//!   write is already counted, and the state of the IRQ unit after a console
//!   reset.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — VRC3**, <https://www.nesdev.org/wiki/VRC3> (revision `21300`; banks, registers, counter operation).
//! 2. **`NESdev` Wiki — VRC3 pinout**, <https://www.nesdev.org/wiki/VRC3_pinout> (revision `12421`; address and data inputs, no reset input).
//! 3. **`NesCartDB` — board `350685`**, <https://nescartdb.com/profile/view/1783> (chip list, RAM sizes, no battery).
//! 4. **`NESdev` Wiki — VRC IRQ**, <https://www.nesdev.org/wiki/VRC_IRQ> (revision `22720`; the related unit of `VRC4`, `VRC6` and `VRC7`).
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above only.
//! No emulator source was opened for this board.

use super::Tier2Board;

impl Tier2Board {
    pub(super) fn write_vrc3(&mut self, addr: u16, value: u8) {
        match addr & 0xf000 {
            reg @ 0x8000..=0xd000 => self.state.irq.write_vrc3(reg, value),
            0xf000 => self.state.regs.prg[0] = value & 7,
            _ => {}
        }
    }
}
