// SPDX-License-Identifier: MPL-2.0
//! Cony / Yoko boards: iNES mapper `83`, submappers `0` to `3`, and `NES 2.0`
//! mapper `264`.
//!
//! # Overview
//!
//! One chip-on-board ASIC switches PRG-ROM and CHR-ROM, sets the mirroring and
//! has a 16-bit IRQ counter and four bytes of RAM. Five circuit boards connect
//! it in different ways. All facts are `single-source` \[1], except where noted.
//!
//! ```text
//! Submapper  PRG-ROM          CHR-ROM                   $6000-$7FFF
//! 0          to 4 MiB         to 256 KiB, 1 KiB banks   PRG-ROM
//! 1          to 4 MiB         to 512 KiB, 2 KiB banks   PRG-ROM
//! 2          4 x 256 KiB      4 x 256 KiB               32 KiB PRG-RAM, 8 KiB banks
//! 3          to 1 MiB, inner  4 x 256 KiB               PRG-ROM
//!            bank 128 KiB
//! 264        to 4 MiB, inner  to 512 KiB, 2 KiB banks   PRG-ROM
//!            bank 128 KiB
//! ```
//!
//! # Register map
//!
//! ```text
//! Address  Mask    Data
//! $8000    $8300   PPPP PPPP  PRG base, 16 KiB (submappers 0 and 1)
//!                  RRQQ PPPP  submapper 2: R = PRG-RAM bank, Q = PRG and CHR A19-A18
//!                  CCPP PPPP  submapper 3: C = CHR A19-A18
//! $8100    $8300   CD6M M.NN  C = count after the next load, D = count down
//!                             6 = PRG-ROM at $6000, M = PRG mode, N = mirroring
//! $8200    $8301   IRQ counter, low byte. Acknowledges the IRQ
//! $8201    $8301   IRQ counter, high byte. Copies C to the count enable
//! $8300+n  $8310   ...P PPPP  8 KiB PRG bank for $8000, $A000, $C000 and $6000
//! $8310+n  $8318   CHR bank for PPU n * $400
//! $8318    $8318   IRQ clock: $00 = CPU M2, $FF = rising edge of PPU A12
//! $5000    $F100   read: ......PP, solder pads
//! $5100+n  $F100   read and write: four bytes of RAM
//! ```
//!
//! Mapper `264` connects CPU A11-A10 to the chip inputs A9-A8. Its registers are
//! at `$8000`, `$8400`, `$8800`, `$8C00`, `$8C10`, `$8C18`, `$5000` and `$5400`.
//!
//! # Behaviour and quirks
//!
//! 1. **PRG modes.** Mode 0 is like `UNROM`: the base bank at `$8000` and the
//!    last bank of the inner block at `$C000`. Mode 1 shows the base bank in both
//!    halves. Modes 2 and 3 use the 8 KiB registers inside the inner block, and
//!    `$E000` shows its last bank. The inner block is 256 KiB, or 128 KiB on
//!    submapper `3` and mapper `264`.
//! 2. **`$6000` window.** Bit `6` shows the PRG-ROM bank of register `$8303`. It
//!    has no effect on submapper `2`, which always shows PRG-RAM there. With the
//!    bit clear the window is open bus (`TopEmu policy`).
//! 3. **Mirroring `NN`:** 0 vertical, 1 horizontal, 2 and 3 one screen, page 0
//!    and 1.
//! 4. **Submapper `1` and mapper `264`** move the CHR address lines by one, so
//!    each bank has 2 KiB. The chip then sees only registers 0, 1, 6 and 7, for
//!    PPU `$0000`, `$0800`, `$1000` and `$1800`.
//! 5. **IRQ.** While counting is enabled and the counter is not zero, each clock
//!    adds or subtracts 1. When that gives zero, counting stops and the IRQ is
//!    raised. A byte write changes the counter directly.
//! 6. **A12 clock.** The chip does not filter the line, so it counts eight times
//!    on a rendered line.
//! 7. **RAM decode.** The page prints the mask of a PRG register for the four
//!    bytes of RAM. TopEmu uses `$F100`, the mask of the solder pads next to them
//!    (`TopEmu policy`).
//! 8. **Solder pads** read as 0 (`TopEmu policy`). Games use them to select a
//!    title or a video standard, and the page gives no common value. An image
//!    does not contain it.
//! 9. **CHR size.** Submapper `0` cannot reach more than 256 KiB, so the loader
//!    refuses a larger CHR-ROM there. A NES 2.0 header must name submapper `1`.
//! 10. **Bank wrap:** a bank above the populated chip wraps (`TopEmu policy`).
//! 11. **Power-on and reset (`TopEmu policy`).** Not documented. All registers
//!     start at 0, which puts the last bank of the first block at `$C000`. A
//!     console reset clears the IRQ unit and keeps the banks and the RAM.
//!
//! Register storage: `select` holds `$8000` and `mode` holds `$8100`. `prg` and
//! `outer` hold `$8300–$8302` and `$8303`. `rom_timer` holds the four bytes of
//! RAM, the first byte lowest.
//!
//! # Known unknowns
//!
//! - `U-3459`: which data bits of `$8318` select the IRQ clock.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 083, <https://www.nesdev.org/wiki/INES_Mapper_083> (revision `24580`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by `claude-opus-5-6` from the reference above only.
//! No emulator source was opened.

use super::{CpuReadResult, KIB, Registers, Tier2Board, vh_screen};

/// `$8100` bits.
const COUNT: u8 = 0x80;
const DOWN: u8 = 0x40;
const LOW_WINDOW: u8 = 0x20;
const UNUSED: u8 = 0x04;

/// Kind of board: the submapper of mapper `83`, or [`MAPPER_264`].
pub(super) const fn kind(mapper: u16, submapper: u8) -> u8 {
    if mapper == 264 { MAPPER_264 } else { submapper }
}

const MAPPER_264: u8 = 4;

/// Largest `(PRG-ROM, CHR-ROM)` that a kind of board can address.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const fn rom_limits(kind: u8) -> (usize, usize) {
    match kind {
        0 => (4096 * KIB, 256 * KIB),
        1 | MAPPER_264 => (4096 * KIB, 512 * KIB),
        _ => (1024 * KIB, 1024 * KIB),
    }
}

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg.iter().all(|&bank| bank <= 31)
        && regs.outer <= 31
        && regs.mode & UNUSED == 0
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.mirroring == vh_screen(regs.mode) as u8
}

impl Tier2Board {
    const fn yoko_kind(&self) -> u8 {
        kind(self.config.mapper, self.config.submapper)
    }

    /// The register address with the chip inputs A9 and A8 in place.
    const fn yoko_register(&self, addr: u16) -> u16 {
        if self.config.mapper == 264 {
            (addr & !0x0300) | ((addr >> 2) & 0x0300)
        } else {
            addr
        }
    }

    pub(super) fn write_yoko(&mut self, addr: u16, value: u8) {
        let addr = self.yoko_register(addr);
        let regs = &mut self.state.regs;
        if addr & 0xf100 == 0x5100 {
            let mut ram = regs.rom_timer.to_le_bytes();
            ram[usize::from(addr & 3)] = value;
            regs.rom_timer = u32::from_le_bytes(ram);
            return;
        }
        match addr & 0x8300 {
            0x8000 => regs.select = value,
            0x8100 => {
                regs.mode = value & !UNUSED;
                self.set_mirroring(vh_screen(value));
            }
            0x8200 => {
                let count = regs.mode & COUNT != 0;
                self.state.irq.write_yoko(addr & 1 != 0, value, count);
            }
            0x8300 => match addr & 0x18 {
                0x10 => regs.chr[usize::from(addr & 7)] = value,
                0x18 => self.state.irq.select_yoko_clock(value != 0),
                _ => match addr & 3 {
                    3 => regs.outer = value & 0x1f,
                    slot => regs.prg[usize::from(slot)] = value & 0x1f,
                },
            },
            _ => {}
        }
    }

    pub(super) fn tick_yoko(&mut self) {
        let down = self.state.regs.mode & DOWN != 0;
        self.state.irq.tick_yoko(down);
    }

    pub(super) fn observe_yoko(&mut self, addr: u16) {
        let down = self.state.regs.mode & DOWN != 0;
        self.state.irq.observe_yoko(addr, down);
    }

    /// Whether PRG-ROM answers at a `$6000–$7FFF` address.
    pub(super) const fn yoko_low_window(&self, addr: u16) -> bool {
        self.config.submapper != 2
            && self.state.regs.mode & LOW_WINDOW != 0
            && matches!(addr, 0x6000..=0x7fff)
    }

    pub(super) fn yoko_prg_offset(&self, addr: u16) -> usize {
        let regs = &self.state.regs;
        // 16 KiB banks of the base register and of one inner block.
        let (base, inner) = match self.yoko_kind() {
            0 | 1 => (usize::from(regs.select), 15),
            MAPPER_264 => (usize::from(regs.select), 7),
            2 => (usize::from(regs.select & 0x3f), 15),
            _ => (usize::from(regs.select & 0x3f), 7),
        };
        let small = |bank: u8| ((base & !inner) * 2) | (usize::from(bank) & (inner * 2 + 1));
        let half = usize::from((addr >> 13) & 1);
        let bank = if addr < 0x8000 {
            small(regs.outer)
        } else {
            match (regs.mode >> 3) & 3 {
                0 if addr >= 0xc000 => (base | inner) * 2 + half,
                0 | 1 => base * 2 + half,
                _ if addr >= 0xe000 => small(0x1f),
                _ => small(regs.prg[usize::from((addr >> 13) & 3)]),
            }
        };
        (bank * 8 * KIB + usize::from(addr & 0x1fff)) % self.prg.len()
    }

    /// CPU windows whose bank the current mode does not switch.
    pub(super) const fn yoko_prg_fixed(&self) -> [bool; 4] {
        match (self.state.regs.mode >> 3) & 3 {
            0 => [false, false, true, true],
            1 => [false; 4],
            _ => [false, false, false, true],
        }
    }

    /// 1 KiB CHR-ROM bank of a pattern-table slot.
    pub(super) fn yoko_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        let outer = match self.yoko_kind() {
            1 | MAPPER_264 => {
                let register = if slot < 4 { slot / 2 } else { slot / 2 + 4 };
                return usize::from(regs.chr[register]) * 2 + slot % 2;
            }
            2 => (regs.select >> 4) & 3,
            3 => regs.select >> 6,
            _ => 0,
        };
        usize::from(outer) * 256 + usize::from(regs.chr[slot])
    }

    /// Offset in the PRG-RAM of submapper `2` for a `$6000–$7FFF` address.
    pub(super) fn yoko_ram_offset(&self, addr: u16) -> usize {
        let bank = usize::from(self.state.regs.select >> 6);
        (bank * 8 * KIB + usize::from(addr & 0x1fff)) % self.config.prg_ram
    }

    /// Solder pads and the four bytes of RAM.
    pub(super) fn yoko_read(&self, addr: u16) -> Option<CpuReadResult> {
        let addr = self.yoko_register(addr);
        match addr & 0xf100 {
            0x5000 => Some(CpuReadResult::Partial { value: 0, mask: 3 }),
            0x5100 => {
                let ram = self.state.regs.rom_timer.to_le_bytes();
                Some(CpuReadResult::Driven(ram[usize::from(addr & 3)]))
            }
            _ => None,
        }
    }
}
