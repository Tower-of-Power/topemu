// SPDX-License-Identifier: MPL-2.0
//! Gouder Huang-1 and Huang-2, Flying Star BMW8544 and EJ-006-1
//!
//! ## Used in
//!
//! Six unlicensed Famicom board variants. Populations in KiB from \[1].
//! None has work RAM, pattern RAM or a battery.
//!
//! ```text
//! Mapper    Board                 PRG ROM / CHR ROM
//!  14.0     SL-1632               256/512
//! 116.0     SOMARI-P, Huang-1 W   128/256, 128/512, 256/256
//! 116.1     SOMARI-P, Huang-1 P   256/256
//! 116.2     SOMARI-P, Huang-2     128/128
//! 292.0     BMW8544               128/512
//!  91.1     EJ-006-1              128/512
//! ```
//!
//! ## Overview
//!
//! All six switch 8 KiB PRG windows. A PAL selects independent controllers
//! on Gouder boards. Flying Star adds read strobes to an MMC3. EJ-006-1
//! replaces the A12 interrupt circuit of mapper 91.0 with an M2 divider.
//! Register evidence is single-source (`NESdev`) unless marked as a model
//! choice. No bus conflicts or expansion audio are assumed.
//!
//! ## Register map
//!
//! ```text
//! CPU port      mask    access  function
//! 14  $A131     FFFF    W       D1 MMC3 enable, D3/5/7 pattern region
//! 116 $4100     E100    W       D2 CHR A18, D1:0 VRC2/MMC3/MMC1/MMC1
//! VRC2b         F000    W       $8000/$A000 PRG, $9000 H/V (14 exact)
//!               F003    W       $B000-$E003 CHR nibbles by group, A1, A0
//!               F000    RW      $6000 D0 latch
//! MMC1          E000    W       $8000 control, $A000/$C000 CHR, $E000 PRG
//! MMC3          E001    W       $8000/1 bank select/data, $A000/1 H/V/RAM,
//!                               $C000/1 IRQ latch/reload, $E000/1 off/on
//! 292 $0000     0000    W       sample CPU D7:0 on every write
//!     $6000     E000    W/R     select with D5 / copy write sample
//! 91.1          F007    W       $6000-3 CHR, $6004/5 H/V, $6006/7 count L/H,
//!                               $7000/1 PRG, $7006/7 stop/start
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. On 116 the PAL starts in MMC3 mode. Selecting a controller connects
//!    its bank outputs, mirroring and IRQ without overwriting the others.
//!    The W PAL resets the serial port on selection of MMC1. The P PAL
//!    preserves it. Model Huang-2 as retaining it too. The reset-driven
//!    multicart (116.3) stays separate \[2]. On 14 start in VRC2 mode,
//!    and use the exact supervisor address. Its write also reaches the
//!    outgoing MMC3 RAM control. Only VRC2 sets mirroring on 14. Assume
//!    these three VRC2 PRG and mirroring ports have no aliases on 14,
//!    unlike 116 (disputed, \[3]). CHR A18 on 14 takes D3 for $0000-0FFF,
//!    D5 for $1000-17FF and D7 for $1800-1FFF after bank inversion.
//! 2. `VRC2b` \[4] fixes the last 16 KiB, uses two five-bit PRG selectors
//!    and eight 1 KiB CHR selectors (A1 chooses the slot, A0 the nibble).
//!    Initialise CHR to $FF per \[2]. Model the unpopulated RAM window
//!    with the one-bit latch of \[4], driving only D0 at $6000-6FFF.
//! 3. MMC1 \[5] shifts D0 low bit first. The fifth address commits.
//!    Reject adjacent serial data strobes, but always accept D7 reset
//!    (empty shifter, PRG mode 3). Control D1:0 selects low/high/V/H.
//!    D3:2 selects an aligned 32 KiB pair, first bank fixed or last
//!    bank fixed. Huang-2 counts PRG in 8 KiB units \[2]. Interpret
//!    this as D4:1 driving the 16 KiB selector. D4 of control separates
//!    the two 4 KiB CHR banks, otherwise use an even pair from CHR0.
//! 4. Standard MMC3 \[6] exchanges R6 with the penultimate PRG bank,
//!    fixes the last bank and swaps the paired and single CHR halves.
//!    A12 rises after three low M2 edges reload or decrement. An enabled
//!    zero asserts IRQ. Freeze the counter and disconnect the request
//!    outside MMC3 mode (model choice based on \[2]).
//! 5. BMW8544 \[7] retains MMC3 PRG and IRQ. With RAM enabled, reads
//!    anywhere at $6000-7FFF transfer the last CPU write (even zero page)
//!    to the selected latch. Treat the bus as undriven. Apply RAM write
//!    protection to index writes only. Ignore the unconfirmed D7:6 modes.
//!    Below $1000 take A10 directly from the PPU. XOR CHR A18:11 with
//!    latch 0 below $0800. From $0800 use latch 1 D6 for A18. Above
//!    $0FFF latch 1 D5:0 selects a 4 KiB bank in the first 256 KiB.
//! 6. EJ-006-1 \[8] uses the inner banks of 91.0 without its outer latch.
//!    Writes to $6004/5 select horizontal/vertical mirroring by address.
//!    Start reloads a 16-bit count and clears the divider. Subtract five
//!    every fourth M2. Model crossing zero as a one-shot request. Stop
//!    and start acknowledge it. Ignore A12.
//! 7. Console reset clears IRQ and serial write timing, retaining banks,
//!    supervisor and serial contents (policy). No extra state fields.
//!    On Gouder, `prg[0..2]` and `chr` hold VRC2 banks, `ram_control` the D0
//!    latch, mode the PAL, outer the serial control, select the shifter,
//!    `prg[2]` and nametables the serial banks, `rom_timer` the M2 holdoff.
//!    On 292 use select, outer and `chr[0..2]` for index, sample and data.
//!
//! ## Known unknowns
//!
//! U-3911 records PAL decode, power-up, transfer gates and timer phase.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob 6984216187b7e7aa7d903f9a177645dcbf402b1f, `nes20db.xml:21132-21147`,
//! 21390-21397,21631-21638,22112-22127,22289-22296,22814-22821,23083-23090.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] iNES 116, rev 22958, `mapper__ines-mapper-116.html:24-57`.
//!
//! \[3] iNES 014, rev 19503, `mapper__ines-mapper-014.html:24-38`.
//!
//! \[4] VRC2 and VRC4, rev 24169, `mapper__vrc2-and-vrc4.html:253-259`,
//! 339-378,411-435,441-506. Shared pin model in `crates/top-cart/src/nes/vrc24.rs:18-28`.
//!
//! \[5] MMC1, rev 24550, `mapper__mmc1.html:129-135,172-180,189-248`.
//!
//! \[6] MMC3, rev 24445, `mapper__mmc3.html:148-233,286-351`.
//!
//! \[7] NES 2.0 292, rev 22336, `mapper__nes-2-0-mapper-292.html:24-106`.
//!
//! \[8] iNES 091, rev 22474, `mapper__ines-mapper-091.html:50-104`.

use super::{Mirroring, Registers, Tier2Board, Tier2State, event, hv, vh_screen};

const VRC2: u8 = 0;
const MMC3: u8 = 1;
const MMC1: u8 = 2;

impl Registers {
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(super) fn power_huang(&mut self, mapper: u16) {
        self.chr.fill(0xff);
        if mapper == 116 {
            self.mode = MMC3;
            self.outer = event::PRG_MODE_3;
            self.select = event::SERIAL_EMPTY;
        }
    }

    pub(super) fn valid_huang(self, mapper: u16) -> bool {
        if self.prg.iter().any(|&v| v > 31)
            || self.ram_control > 1
            || self.mirroring > Mirroring::Vertical as u8
        {
            return false;
        }
        if mapper == 14 {
            self.mode & !0xaa == 0
                && self.outer == 0
                && self.select == 0
                && self.prg[2] == 0
                && self.nametables == [0; 2]
                && self.rom_timer == 0
        } else {
            self.mode <= 6
                && self.mode & 3 != 3
                && self.outer <= 31
                && (1..=31).contains(&self.select)
                && self.nametables.iter().all(|&v| v <= 31)
                && self.rom_timer <= 2
        }
    }

    pub(super) fn valid_bmw(self) -> bool {
        let rest = Self {
            select: 0,
            outer: 0,
            chr: [0; 8],
            ..self
        };
        self.select <= 1
            && self.chr[1] <= 0x7f
            && self.chr[2..] == [0; 6]
            && rest == Self::cold(Mirroring::Horizontal)
    }

    fn reset_serial(&mut self) {
        self.select = event::SERIAL_EMPTY;
        self.outer |= event::PRG_MODE_3;
    }

    fn write_serial(&mut self, addr: u16, value: u8) {
        let blocked = core::mem::replace(&mut self.rom_timer, 2) != 0;
        if value & 0x80 != 0 {
            self.reset_serial();
        } else if !blocked {
            let commit = self.select & 1 != 0;
            self.select = (self.select >> 1) | ((value & 1) << 4);
            if commit {
                let bits = core::mem::replace(&mut self.select, event::SERIAL_EMPTY);
                match addr >> 13 {
                    4 => self.outer = bits,
                    5 => self.nametables[0] = bits,
                    6 => self.nametables[1] = bits,
                    _ => self.prg[2] = bits,
                }
            }
        }
    }

    fn write_vrc2(&mut self, addr: u16, value: u8, exact: bool) {
        match addr >> 12 {
            6 => self.ram_control = value & 1,
            8..=10 if exact && addr & 0xfff != 0 => {}
            8 => self.prg[0] = value & 31,
            9 => self.mirroring = hv(value & 1 != 0) as u8,
            10 => self.prg[1] = value & 31,
            group @ 11..=14 => {
                let slot = usize::from((group - 11) * 2 + ((addr >> 1) & 1));
                let shift = (addr & 1) * 4;
                self.chr[slot] = (self.chr[slot] & !(15 << shift)) | ((value & 15) << shift);
            }
            _ => {}
        }
    }

    fn serial_chr(&self, slot: usize) -> usize {
        let bank = if self.outer & 16 == 0 {
            (self.nametables[0] & !1) | u8::from(slot >= 4)
        } else {
            self.nametables[slot / 4]
        };
        usize::from(bank) * 4 + slot % 4
    }
}

impl Tier2State {
    const fn controller(&self) -> u8 {
        if self.mapper == 14 {
            (self.regs.mode >> 1) & 1
        } else {
            self.regs.mode & 3
        }
    }

    pub(super) const fn mmc3_connected(&self) -> bool {
        !matches!(self.mapper, 14 | 116) || self.controller() == MMC3
    }

    pub(super) const fn microwire(&self) -> Option<u8> {
        if matches!(self.mapper, 14 | 116) && self.controller() == VRC2 {
            Some(self.regs.ram_control)
        } else {
            None
        }
    }

    pub(super) fn huang_mirroring(&self) -> u8 {
        match self.controller() {
            MMC1 => vh_screen(self.regs.outer ^ 2) as u8,
            MMC3 if self.mapper == 116 => self.mmc3.mirroring,
            _ => self.regs.mirroring,
        }
    }

    pub(super) fn huang_prg_fixed(&self) -> [bool; 4] {
        match self.controller() {
            MMC3 => {
                let swap = self.mmc3.select & 0x40 != 0;
                [swap, false, !swap, true]
            }
            MMC1 => match self.regs.outer & 0x0c {
                0x08 => [true, true, false, false],
                0x0c => [false, false, true, true],
                _ => [false; 4],
            },
            _ => [false, false, true, true],
        }
    }

    pub(super) fn huang_prg(&self, slot: usize, count: usize) -> usize {
        match self.controller() {
            MMC3 => self.mmc3.prg_bank(slot, count),
            MMC1 => {
                let bank = usize::from(self.regs.prg[2] >> u8::from(self.submapper == 2)) & 15;
                match self.regs.outer & 0x0c {
                    0x08 if slot < 2 => slot,
                    0x0c if slot >= 2 => count - 4 + slot,
                    0x08 | 0x0c => bank * 2 + slot % 2,
                    _ => (bank & !1) * 2 + slot,
                }
            }
            _ if slot < 2 => usize::from(self.regs.prg[slot]),
            _ => count - 4 + slot,
        }
    }

    pub(super) fn huang_chr(&self, slot: usize) -> usize {
        let line = if self.mapper == 116 {
            2
        } else {
            [3, 3, 5, 7][slot / 2]
        };
        let high = usize::from((self.regs.mode >> line) & 1) << 8;
        let low = match self.controller() {
            MMC3 => usize::from(self.mmc3.chr_bank(slot)),
            MMC1 => self.regs.serial_chr(slot),
            _ => usize::from(self.regs.chr[slot]),
        };
        high | low
    }

    pub(super) fn bmw_chr(&self, slot: usize) -> usize {
        let [xor, page, ..] = self.regs.chr;
        if slot >= 4 {
            return usize::from(page & 63) * 4 + slot % 4;
        }
        let pair = usize::from(self.mmc3.chr_bank(slot) >> 1);
        let extra = if slot < 2 {
            usize::from(xor)
        } else {
            usize::from(page & 0x40) << 1
        };
        (pair ^ extra) * 2 + slot % 2
    }

    pub(super) fn write_huang(&mut self, addr: u16, value: u8) {
        if self.mapper == 116 && addr & 0xe100 == 0x4100 {
            self.regs.mode = (value & 4) | (value & 3).min(MMC1);
            if self.controller() == MMC1 && self.submapper == 0 {
                self.regs.reset_serial();
            }
            return;
        }
        match self.controller() {
            VRC2 => self.regs.write_vrc2(addr, value, self.mapper == 14),
            MMC3 if addr >= 0x8000 => self.mmc3.write_tier2(self.mapper == 14, addr, value),
            MMC1 if addr >= 0x8000 => self.regs.write_serial(addr, value),
            _ => {}
        }
        if self.mapper == 14 && addr == 0xa131 {
            self.regs.mode = value & 0xaa;
        }
    }

    pub(super) fn write_bmw(&mut self, addr: u16, value: u8) {
        self.regs.outer = value;
        if addr >= 0x8000 {
            self.mmc3.write_tier2(false, addr, value);
        } else if addr >= 0x6000 && self.mmc3.tier2_ram_enabled(true) {
            self.regs.select = (value >> 5) & 1;
        }
    }

    pub(super) fn read_bmw(&mut self, addr: u16) {
        if (0x6000..0x8000).contains(&addr) && self.mmc3.tier2_ram_enabled(false) {
            let index = usize::from(self.regs.select);
            self.regs.chr[index] = self.regs.outer & if index == 0 { 0xff } else { 0x7f };
        }
    }
}

impl Tier2Board {
    pub(super) fn write_ej(&mut self, addr: u16, value: u8) {
        match addr & 0xf007 {
            0x6000..=0x6003 => self.state.regs.chr[usize::from(addr & 3)] = value,
            0x6004 | 0x6005 => self.set_mirroring(hv(addr & 1 == 0)),
            0x6006 | 0x6007 => self.state.irq.ej_byte(addr & 1 != 0, value),
            0x7000 | 0x7001 => self.state.regs.prg[usize::from(addr & 1)] = value & 15,
            0x7006 => self.state.irq.stop_mapper91(),
            0x7007 => self.state.irq.start_ej(),
            _ => {}
        }
    }
}
