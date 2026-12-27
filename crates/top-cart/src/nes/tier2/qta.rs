// SPDX-License-Identifier: MPL-2.0
//! Konami VRC5 (`QTa` adapter, NES 2.0 mapper 547.0)
//!
//! ## Used in
//!
//! Famicom NHK Space School and Idemitsu Space College cartridges. The
//! adapter and inserted program form one image (consensus \[1]\[4]).
//!
//! ## Overview
//!
//! The adapter supplies the first 128 KiB of PRG, a 128 KiB one-bit font,
//! 8 KiB each of work and pattern RAM, and a 2 KiB companion to CIRAM.
//! The cartridge supplies the remaining 512 KiB of PRG and 8 KiB of battery
//! RAM. VRC5 drives CPU IRQ from M2 and selects background patterns on PPU
//! reads (consensus \[1]\[2]\[4]).
//!
//! ## Register / port map
//!
//! Writes decode the high byte. Only the two translation ports override
//! CPU ROM reads (consensus except for aliases, see note 5).
//!
//! ```text
//! CPU       R/W  D7..D0    Effect
//! D0,D1xx    W   ....C..B  $6000,$7000 4 KiB RAM half B, C=1 adapter
//! D2-D4xx    W   .CBBBBBB  $8000,$A000,$C000 8 KiB PRG, C=1 cartridge
//! D5xx       W   .......B  lower 4 KiB pattern RAM half
//! D6,D7xx    W   LLLLLLLL  IRQ reload low, high
//! D8xx       W   ........  clear IRQ, copy after-ack to enable
//! D9xx       W   ......EA  clear IRQ, enable now / after acknowledge
//! DAxx       W   ......HQ  horizontal if H, nametable writes to QTRAM if Q
//! DBxx       W   .....AYX  alternate ink and quadrant of 16x16 glyph
//! DC,DDxx    W   .JJJJJJJ  JIS column, row
//! DC00       R   TTTTTTTT  tile for CIRAM
//! DD00       R   A1BBBBBB  font selector for QTRAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. The adapter exposes four PRG bank bits and the cartridge six. The
//!    last cartridge bank always supplies $E000-$FFFF. Both RAM windows
//!    can select the same half. Cold latches are zero (vertical mirroring)
//!    regardless of the header hint (consensus \[1]\[2], cold state \[2]).
//! 2. Setting E loads the count. While enabled, each M2 adds one. Carry
//!    raises a level IRQ and reloads all 16 bits, even while pending.
//!    Acknowledge preserves the count. There is no byte or scanline mode
//!    (consensus \[1]\[2]). Retain latches through CPU reset as in \[2].
//! 3. CIRAM and QTRAM share mirroring. Only the background tile read samples
//!    the companion byte. Attributes still come from CIRAM. Both pattern
//!    reads replace PPU A12 with the saved selector. D6 clear selects RAM
//!    half D0. Otherwise D5:0 selects a 2 KiB font page. Each glyph has
//!    sixteen big-endian pixel rows, with tile X selecting the byte and
//!    tile Y selecting the group of eight rows. D7 fills the second plane.
//!    Sprite and CPU accesses use D5xx below $1000 and RAM half 1 above
//!    (consensus \[1]\[2], upper window caveat \[3]).
//! 4. JIS codes use the raw seven-bit coordinates, aligned at $20. The low
//!    five column bits and row parity locate a glyph within a bank. Each
//!    16-row band has three 32-column strips of eight banks. The $2x band
//!    uses four banks per strip in order 0, 8, 4. Bands $3x/$4x start at
//!    16/40 and $5x-$7x restart at zero, folding the final strip to 52-55.
//!    Use the measured outputs \[3] even outside assigned codes. This agrees
//!    with \[2] on valid coordinates, unlike subtracting $21 as printed
//!    in \[1]. For coordinates below $20, \[2] returns zero.
//! 5. Use page-wide writes per \[1]\[2] and exact reads per \[2]\[3].
//!    The pinned NES reference has no mapper 547 entry \[5].
//!
//! ## Known unknowns
//!
//! U-3904 tracks aliases, reset and the reported direct font window.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, [NES 2.0 Mapper 547](https://www.nesdev.org/w/index.php?title=NES_2.0_Mapper_547&oldid=23763).
//!
//! \[2] Fabio Cavallo, `puNES@b1758ec26a3d6da10abf50dc184fa837236c5f61`,
//! `src/core/mappers/mapper_547.c:44-151,163-241`.
//!
//! \[3] `CaH4e3`, `FCEUX@0c362637f9774bd93928fe60a006b8ec3ecde731`,
//! `src/boards/vrc5.cpp:45-128,142-148,181-204,216-223` (hardware readback).
//!
//! \[4] `NewRisingSun`, `nes20db.xml`, blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`,
//! licensed Japanese Q-Ta entries, [catalogue](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml).
//!
//! \[5] Sour, `Mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//! `Core/NES/MapperFactory.cpp:608-626`.

use super::{KIB, MemBlock, Mirroring, Registers, Tier2Board, hv};

/// Only the cartridge RAM belongs to the normal battery block. These two
/// volatile chips occupy the extra PRG and nametable slots in the manifest.
pub(super) struct Adapter {
    pub(super) work: MemBlock,
    shadow: MemBlock,
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
impl Adapter {
    pub(super) fn new() -> super::Box<Self> {
        super::Box::new(Self {
            work: super::ram_block(3, false, 8 * KIB).expect("nonempty work RAM"),
            shadow: super::ram_block(4, false, 2 * KIB).expect("nonempty QTRAM"),
        })
    }
}

// Reuse the tier-2 register file. The two nametable latches hold the RAM
// window selectors. CHR latches hold the two pattern selectors and JIS input.
const SPRITE: usize = 0;
const BACKGROUND: usize = 1;
const QUADRANT: usize = 2;
const COLUMN: usize = 3;
const ROW: usize = 4;

impl Registers {
    pub(super) fn valid_qta(self) -> bool {
        self.prg.iter().all(|&value| value <= 0x7f)
            && self.nametables.iter().all(|&value| value & !9 == 0)
            && self.chr[SPRITE] <= 1
            && self.chr[QUADRANT] <= 7
            && self.chr[COLUMN] <= 0x7f
            && self.chr[ROW] <= 0x7f
            && self.chr[5..] == [0; 3]
            && self.ram_control <= 1
            && matches!(
                Mirroring::from_u8(self.mirroring),
                Some(Mirroring::Horizontal | Mirroring::Vertical)
            )
            && self.select == 0
            && self.outer == 0
            && self.mode == 0
            && self.rom_timer == 0
    }

    pub(super) fn qta_prg_bank(self, slot: usize) -> usize {
        match self.prg.get(slot) {
            None => 79,
            Some(&bank) if bank & 0x40 != 0 => 16 + usize::from(bank & 63),
            Some(&bank) => usize::from(bank & 15),
        }
    }

    pub(super) fn qta_ram_offset(self, addr: u16) -> usize {
        let control = self.nametables[usize::from((addr >> 12) & 1)];
        let half = usize::from(control & 1);
        let chip = usize::from(control & 8);
        (chip + 4 * half) * KIB + usize::from(addr & 0xfff)
    }

    pub(super) fn qta_chr_base(self, slot: usize) -> usize {
        (slot | (usize::from(self.chr[SPRITE]) << 2)) * KIB
    }

    pub(super) fn qta_translation(self, addr: u16) -> u8 {
        let [position, column, row] = [self.chr[QUADRANT], self.chr[COLUMN], self.chr[ROW]];
        if addr == 0xdc00 {
            return (row << 7) | ((column & 31) << 2) | (position & 3);
        }
        let strip = column >> 5;
        let band = row >> 4;
        let within = (row & 15) >> 1;
        let bank = match (band, strip) {
            (0 | 1, _) | (_, 0) => within,
            (2, _) => [0, 0, 8, 4][usize::from(strip)] + (within & 3),
            (7, 3) => 52 + (within & 3),
            _ => {
                let base = if band < 5 {
                    16 + (band - 3) * 24
                } else {
                    (band - 5) * 24
                };
                base + (strip - 1) * 8 + within
            }
        };
        0x40 | bank | ((position & 4) << 5)
    }
}

impl Tier2Board {
    #[must_use]
    pub fn qta_work(&self) -> Option<&MemBlock> {
        self.qta.as_ref().map(|unit| &unit.work)
    }

    pub fn qta_work_mut(&mut self) -> Option<&mut MemBlock> {
        self.qta.as_mut().map(|unit| &mut unit.work)
    }

    #[must_use]
    pub fn qtram(&self) -> Option<&MemBlock> {
        self.qta.as_ref().map(|unit| &unit.shadow)
    }

    pub fn qtram_mut(&mut self) -> Option<&mut MemBlock> {
        self.qta.as_mut().map(|unit| &mut unit.shadow)
    }

    pub(super) fn write_qta(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr >> 8 {
            port @ 0xd0..=0xd1 => regs.nametables[usize::from(port - 0xd0)] = value & 9,
            port @ 0xd2..=0xd4 => regs.prg[usize::from(port - 0xd2)] = value & 0x7f,
            0xd5 => regs.chr[SPRITE] = value & 1,
            port @ 0xd6..=0xd9 => self.state.irq.write_vrc5(port, value),
            0xda => {
                regs.ram_control = value & 1;
                self.set_mirroring(hv(value & 2 != 0));
            }
            0xdb => regs.chr[QUADRANT] = value & 7,
            0xdc => regs.chr[COLUMN] = value & 0x7f,
            0xdd => regs.chr[ROW] = value & 0x7f,
            _ => {}
        }
    }

    pub(super) fn qta_background(&mut self, addr: u16, ciram: &[u8; 2048]) -> u8 {
        if addr >= 0x2000 {
            let index = self.nametable_offset(addr);
            if let Some(unit) = &self.qta {
                self.state.regs.chr[BACKGROUND] = unit.shadow.bytes()[index];
            }
            return ciram[index];
        }
        let select = self.state.regs.chr[BACKGROUND];
        let offset = usize::from(addr & 0xfff);
        if select & 0x40 == 0 {
            return self.read_chr(true, usize::from(select & 1) * 4 * KIB + offset);
        }
        if addr & 8 != 0 {
            return if select & 0x80 == 0 { 0 } else { 0xff };
        }
        let page = usize::from(select & 63) * 2 * KIB;
        let glyph = (offset >> 6) * 32;
        let row = ((offset >> 5) & 1) * 8 + (offset & 7);
        let side = (offset >> 4) & 1;
        self.read_chr(false, page + glyph + 2 * row + side)
    }
}

#[cfg(test)]
mod tests {
    use super::{BACKGROUND, COLUMN, Mirroring, QUADRANT, ROW, Registers, SPRITE};

    #[test]
    fn qta_jis_strip_boundaries_and_quadrants() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        for (row, banks) in [
            (0x20, [0, 8, 4]),
            (0x2e, [3, 11, 7]),
            (0x30, [16, 24, 32]),
            (0x4f, [47, 55, 63]),
            (0x50, [0, 8, 16]),
            (0x6f, [31, 39, 47]),
            (0x70, [48, 56, 52]),
            (0x7e, [55, 63, 55]),
        ] {
            regs.chr[ROW] = row;
            for (col, bank) in [0x21, 0x41, 0x61].into_iter().zip(banks) {
                regs.chr[COLUMN] = col;
                for pos in 0..8 {
                    regs.chr[QUADRANT] = pos;
                    let tile = if row & 1 == 0 { 4 } else { 132 };
                    assert_eq!(regs.qta_translation(0xdc00), tile + pos % 4);
                    let ink = if pos < 4 { 0x40 } else { 0xc0 };
                    assert_eq!(regs.qta_translation(0xdd00), ink + bank);
                }
            }
        }
    }

    #[test]
    fn qta_register_validation_limits_only_wired_outputs() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        regs.chr[BACKGROUND] = 0xff;
        assert!(regs.valid_qta());
        for (index, invalid) in [
            (SPRITE, 2),
            (QUADRANT, 8),
            (COLUMN, 128),
            (ROW, 128),
            (5, 1),
        ] {
            let mut bad = regs;
            bad.chr[index] = invalid;
            assert!(!bad.valid_qta());
        }
        regs.nametables[1] = 2;
        assert!(!regs.valid_qta());
        regs.nametables = [1, 9];
        regs.mirroring = Mirroring::OneScreenHigh as u8;
        assert!(!regs.valid_qta());
    }
}
