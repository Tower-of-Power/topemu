// SPDX-License-Identifier: MPL-2.0
//! Taito `X1-017` cartridge board (`NES 2.0` mapper `552`).
//!
//! # Overview
//!
//! The `X1-017` is a 64-pin Taito `ASIC` with PRG and CHR banking, switchable
//! mirroring, 5 KiB of internal battery-backed RAM and an M2 interrupt
//! counter \[1]\[2]. There are no bus conflicts, because every register is below
//! `$8000` \[1].
//!
//! Mapper `552` describes the chip with its real PRG address pins. iNES mapper
//! `82` describes the same chip with the bank bits in the order that was
//! assumed before 2020 \[1]\[4]. The loader refuses mapper `82`.
//!
//! # CPU and PPU maps
//!
//! ```text
//! CPU $6000-$67FF  internal RAM region 0 (2 KiB)
//! CPU $6800-$6FFF  internal RAM region 1 (2 KiB)
//! CPU $7000-$73FF  internal RAM region 2 (1 KiB)
//! CPU $7EF0-$7EFF  registers, write only
//! CPU $8000-$DFFF  three switchable 8 KiB PRG-ROM banks
//! CPU $E000-$FFFF  last 8 KiB PRG-ROM bank
//! PPU $0000-$0FFF  two 2 KiB CHR-ROM banks   ($1000-$1FFF when inverted)
//! PPU $1000-$1FFF  four 1 KiB CHR-ROM banks  ($0000-$0FFF when inverted)
//! ```
//!
//! # Register map
//!
//! ```text
//! $7EF0/1  D7:1   2 KiB CHR bank, in 1 KiB units; D0 is ignored
//! $7EF2-5  D7:0   1 KiB CHR bank
//! $7EF6    D0     CIRAM A10 = PPU A11 (0) or PPU A10 (1)
//!          D1     invert CHR A12
//! $7EF7    D7:0   $CA enables RAM region 0, any other value disables it
//! $7EF8    D7:0   $69 enables RAM region 1, any other value disables it
//! $7EF9    D7:0   $84 enables RAM region 2, any other value disables it
//! $7EFA-C  D5:0   PRG bank at $8000, $A000, $C000: D5 = A13 ... D0 = A18
//! $7EFD    D7:0   interrupt reload value L
//! $7EFE    D0     1: count; 0: stop, and load the counter
//!          D1     connect the interrupt flag to /IRQ
//!          D2     must be 0 for the counter to run
//! $7EFF    any    clear the interrupt flag, and load the counter
//! ```
//!
//! # Behaviour
//!
//! 1. **PRG banks** (`consensus` \[1]\[2]\[4]). The six bank bits are connected
//!    in reverse: `D5` drives PRG `A13` and `D0` drives PRG `A18`. `D7` and
//!    `D6` are not connected. This gives 512 KiB. `$E000` always selects the
//!    last bank. A bank number past the end of a smaller ROM wraps
//!    (`TopEmu policy`).
//! 2. **CHR banks** (`consensus` \[1]). `D0` of `$7EF0` and `$7EF1` is ignored.
//!    `$7EF6.D1` exchanges the two pattern tables. The chip addresses 256 KiB.
//! 3. **Mirroring** (`consensus` \[1]). `$7EF6.D0 = 0` gives horizontal
//!    mirroring, `1` gives vertical mirroring.
//! 4. **Register decode.** The RAM enable registers are fully decoded, with no
//!    mirrors in `$7800-$7FFF` (`hw-measured` \[3]). The other registers are
//!    taken to decode in the same way (`single-source` \[1]).
//! 5. **RAM protection** (`consensus` \[1]\[3]). A disabled region ignores
//!    writes and reads as `0`.
//! 6. **No open bus** (`hw-measured` \[3]). The chip pulls the CPU data bus
//!    down strongly. Reads of `$4020-$5FFF`, of `$7400-$7FFF` (registers
//!    included) and of disabled RAM return `0`.
//! 7. **Interrupt counter** (`hw-measured` \[3]). The counter goes down by one
//!    on each CPU cycle while `$7EFE.D0 = 1`. When it reaches zero it sets the
//!    interrupt flag. `/IRQ` is low while the flag and `$7EFE.D1` are both set,
//!    so `D1` can release and assert the line again without an acknowledge.
//!    The reload value depends on the register:
//!
//!    | Write | `L = 0` | `L > 0` |
//!    | --- | --- | --- |
//!    | `$7EFE` with `D0 = 0` | 17 | `(L + 2) * 16` |
//!    | `$7EFF` | 1 | `(L + 1) * 16` |
//!
//!    The longest delay is `(255 + 2) * 16 = 4112` cycles. A write to `$7EFD`
//!    does not change the counter.
//! 8. **Counter at zero** (`TopEmu policy`). The counter stays at zero until
//!    the next load. Software cannot see the difference: only `$7EFF` clears
//!    the flag, and it also loads the counter.
//! 9. **Cycle of the write** (`TopEmu policy`). The CPU cycle that writes a
//!    register is the first cycle that the new value counts, as on the other
//!    M2 counters of this module.
//!
//! # Memory size in the header
//!
//! The RAM is inside the chip, so every board has 5 KiB. `NES 2.0` states RAM as
//! `64 << n` bytes and cannot express 5 KiB \[5]. The loader accepts these
//! forms (`TopEmu policy`):
//!
//! - 8 KiB, the smallest size that can hold the RAM, in the volatile or in the
//!   battery-backed field;
//! - no RAM in both fields: the battery flag then selects the kind of RAM;
//! - exactly 5 KiB from an explicit setting or a correction.
//!
//! Each one mounts 5 KiB and gives a save file of 5120 bytes. Any other size,
//! or a size in both fields, is refused. The UNIF name `TAITO-X1-017` is not
//! mapped: it does not say which PRG bank order the dump uses.
//!
//! # Where the latches are
//!
//! - `Registers::prg`: `$7EFA-$7EFC`, stored as bank numbers in ROM order.
//! - `Registers::chr[0..6]`: `$7EF0-$7EF5`; `D0` of the first two is cleared.
//! - `Registers::mode`: `$7EF6.D1`. `Registers::mirroring`: `$7EF6.D0`.
//! - `Registers::ram_control`: bit `n` is set while RAM region `n` is enabled.
//! - `Irq::latch`: `$7EFD`. `Irq::counter`: CPU cycles that remain.
//! - `Irq::width`: `$7EFE.D2:0` in bits 2 to 0, the interrupt flag in bit 3.
//! - `Irq::flags`: `ENABLED` while the counter runs and `PENDING` while `/IRQ`
//!   is low. Both follow from `Irq::width`.
//!
//! # Known unknowns
//!
//! - `U-3471`: the function of `$7EFE.D2`. Here it only stops the counter.
//! - `U-3472`: whether the first byte of each 1 KiB of RAM is writable in a
//!   console. Here all 5120 bytes are normal RAM.
//! - `U-3473`: the registers at power-on and after a console reset. Here
//!   power-on clears them all, and a reset clears only the interrupt unit.
//!
//! Not modelled: the pull-downs also act on reads of `$4000-$401F` \[1]. The
//! console answers those addresses and keeps its normal open-bus value.
//!
//! # References
//!
//! 1. `NESdev` wiki, "Taito X1-017", revision `24125`:
//!    <https://www.nesdev.org/wiki/Taito_X1-017>. The pages "`INES Mapper 082`"
//!    (revision `4584`) and "`NES 2.0 Mapper 552`" (revision `8190`) redirect
//!    to it.
//! 2. `NESdev` wiki, "Taito X1-017 pinout", revision `11701`:
//!    <https://www.nesdev.org/wiki/Taito_X1-017_pinout>.
//! 3. krzysiobal, measurements on an `X1-017` dated `8932KX`, `NESdev` forum,
//!    2020: <https://forums.nesdev.org/viewtopic.php?t=19724>, posts `246571`
//!    (reads, decode, PRG pins), `246602` (interrupt) and `246687` (RAM).
//! 4. The same topic, posts `246582` to `246616`: PRG pin order and the choice
//!    of a new mapper number.
//! 5. `NESdev` wiki, "NES 2.0", revision `24719`, "PRG-(NV)RAM/EEPROM":
//!    <https://www.nesdev.org/wiki/NES_2.0>.
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the public documents above
//! only. No emulator source was opened. Post `246629` of topic \[3] quotes a
//! one-line bank expression from an emulator author. It was not used: the bank
//! order comes from the pin tables in \[1] and \[2].

use super::{Mirroring, Registers, Tier2Board, hv, paired_chr_bank};

/// First CPU address after the internal RAM.
pub(super) const RAM_END: u16 = 0x7400;

impl Registers {
    /// Values that the `X1-017` can reach. Every unused field stays cold.
    pub(super) fn valid_x1_017(self) -> bool {
        self.prg.iter().all(|&bank| bank <= 63)
            && self.chr[..2].iter().all(|bank| bank & 1 == 0)
            && self.chr[6..] == [0; 2]
            && self.select == 0
            && self.outer == 0
            && self.mode <= 1
            && self.ram_control <= 7
            && self.nametables == [0; 2]
            && self.rom_timer == 0
            && (self.mirroring == Mirroring::Horizontal as u8
                || self.mirroring == Mirroring::Vertical as u8)
    }
}

impl Tier2Board {
    pub(super) fn write_x1_017(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr {
            0x7ef0 | 0x7ef1 => regs.chr[usize::from(addr & 1)] = value & 0xfe,
            0x7ef2..=0x7ef5 => regs.chr[usize::from(addr & 7)] = value,
            0x7ef6 => {
                regs.mode = (value >> 1) & 1;
                self.set_mirroring(hv(value & 1 == 0));
            }
            0x7ef7 => self.unlock_x1_017_ram(0, value == 0xca),
            0x7ef8 => self.unlock_x1_017_ram(1, value == 0x69),
            0x7ef9 => self.unlock_x1_017_ram(2, value == 0x84),
            0x7efa..=0x7efc => {
                regs.prg[usize::from(addr - 0x7efa)] = (value & 0x3f).reverse_bits() >> 2;
            }
            0x7efd..=0x7eff => self.state.irq.write_x1_017(addr, value),
            _ => {}
        }
    }

    fn unlock_x1_017_ram(&mut self, region: u8, enable: bool) {
        let control = &mut self.state.regs.ram_control;
        *control = (*control & !(1 << region)) | (u8::from(enable) << region);
    }

    pub(super) const fn x1_017_ram_enabled(&self, addr: u16) -> bool {
        let region = match addr {
            0x6000..=0x67ff => 1,
            0x6800..=0x6fff => 2,
            0x7000..RAM_END => 4,
            _ => 0,
        };
        self.state.regs.ram_control & region != 0
    }

    pub(super) fn x1_017_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        paired_chr_bank(regs.chr, slot ^ (usize::from(regs.mode) << 2))
    }
}
