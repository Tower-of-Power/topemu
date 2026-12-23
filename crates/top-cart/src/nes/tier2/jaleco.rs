// SPDX-License-Identifier: MPL-2.0
//! Jaleco discrete boards with a speech chip: `JF-17` (mappers `72` and `92`)
//! and `JF-13` (mapper `86`).
//!
//! # Overview
//!
//! These Famicom boards bank PRG-ROM and CHR-ROM with standard logic chips.
//! Some of them also carry a `µPD7756C`, an ADPCM speech chip with its samples
//! in an internal ROM. None of the documents describes PRG-RAM or an IRQ.
//!
//! ```text
//! Mapper  Board  PRG-ROM (max)  CPU $8000-$BFFF    CPU $C000-$FFFF    CHR-ROM (max)
//! 72      JF-17  128 KiB        16 KiB, switched   16 KiB, last bank  8 KiB, 128 KiB
//! 92      JF-17  256 KiB        16 KiB, bank 0     16 KiB, switched   8 KiB, 128 KiB
//! 86      JF-13  128 KiB        32 KiB, switched (whole window)       8 KiB, 64 KiB
//! ```
//!
//! # Register map
//!
//! ```text
//! 72, 92  $8000-$FFFF write  PCRS DDDD   address bits A4-A0: speech message
//!         P  0 -> 1 loads D into the PRG bank (72: D2-D0, 92: D3-D0)
//!         C  0 -> 1 loads D into the CHR bank (D3-D0)
//!         R  speech chip /RESET
//!         S  speech chip /ST (start)
//!
//! 86      $6000-$6FFF write  .cPP ..CC   PRG bank = PP, CHR bank = cCC
//!         $7000-$7FFF write  ..RS TTTT   speech /RESET, /ST and message
//!         $E000-$EFFF write  copy of $6000-$6FFF
//!         $F000-$FFFF write  copy of $7000-$7FFF
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`JF-17` strobes (`single-source` \[1]).** A `74161` latches data bits
//!    `7..4` on every write to `$8000–$FFFF`. Its two top outputs are the
//!    clocks of two `74174` latches, and those take data bits `3..0` when their
//!    clock goes from 0 to 1. A bank therefore changes only when its strobe bit
//!    is 1 and was 0 in the previous write, and it takes the number from the
//!    same write. Both strobes can rise in one write. The previous strobe
//!    levels are state: `Registers::mode` holds the four `74161` outputs, with
//!    `P` in bit 3. `prg[0]` and `chr[0]` hold the two banks.
//! 2. **`JF-17` bus conflicts.** The PRG-ROM is not disabled during a write,
//!    so all eight bits are the CPU value `AND` the ROM byte under the bank
//!    that was selected before the write. The page of mapper `72` states the
//!    conflict (`single-source` \[1]). The page of mapper `92` says only that
//!    the board equals mapper `72` except for the PRG layout \[2], so the
//!    conflict on `92` follows from that sentence alone (`U-3465`).
//! 3. **PRG layout.** Mapper `72` switches `$8000` and fixes the last bank at
//!    `$C000` \[1]. Mapper `92` fixes the first bank at `$8000` and switches
//!    `$C000` \[2], so the CPU vectors come from the switched bank. A dump
//!    report describes the same difference between the two \[5]. Only mapper
//!    `92` uses data bit `3` for PRG \[1].
//! 4. **`JF-13` registers (`single-source` \[3]).** Half of a `74139` decodes
//!    the write, and the other half splits it by A12 into the two registers.
//!    Data bits `5..4` select the PRG bank. Data bit `6` is the high bit of the
//!    CHR bank and bits `1..0` are the low bits. Other data bits are not
//!    connected. `prg[0]` and `chr[0]` hold the banks.
//! 5. **`JF-13` copies at `$E000–$FFFF` (`single-source` \[3]).** `/ROMSEL` is
//!    high while M2 is low, not only when A15 is low. A write with A14 and A13
//!    high and A15 high thus selects the registers for the first part of the
//!    cycle. Mapper `38` has the same flaw \[4]. The PRG-ROM is off in that
//!    part of the cycle, so the copies have no bus conflict and take the CPU
//!    value (`TopEmu policy`, `U-3466`). The registers at `$6000–$7FFF` have no
//!    bus conflict either \[3].
//! 6. **Mirroring.** A cuttable trace selects vertical or horizontal on
//!    `JF-17` \[1]. No register controls it on `JF-13` \[3]. The header decides
//!    on all three mappers.
//! 7. **Bank wrap (`TopEmu policy`).** A bank number above the populated ROM
//!    wraps.
//! 8. **Power-on latches (`TopEmu policy`).** No document gives them. The
//!    common cold value `0` applies to the banks and the strobe levels. For
//!    mapper `92` that puts bank 0 at `$C000` too (`U-3465`).
//! 9. **Speech is silent (`U-3464`).** The samples are in the internal ROM of
//!    the `µPD7756C`, and cartridge dumps do not contain it \[3]\[5]. The board
//!    logic drives `/RESET` and `/ST` as the register map shows \[1]\[3]. The
//!    chip starts a message on `/ST`, latches its number on the rising edge of
//!    `/ST`, and ignores `/ST` while `/BUSY` is low. `/RESET` low for at least
//!    12 clocks of its 640 kHz oscillator stops it (`official` \[6]). TopEmu
//!    decodes none of this into sound. Mapper `86` drops writes to the speech
//!    register; mappers `72` and `92` keep `R` and `S` only as `74161` outputs.
//!
//! # Known unknowns
//!
//! - `U-3464`: speech samples of the `µPD7756C` and their playback.
//! - `U-3465`: bus conflicts and power-on bank of mapper `92`.
//! - `U-3466`: data that the `JF-13` register copies at `$E000–$FFFF` receive.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 072, <https://www.nesdev.org/wiki/INES_Mapper_072> (revision `24541`).
//! 2. `NESdev` Wiki, iNES Mapper 092, <https://www.nesdev.org/wiki/INES_Mapper_092> (revision `4687`).
//! 3. `NESdev` Wiki, iNES Mapper 086, <https://www.nesdev.org/wiki/INES_Mapper_086> (revision `24513`).
//! 4. `NESdev` Wiki, iNES Mapper 038, section "Hardware", <https://www.nesdev.org/wiki/INES_Mapper_038>.
//! 5. `NESdev` forum, "Famicom dump notes: Round 3", <https://archive.nes.science/nesdev-forums/f3/t3755.xhtml>.
//! 6. NEC Electronics, *µPD7755/56/P56/57/58 ADPCM Speech Processors*, data sheet, pages 2–6
//!    (PDF SHA-256 `ee2c5e7c9a5f3a3cdf6f996ccaba6bf4ae8b610bf3d8278dbedd5a639d9c248c`),
//!    linked from reference 3.
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source file was opened. One disclosure: `NESdev` forum topic 762,
//! cited by reference 3, was read in an archive, and its post `#13044` quotes
//! about three lines of an emulator's debug print that logs speech message
//! numbers for mappers `18` and `72`/`92`. Nothing from that post was used, and
//! it shows no banking, decode or bus-conflict logic. Speech audio for these
//! boards has to be implemented in a different session.

use super::Tier2Board;

/// `74161` outputs that clock the bank latches of `JF-17`.
const PRG_STROBE: u8 = 8;
const CHR_STROBE: u8 = 4;

impl Tier2Board {
    pub(super) fn write_jf17(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        let prg_mask = if self.config.mapper == 92 { 15 } else { 7 };
        let regs = &mut self.state.regs;
        let outputs = value >> 4;
        let rising = outputs & !regs.mode;
        regs.mode = outputs;
        if rising & PRG_STROBE != 0 {
            regs.prg[0] = value & prg_mask;
        }
        if rising & CHR_STROBE != 0 {
            regs.chr[0] = value & 15;
        }
    }

    pub(super) fn write_jf13(&mut self, addr: u16, value: u8) {
        // $7000 and its copy at $F000 drive only the speech chip (U-3464).
        if matches!(addr & 0xf000, 0x6000 | 0xe000) {
            let regs = &mut self.state.regs;
            regs.prg[0] = (value >> 4) & 3;
            regs.chr[0] = ((value >> 4) & 4) | (value & 3);
        }
    }
}
