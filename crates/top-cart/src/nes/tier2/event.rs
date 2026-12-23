// SPDX-License-Identifier: MPL-2.0
//! `NES-EVENT` competition cartridge, iNES mapper 105.
//!
//! # Used in
//!
//! One Nintendo competition cartridge of 1990 \[1]. Its board holds an `MMC1`,
//! two 128 KiB PRG EPROMs, 8 KiB of CHR-RAM, 8 KiB of work RAM, a counter made
//! of three `74HC4040` chips, a `74HC30` NAND gate, a `74HC74` flip-flop and
//! four DIP switches \[1]\[2].
//!
//! # Overview
//!
//! The `MMC1` receives the serial writes of an ordinary `SxROM` board, but its
//! CHR bank lines do not reach the CHR-RAM. They select a PRG chip, select a
//! 32 KiB bank of the first chip, and hold the counter in reset. The counter
//! raises an IRQ when the time of the competition is over \[1]\[2].
//!
//! # Register map
//!
//! Five serial writes to `$8000–$FFFF` load one register. Address bits 14 and
//! 13 of the fifth write select it \[3].
//!
//! ```text
//! $8000-$9FFF  ...C PPMM   C unused CHR mode, PP PRG mode, MM nametables
//! $A000-$BFFF  ...I OAA-   I timer reset, O PRG chip, AA 32 KiB bank of chip 0
//! $C000-$DFFF  ...- ----   no function on this board (U-3475)
//! $E000-$FFFF  ...W BBBB   W work RAM disable, BBBB 16 KiB bank of chip 1
//! $6000-$7FFF              8 KiB work RAM, open bus while W is 1
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Serial port (`consensus` \[1]\[3]).** Bit 0 enters the shift register,
//!    least significant bit first. A write with bit 7 set empties it and sets
//!    PRG mode 3. A write in the CPU cycle after another ROM-space write is
//!    ignored, but its bit 7 is not. This is the policy of `mmc1.rs`
//!    ([U-1140](../../../../../docs/unknowns/U-1140-nes-mmc1-consecutive-write-reset-and-surom-chr-a16.md)).
//! 2. **PRG lock (`consensus` \[1]\[2]).** At power-on the first 32 KiB of the
//!    first chip fill `$8000–$FFFF`, whatever the registers hold. A 0 and then
//!    a 1 in bit `I` clocks the flip-flop that ends the lock. Only the change
//!    from 0 to 1 has this effect.
//! 3. **First chip, `O` = 0 (`consensus` \[1]\[2]).** `AA` selects a 32 KiB bank.
//!    The PRG mode and `BBBB` have no effect
//!    ([U-3475](../../../../../docs/unknowns/U-3475-nes-event-connected-mmc1-pins.md)).
//! 4. **Second chip, `O` = 1 (`consensus` \[1]\[2]).** The `MMC1` modes apply inside
//!    this chip. Modes 0 and 1 switch 32 KiB and ignore the low bank bit. Mode 2
//!    fixes the first 16 KiB at `$8000`. Mode 3 fixes the last 16 KiB at `$C000`.
//!    The chip has eight banks, so the top bit of `BBBB` has no effect.
//! 5. **Nametables (`consensus` \[1]\[3]).** `MM` = 0 and 1 select one page, 2 is
//!    vertical mirroring, 3 is horizontal mirroring.
//! 6. **CHR (`consensus` \[1]\[2]).** 8 KiB of RAM with no banks. The bit that
//!    usually selects a 4 KiB half is not used.
//! 7. **Timer (`consensus` \[1]\[2]).** A 30-bit counter counts up once per M2
//!    cycle while `I` is 0. While `I` is 1 it stays at 0 and there is no
//!    request. The lock does not stop the counter.
//! 8. **Time limit (`consensus` \[1]\[2]).** The NAND gate sees counter bit 29 and
//!    the bits 28 to 25 whose DIP switch is closed. The IRQ starts when all of
//!    them are 1. The wiki page also describes the switches as part of the start
//!    value of the counter; the `74HC4040` has no load input, so this file follows
//!    the gate. Both descriptions give 5 to 10 minutes.
//! 9. **Switch setting (`TopEmu policy`).** Only the switch of bit 27 is closed.
//!    The notes on the wiki page give this as the setting of the official event
//!    (`single-source` \[1]). The IRQ then comes after `$2800_0000` cycles, or
//!    6.25 minutes on an NTSC console, which agrees with the measured table of
//!    \[2]. There is no user setting.
//! 10. **Request (`single-source` \[1]).** The request stays until software sets
//!     `I`. Whether the board latches it is not documented
//!     ([U-3474](../../../../../docs/unknowns/U-3474-nes-event-irq-latch.md)).
//! 11. **Reset.** The lock returns at every reset (`single-source` \[1]). The
//!     lockout chip's reset line initializes part of the board (`single-source`
//!     \[2]). The `MMC1` registers, the work RAM and the CHR-RAM keep their
//!     contents (`TopEmu policy`, as for `mmc1.rs`). The counter and the request
//!     clear, as on the other tier-2 boards. The exact set is not documented
//!     ([U-3476](../../../../../docs/unknowns/U-3476-nes-event-reset-line.md)).
//! 12. **Power-on (`TopEmu policy`).** PRG mode 3, work RAM disabled and one-screen
//!     nametables, as for `mmc1.rs`. `I` starts at 1, so the counter does not run
//!     and software must write the documented 0 before the 1.
//! 13. **Capacity and bus conflicts (`consensus` \[1]).** 256 KiB PRG-ROM, 8 KiB
//!     CHR-RAM, up to 8 KiB work RAM. No bus conflicts.
//!
//! # State
//!
//! The board uses the shared `Registers`: `select` is the shift register, `mode`
//! the register at `$8000`, `chr[0]` and `chr[1]` the ones at `$A000` and `$C000`,
//! `prg[0]` the one at `$E000`, `outer` the unlocked flag, `rom_timer` the
//! counter. `prg[1]` counts the M2 cycles in which the write filter is active.
//! `Irq` holds only the request.
//!
//! # Known unknowns
//!
//! - [U-3474](../../../../../docs/unknowns/U-3474-nes-event-irq-latch.md): the request after the counter leaves its final value.
//! - [U-3475](../../../../../docs/unknowns/U-3475-nes-event-connected-mmc1-pins.md): `MMC1` pins that still have a connection.
//! - [U-3476](../../../../../docs/unknowns/U-3476-nes-event-reset-line.md): what the reset line initializes.
//!
//! Mapper 555, the 1991 event cartridge, is not implemented: its public page \[4]
//! names the cartridge and gives no register.
//!
//! # References
//!
//! 1. `NESdev` Wiki, `NES-EVENT`, <https://www.nesdev.org/wiki/NES-EVENT>
//!    (revision `23388`; `INES_Mapper_105`, revision `20170`, redirects to it).
//! 2. Kevin Horton, `NES-EVENT` board study,
//!    <http://kevtris.org/mappers/nes_custom/NES_EVENT.html>.
//! 3. `NESdev` Wiki, `MMC1`, <https://www.nesdev.org/wiki/MMC1> (revision `24550`).
//! 4. `NESdev` Wiki, NES 2.0 Mapper 555,
//!    <https://www.nesdev.org/wiki/NES_2.0_Mapper_555> (revision `8198`).
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above only.
//! No emulator source was opened for this board.

use super::{Registers, Tier2Board, irq::Irq, vh_screen};

/// Shift register with only its marker bit.
pub(super) const SERIAL_EMPTY: u8 = 0x10;
/// Control bits of PRG mode 3.
pub(super) const PRG_MODE_3: u8 = 0x0c;
/// `$E000` bit that disconnects the work RAM.
pub(super) const WRAM_DISABLE: u8 = 0x10;
/// `$A000` bit that holds the counter at zero.
pub(super) const TIMER_RESET: u8 = 0x10;

const SECOND_CHIP: u8 = 0x08;
const REGISTER_MAX: u8 = 0x1f;
const TIMER_MASK: u32 = (1 << 30) - 1;
/// Counter bit 29, and bit 27 for the closed switch of the official event.
const TIMER_MATCH: u32 = (1 << 29) | (1 << 27);
/// M2 ticks before the serial port accepts a data bit again.
const WRITE_FILTER: u8 = 2;

const fn expired(timer: u32) -> bool {
    timer & TIMER_MATCH == TIMER_MATCH
}

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg[0] <= REGISTER_MAX
        && regs.prg[1] <= WRITE_FILTER
        && regs.prg[2] == 0
        && regs.chr[..2].iter().all(|&value| value <= REGISTER_MAX)
        && regs.chr[2..].iter().all(|&value| value == 0)
        && (1..=REGISTER_MAX).contains(&regs.select)
        && regs.outer <= 1
        && regs.mode <= REGISTER_MAX
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.mirroring == vh_screen(regs.mode ^ 2) as u8
        && regs.rom_timer <= TIMER_MASK
        && (regs.chr[0] & TIMER_RESET == 0 || regs.rom_timer == 0)
}

/// Whether the request agrees with the timer that produced it.
pub(super) const fn request_valid(regs: &Registers, irq: Irq) -> bool {
    if irq.pending() {
        regs.chr[0] & TIMER_RESET == 0
    } else {
        !expired(regs.rom_timer)
    }
}

/// CPU windows whose bank the current mode does not switch.
pub(super) const fn prg_fixed(regs: &Registers) -> [bool; 4] {
    if regs.outer == 0 {
        [true; 4]
    } else if regs.chr[0] & SECOND_CHIP == 0 {
        [false; 4]
    } else {
        match regs.mode & PRG_MODE_3 {
            0x08 => [true, true, false, false],
            PRG_MODE_3 => [false, false, true, true],
            _ => [false; 4],
        }
    }
}

impl Tier2Board {
    pub(super) fn write_event(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        let regs = &mut self.state.regs;
        let adjacent = core::mem::replace(&mut regs.prg[1], WRITE_FILTER) != 0;
        if value & 0x80 != 0 {
            regs.select = SERIAL_EMPTY;
            regs.mode |= PRG_MODE_3;
        } else if !adjacent {
            let complete = regs.select & 1 != 0;
            let data = (regs.select >> 1) | ((value & 1) << 4);
            if complete {
                regs.select = SERIAL_EMPTY;
                self.load_event_register(addr, data);
            } else {
                regs.select = data;
            }
        }
    }

    fn load_event_register(&mut self, addr: u16, data: u8) {
        let regs = &mut self.state.regs;
        match (addr >> 13) & 3 {
            0 => {
                regs.mode = data;
                self.set_mirroring(vh_screen(data ^ 2));
            }
            1 => {
                if data & TIMER_RESET != 0 {
                    if regs.chr[0] & TIMER_RESET == 0 {
                        regs.outer = 1;
                    }
                    regs.rom_timer = 0;
                    self.state.irq.set_event(false);
                }
                regs.chr[0] = data;
            }
            2 => regs.chr[1] = data,
            _ => regs.prg[0] = data,
        }
    }

    pub(super) fn tick_event(&mut self) {
        let regs = &mut self.state.regs;
        regs.prg[1] = regs.prg[1].saturating_sub(1);
        if regs.chr[0] & TIMER_RESET == 0 {
            regs.rom_timer = (regs.rom_timer + 1) & TIMER_MASK;
            if expired(regs.rom_timer) {
                self.state.irq.set_event(true);
            }
        }
    }

    /// 16 KiB PRG bank of one half of ROM space. The second chip follows the
    /// first one in the image.
    pub(super) fn event_prg_bank(&self, upper: bool) -> usize {
        let regs = &self.state.regs;
        let half = usize::from(upper);
        if regs.outer == 0 {
            return half;
        }
        if regs.chr[0] & SECOND_CHIP == 0 {
            return usize::from(regs.chr[0] & 6) + half;
        }
        let bank = usize::from(regs.prg[0] & 7);
        8 + match (regs.mode & PRG_MODE_3, upper) {
            (0x08, false) => 0,
            (PRG_MODE_3, true) => 7,
            (0x08 | PRG_MODE_3, _) => bank,
            _ => (bank & 6) + half,
        }
    }
}
