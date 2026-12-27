// SPDX-License-Identifier: MPL-2.0
//! Family Noraebang Korean karaoke cartridge (NES 2.0 mapper `515.0`).
//!
//! # Used in
//!
//! *Family Noraebang* (Open Corp. / Daou, South Korea, 1994), either the 1 MiB
//! main cartridge alone or paired with a 45-pin external expansion song
//! cartridge (`DS-H352`, `DS-H353`, `DS-H354`, `DS-H355`; five entries in
//! `nes20db.xml`) \[1]\[3].
//!
//! # Overview
//!
//! The PCB pairs a `74LS374` PRG bank latch and SIP pull-up resistors (fixing
//! `$C000–$FFFF` to the final 16 KiB bank of the 1 MiB internal ROM) with a
//! `GAL16V8` decoder, 8 KiB of unbanked CHR-RAM, fixed vertical or horizontal
//! solder-pad mirroring, a `K-663A` Yamaha `YM2413` (OPLL) clone FM synthesizer
//! clocked at 3.579545 MHz, and a GoldStar `GM0832` (`ADC0832`-compatible)
//! serial successive-approximation microphone ADC \[1]\[2]\[3].
//!
//! To respect TopEmu's chip-layer boundary (`top-cart` must not depend on
//! `top-ym2413`), this board forwards write-only `$6000`/`$6001` FM strobes to
//! the sibling `top_nes::ym2413_audio::Ym2413Audio` synthesizer owned by
//! `top-core::nes`. The microphone ADC is modeled as a deterministic,
//! cleanly isolated SPI control/step latch returning idle silence on `$6003`
//! bit 7 without reading host audio.
//!
//! # Register / port map
//!
//! ```text
//! CPU addr     Mask   R/W  Bit layout & meaning
//! $6000        $E003  W    AAAAAAAA  YM2413 (K-663A) register index (A0 = 0)
//! $6001        $E003  W    DDDDDDDD  YM2413 (K-663A) register data  (A0 = 1)
//! $6000        $E003  R    ........  YM2413 test-data readout (open bus; U-0481, U-3915)
//! $6003        $E003  R    D.......  SPI microphone ADC data on D7 (D6..D0 open bus)
//! $8000        $E003  W    RBBBBBBB  PRG latch: R=1 internal 1 MiB ROM, R=0 external ROM;
//!                                    B6..B0 select 16 KiB bank at $8000-$BFFF
//! $C002        $C003  W    S.......  SPI microphone ADC chip select (/CS latch, active low)
//! $C003        $C003  W    K.......  SPI microphone ADC serial clock latch (CLK)
//! $8000-$BFFF  -      R    DDDDDDDD  Selected 16 KiB internal/external bank (open bus if slot empty)
//! $C000-$FFFF  -      R    DDDDDDDD  Fixed final 16 KiB bank of internal 1 MiB ROM
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Combined ROM image layout (`consensus` \[1]\[2]\[3]).** Following the
//!    NES 2.0 convention shared with mapper 188, the final `1024 KiB` (`1 MiB`,
//!    64 × 16 KiB banks) of PRG-ROM holds the main internal cartridge, and any
//!    preceding `prg_len - 1024 KiB` (`0`, `128 KiB`, `512 KiB`, up to
//!    `2048 KiB`) holds the expansion cartridge inserted into the 45-pin slot.
//!    When `R = 1`, `$8000–$BFFF` maps internal bank `(latch & 0x3F)` within
//!    the final 1 MiB. When `R = 0`, an empty slot (`prg_len == 1024 KiB`)
//!    returns open bus (`PRG-!OE!` disabled, `hw-measured` \[2]); otherwise
//!    bank `(latch & 0x7F) % ext_banks` maps inside the expansion ROM.
//!    `$C000–$FFFF` always maps internal bank `63` (the final 16 KiB of the
//!    image), because the `GAL16V8` tri-states the `74LS374` (`REG-!OE!`) on
//!    `$C000–$FFFF` reads and pull-ups force PRG address lines high
//!    (`hw-measured` \[2]).
//! 2. **No bus conflicts and PRG latch decode (`hw-measured` \[2], `U-3915`).**
//!    The dumped `GAL16V8` drives `PRG-!OE! = (!PRG-A21 & !CPU-A14) | (!CPU-R/!W!) | CPU-!ROMSEL!`,
//!    disabling ROM output on every CPU write so bus conflicts never occur, and
//!    decodes `REG-CLK` at `$8000` with mask `$E003` (the wiki lists `$E00F`
//!    conservatively because `A2` and `A3` reach GAL pins 8–9; `U-3915`).
//! 3. **YM2413-clone (`K-663A`) decode and mixing (`hw-measured` \[2],
//!    `single-source` \[1], `U-3915`).** `YM-!CE!` decodes `$6000–$7FFF` with
//!    `A1 = 0` (`mask = $E002`, so `$6000` is register select and `$6001` is
//!    data). Physical K-663A replacement with a genuine `YM2413` reproduces
//!    melody and rhythm audio identically (`hw-measured` \[2]). On hardware,
//!    the cartridge mixes FM and microphone audio through its onboard `KA22134`
//!    amplifier rather than Famicom pins 45/46; TopEmu routes the sibling
//!    `Ym2413Audio` stem into the standard expansion-audio mix path (`U-3915`).
//!    `R $6000` returns open bus because `YM2413` `/CS=0, /WE=1, A0=0` test
//!    readout is unmodeled (`U-0481`, `U-3915`).
//! 4. **Isolated microphone ADC stub (`single-source` \[1]\[2], `U-3915`).**
//!    Writes to `$C002` (`mask $C003`, `A1 = 1, A0 = 0`) latch `/CS` (bit 7) and
//!    reset the internal SPI clock counter when deselected (`S = 1`). Writes to
//!    `$C003` (`mask $C003`, `A1 = 1, A0 = 1`) latch `CLK` (bit 7) and advance
//!    the saturating 4-bit SPI step counter on rising `CLK` edges while `/CS`
//!    is low. Reads at `$6003` (`mask $E003`) drive bit 7 low (silent idle
//!    microphone) while leaving bits `6..0` at CPU open bus (`CPU-D7` GAL
//!    equation \[2]).
//! 5. **Power-on and reset (`U-3915`).** Power-on initializes the `$8000`
//!    latch to internal bank 0 (`0x80`), ADC `/CS` high (`mode = 1`), and SPI
//!    step `0`. Console warm reset (`M2`-only) retains the `74LS374` PRG latch,
//!    ADC latch, and sibling `YM2413` state.
//!
//! # Known unknowns
//!
//! - `U-3915` (`docs/unknowns/U-3915-nes-family-noraebang-515.md`): `$8000`
//!   decode mask (`$E003` vs `$E00F`), `$C002`/`$C003` decode mask and SPI
//!   `/CS`/`CLK` edge polarity, silent ADC voltage bias, `R $6000` test
//!   readout, K-663A vs YM2413 patch/clock/mix differences, and power-on latch
//!   state.
//! - `U-0481`: Yamaha `YM2413` `/CS=0, /WE=1, A0=0` test-data pin format.
//!
//! # References
//!
//! 1. `NESdev` Wiki,
//!    [NES 2.0 Mapper 515](https://www.nesdev.org/w/index.php?title=NES_2.0_Mapper_515&oldid=22771)
//!    (register map, 1 MiB internal + expansion ROM layout, K-663A and ADC notes).
//! 2. `NESdev` Forums,
//!    [Family Noraebang thread (`t=16124`)](https://forums.nesdev.org/viewtopic.php?t=16124)
//!    (krzysiobal PCB schematic, `GAL16V8` equations, `YM2413` swap test;
//!    lidnariq `GAL16V8` pinout and `GM0832` datasheet pinout; NewRisingSun
//!    `NintendulatorNRS` mapper 515 rhythm-mode and expansion-cart notes).
//! 3. `NewRisingSun`,
//!    [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//!    blob `6984216187b7e7aa7d903f9a177645dcbf402b1f` (five `mapper="515"`
//!    entries: `1024 KiB`, `1152 KiB`, and `1536 KiB` PRG-ROM; `8 KiB` CHR-RAM;
//!    vertical mirroring; no battery).
//! 4. `crates/top-ym2413/src/lib.rs:1762-1935` and
//!    `crates/top-ym2413/src/bus.rs:144-149` (`Ym2413` model and `U-0481`).

use super::{AudioStrobe, CpuReadResult, KIB, Registers, Tier2Board};

/// Canonical CPU address forwarded in [`AudioStrobe::WriteReg`] for `YM2413`
/// register index writes (`$6000`, `A0 = 0`).
pub const NORAEBANG_YM2413_ADDR_PORT: u16 = 0x6000;
/// Canonical CPU address forwarded in [`AudioStrobe::WriteReg`] for `YM2413`
/// register data writes (`$6001`, `A0 = 1`).
pub const NORAEBANG_YM2413_DATA_PORT: u16 = 0x6001;

const INTERNAL_PRG_BYTES: usize = 1024 * KIB;
const PRG_BANK_BYTES: usize = 16 * KIB;
const INTERNAL_SELECT: u8 = 0x80;
const INTERNAL_BANK_MASK: u8 = 0x3f;
const EXTERNAL_BANK_MASK: u8 = 0x7f;

const ADC_CS_BIT: u8 = 1 << 0;
const ADC_CLK_BIT: u8 = 1 << 1;
const ADC_MODE_MASK: u8 = ADC_CS_BIT | ADC_CLK_BIT;
const ADC_MAX_STEP: u8 = 15;

/// Silent isolated microphone ADC read on `$6003` (`D7 = 0`, `D6..D0` open bus).
pub(super) const MIC_ADC_IDLE: CpuReadResult = CpuReadResult::Partial {
    value: 0,
    mask: 0x80,
};

impl Registers {
    pub(super) const fn power_noraebang(&mut self) {
        self.prg[0] = INTERNAL_SELECT;
        self.mode = ADC_CS_BIT;
        self.select = 0;
    }

    pub(super) fn valid_noraebang(self) -> bool {
        self.prg[1..] == [0; 2]
            && self.chr == [0; 8]
            && self.select <= ADC_MAX_STEP
            && self.outer == 0
            && self.mode <= ADC_MODE_MASK
            && (self.mode & ADC_CS_BIT == 0 || self.select == 0)
            && self.ram_control == 0
            && self.nametables == [0; 2]
            && self.rom_timer == 0
    }

    fn write_noraebang_adc_cs(&mut self, value: u8) {
        if value & 0x80 != 0 {
            self.mode |= ADC_CS_BIT;
            self.select = 0;
        } else {
            self.mode &= !ADC_CS_BIT;
        }
    }

    fn write_noraebang_adc_clk(&mut self, value: u8) {
        let high = value & 0x80 != 0;
        let was_high = self.mode & ADC_CLK_BIT != 0;
        if high {
            self.mode |= ADC_CLK_BIT;
            if self.mode & ADC_CS_BIT == 0 && !was_high {
                self.select = (self.select + 1).min(ADC_MAX_STEP);
            }
        } else {
            self.mode &= !ADC_CLK_BIT;
        }
    }
}

impl Tier2Board {
    /// Whether this Tier-2 board owns a sibling `YM2413` (`K-663A`) synthesizer.
    #[must_use]
    pub const fn has_ym2413_audio(&self) -> bool {
        self.config.mapper == 515
    }

    pub(super) fn peek_noraebang_cpu(&self, addr: u16) -> Option<CpuReadResult> {
        if addr & 0xe003 == 0x6003 {
            Some(MIC_ADC_IDLE)
        } else {
            None
        }
    }

    pub(super) fn write_noraebang(&mut self, addr: u16, value: u8) -> Option<AudioStrobe> {
        match addr & 0xe003 {
            0x6000 => Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_ADDR_PORT,
                value,
            }),
            0x6001 => Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_DATA_PORT,
                value,
            }),
            0x8000 => {
                self.state.regs.prg[0] = value;
                None
            }
            0xc002 | 0xe002 => {
                self.state.regs.write_noraebang_adc_cs(value);
                None
            }
            0xc003 | 0xe003 => {
                self.state.regs.write_noraebang_adc_clk(value);
                None
            }
            _ => None,
        }
    }

    pub(super) fn noraebang_prg_offset(&self, addr: u16) -> Option<usize> {
        if addr < 0x8000 {
            return None;
        }
        let len = self.prg.len();
        let low = usize::from(addr & 0x3fff);
        if addr >= 0xc000 {
            return len.checked_sub(PRG_BANK_BYTES).map(|base| base + low);
        }
        let ext_len = len.saturating_sub(INTERNAL_PRG_BYTES);
        let latch = self.state.regs.prg[0];
        if latch & INTERNAL_SELECT != 0 {
            let internal_len = len - ext_len;
            let banks = internal_len / PRG_BANK_BYTES;
            let bank = usize::from(latch & INTERNAL_BANK_MASK) % banks;
            Some(ext_len + bank * PRG_BANK_BYTES + low)
        } else if ext_len == 0 {
            None
        } else {
            let ext_banks = ext_len / PRG_BANK_BYTES;
            let bank = usize::from(latch & EXTERNAL_BANK_MASK) % ext_banks;
            Some(bank * PRG_BANK_BYTES + low)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::board::Mirroring;

    #[test]
    fn noraebang_registers_validate_adc_cs_clk_and_reject_stray_bits() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        regs.power_noraebang();
        assert_eq!(regs.prg[0], INTERNAL_SELECT);
        assert_eq!(regs.mode, ADC_CS_BIT);
        assert_eq!(regs.select, 0);
        assert!(regs.valid_noraebang());

        // Clock edges while /CS is high do not advance the SPI step counter.
        regs.write_noraebang_adc_clk(0x80);
        regs.write_noraebang_adc_clk(0x00);
        assert_eq!(regs.select, 0);
        assert!(regs.valid_noraebang());

        // Lower /CS and clock 20 times: counter saturates at 15.
        regs.write_noraebang_adc_cs(0x00);
        for _ in 0..20 {
            regs.write_noraebang_adc_clk(0x80);
            regs.write_noraebang_adc_clk(0x00);
        }
        assert_eq!(regs.select, ADC_MAX_STEP);
        assert!(regs.valid_noraebang());

        // Raising /CS resets the SPI counter back to 0.
        regs.write_noraebang_adc_cs(0x80);
        assert_eq!(regs.select, 0);
        assert!(regs.valid_noraebang());

        // Nonzero step while /CS is high is unreachable and rejected.
        regs.select = 1;
        assert!(!regs.valid_noraebang());
        regs.select = 0;

        // Stray mode bit, stray select > 15, and stray CHR/outer registers fail.
        regs.mode = 0x04;
        assert!(!regs.valid_noraebang());
        regs.mode = 0;
        regs.select = 16;
        assert!(!regs.valid_noraebang());
        regs.select = 0;
        regs.outer = 1;
        assert!(!regs.valid_noraebang());
    }
}
