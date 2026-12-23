// SPDX-License-Identifier: MPL-2.0
//! Sunsoft-3 cartridge controller (iNES mapper `67`).
//!
//! # Used in
//!
//! Famicom cartridges that carry the 42-pin Sunsoft-3 ASIC, and one Nintendo Vs.
//! System daughterboard \[1]\[2]. This module covers the Famicom cartridge. The
//! loader refuses Vs. System images before the board is mounted.
//!
//! # Overview
//!
//! The chip banks PRG-ROM and CHR-ROM, routes `CIRAM A10` and holds a 16-bit
//! counter that raises `/IRQ` after a programmed number of CPU cycles.
//! Confidence is `consensus` between \[1], \[2] and \[3] unless a note says
//! otherwise.
//!
//! ```text
//! CPU $6000-$7FFF   open bus (the chip has RAM enables, no board uses them)
//! CPU $8000-$BFFF   16 KiB PRG-ROM, switched
//! CPU $C000-$FFFF   16 KiB PRG-ROM, last bank
//! PPU $0000-$07FF   2 KiB CHR-ROM, bank 0
//! PPU $0800-$0FFF   2 KiB CHR-ROM, bank 1
//! PPU $1000-$17FF   2 KiB CHR-ROM, bank 2
//! PPU $1800-$1FFF   2 KiB CHR-ROM, bank 3
//! ```
//!
//! Capacity is 256 KiB of PRG-ROM (four bank bits) and 128 KiB of CHR-ROM (six
//! bank pins, `CHR A11-A16`) \[1]\[2].
//!
//! # Register map
//!
//! All registers are write-only. The chip decodes `A14-A11` below `/ROMSEL`.
//!
//! ```text
//! Address  Mask   Data       Function
//! $8000    $8800  ........   Acknowledge the IRQ (any data)
//! $8800    $F800  ..CCCCCC   CHR bank 0
//! $9800    $F800  ..CCCCCC   CHR bank 1
//! $A800    $F800  ..CCCCCC   CHR bank 2
//! $B800    $F800  ..CCCCCC   CHR bank 3
//! $C800    $F800  DDDDDDDD   IRQ counter: high byte, then low byte
//! $D800    $F800  ...E....   1 = count, 0 = pause; selects the high byte
//! $E800    $F800  ......MM   0 = vertical, 1 = horizontal, 2 = CIRAM page 0,
//!                            3 = CIRAM page 1
//! $F800    $F800  ...XPPPP   P = PRG bank; X = level of an unused output pin
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Acknowledge decode.** The mask `$8800` leaves `A14-A12` open, so a write
//!    to the lower 2 KiB of any 4 KiB block from `$8000` to `$FFFF` acknowledges.
//!    `hw-measured` \[3], which lists the eight mirrors.
//! 2. **Counter load.** The two writes to `$C800` go directly to the live
//!    counter. There is no reload latch \[1]. The write that follows the low byte
//!    loads the high byte again.
//! 3. **Counter control.** Every write to `$D800` copies bit 4 to the enable
//!    latch and makes the next `$C800` write load the high byte \[1].
//! 4. **Counting.** While enabled, the counter decreases by one per CPU cycle.
//!    On the step from `$0000` to `$FFFF` the chip raises `/IRQ` and clears its
//!    own enable latch \[1]. A counter loaded with `N` therefore raises the IRQ on
//!    cycle `N + 1`, once. The counter stays at `$FFFF`.
//! 5. **No acknowledge from the IRQ registers.** Writes to `$C800` and `$D800`
//!    leave a raised `/IRQ` alone. `hw-measured` \[3].
//! 6. **Clock phase.** Both `M2` and its delayed copy must be high to write a
//!    register or to count, `hw-measured` \[3]. The rising edge of the combined
//!    signal clocks the counter, `single-source` \[2]. The
//!    machine ticks the board at the end of a CPU cycle, after the write of that
//!    cycle, which stands for the rising edge of the next cycle. Which cycle
//!    counts first after a write is `U-3469`.
//! 7. **External IRQ input.** Pin 41 can also raise `/IRQ` while counting is
//!    enabled. It has a pull-up and no known board connects it \[2]\[3], so it is
//!    not implemented.
//! 8. **`$F800` bit 4.** The latch only drives pin 22, which no known board
//!    connects \[1]\[2]. It has no effect here and is not stored. Images above
//!    256 KiB of PRG-ROM, which would need that pin, are refused.
//! 9. **PRG-RAM.** Pins 31 and 32 decode `$6000-$7FFF`, but no known board fits a
//!    RAM \[1]\[2]. The loader refuses a header that declares one, and the window
//!    reads as open bus (`TopEmu` policy).
//! 10. **Bus conflicts.** None: `/ROMSEL` and `R/W` gate the PRG-ROM enable
//!     \[1]\[3].
//! 11. **Bank wrap.** A bank number above the populated ROM wraps to its size
//!     (`TopEmu` policy, from the unconnected upper address pins).
//! 12. **Power-on.** Bank latches, mirroring bits, counter, enable latch and byte
//!     select start at zero. A console reset keeps the bank latches and the
//!     mirroring, and clears the IRQ state (`TopEmu` policy, `U-3468`).
//!
//! # State
//!
//! | Latch | Field |
//! | --- | --- |
//! | PRG bank | `Registers::prg[0]` (0 to 15) |
//! | CHR banks 0 to 3 | `Registers::chr[0..4]` (0 to 63) |
//! | Mirroring | `Registers::mirroring` |
//! | IRQ counter | `Irq::counter` |
//! | Enable latch, raised IRQ | `Irq::flags` bits 0 and 1 |
//! | Next `$C800` write loads the low byte | `Irq::width` bit 0 |
//!
//! # Known unknowns
//!
//! - `U-3468` (`docs/unknowns/U-3468-nes-sunsoft-3-power-on-and-reset-state.md`):
//!   register and IRQ state after power-on and after a console reset.
//! - `U-3469` (`docs/unknowns/U-3469-nes-sunsoft-3-irq-first-counted-cycle.md`):
//!   first cycle that counts after a write to `$C800` or `$D800`.
//!
//! # References
//!
//! 1. **`NESdev` Wiki, iNES Mapper 067**, <https://www.nesdev.org/wiki/INES_Mapper_067>,
//!    revision `23676` (banks, register masks, IRQ operation).
//! 2. **`NESdev` Wiki, Sunsoft 3 pinout**, <https://www.nesdev.org/wiki/Sunsoft_3_pinout>,
//!    revision `24294` (pins, unconnected outputs, counter clock).
//! 3. **krzysiobal and lidnariq, "Sunsoft 3 testing"**, `NESdev` forums, February 2020,
//!    <https://forums.nesdev.org/viewtopic.php?t=19759> (measurements on a chip from a
//!    retail cartridge).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the three public documents
//! above. No emulator source was opened for this board.

use super::{Mirroring, Registers, Tier2Board, vh_screen};

impl Registers {
    /// Whether the chip can reach these latch values. The caller checks the
    /// mirroring value.
    pub(super) fn valid_sunsoft3(self) -> bool {
        let mut cold = Self::cold(Mirroring::Vertical);
        cold.prg[0] = self.prg[0];
        cold.chr[..4].copy_from_slice(&self.chr[..4]);
        cold.mirroring = self.mirroring;
        self == cold && self.prg[0] <= 15 && self.chr[..4].iter().all(|&bank| bank <= 0x3f)
    }
}

impl Tier2Board {
    pub(super) fn write_sunsoft3(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        let regs = &mut self.state.regs;
        match addr & 0xf800 {
            0x8800 | 0x9800 | 0xa800 | 0xb800 => {
                regs.chr[usize::from((addr >> 12) & 3)] = value & 0x3f;
            }
            0xe800 => self.set_mirroring(vh_screen(value)),
            0xf800 => regs.prg[0] = value & 15,
            reg => self.state.irq.write_sunsoft3(reg, value),
        }
    }
}
