// SPDX-License-Identifier: MPL-2.0
//! Boards with the TXC `05-00002-010` or the Sachen `JV001` protection chip:
//! iNES mappers `36`, `132`, `136`, `147`, `172` and `173`.
//!
//! # Overview
//!
//! Both chips are a latch, a small adder and an inverter in one package. Games
//! write a value, change it a few times, read it back and stop if the result is
//! wrong. The same value selects the ROM banks. The boards differ in the chip
//! and in the CPU data lines and ROM address lines that they connect to it.
//!
//! ```text
//! Mapper  Chip          PRG-ROM (max)        CHR-ROM (max)        Mirroring
//! 36      05-00002-010  128 KiB, Q1-Q0       128 KiB, own latch   header
//! 132     05-00002-010  64 KiB, Q2           32 KiB, Q1-Q0        header
//! 173     05-00002-010  32 KiB, fixed        32 KiB, /V and Q0    header
//! 136     JV001         64 KiB, Q4           64 KiB, Q2-Q0        header
//! 147     JV001         128 KiB, Q5 and Q0   128 KiB, Q4-Q1       header
//! 172     JV001         32 KiB, fixed        32 KiB, Q1-Q0        chip
//! ```
//!
//! PRG-ROM switches in 32 KiB banks and CHR-ROM in 8 KiB banks.
//!
//! # Register map
//!
//! ```text
//! Write, addr & $E103 (consensus)
//! $4100  C = 0: load R from P, through the inverter. C = 1: add 1 to R
//! $4101  V, invert (chip D0)
//! $4102  P, input latch
//! $4103  C, increment (chip D0)
//! $8000-$FFFF  copy R to the output latch Q, the data has no effect
//!
//! Read, addr & $E100 (single-source)
//! $4100  R, with the bits above the adder XOR V. Other data lines are open bus
//!
//! Mapper 36 only, addr & $E200 (single-source [1])
//! $4200  .... CCCC  8 KiB CHR-ROM bank, in a separate 74175 latch
//! ```
//!
//! CPU data lines on the chip's data pins:
//!
//! ```text
//! Mapper    Chip pins, high to low    CPU lines
//! 36        D1 D0                     D5 D4
//! 132, 173  D4 D2 D1 D0               D3 D2 D1 D0
//! 136       D5 D4 D3 D2 D1 D0         D5 D4 D3 D2 D1 D0
//! 147       D5 D4 D3 D2 D1 D0         D7 D6 D5 D4 D3 D2
//! 172       D5 D4 D3 D2 D1 D0         D0 D1 D2 D3 D4 D5
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Adder width.** `05-00002-010` shows three adder bits on its data pins,
//!    and `JV001` shows four \[2]\[3]. The adder has no carry into the bits
//!    above it. The fourth adder bit of `05-00002-010` reaches only `Q3`, which
//!    none of these boards connects \[6], so it is not modelled.
//! 2. **High bits.** On `05-00002-010` a write to `$4102` puts chip D4 directly
//!    in `R`, so it can be read at once; `$4100` does not change it \[2]\[6]. The
//!    board pages call this bit `S`. On `JV001` bits 5–4 go through `P` like the
//!    others: `$4100` copies them while `C` = 0, without inversion \[3].
//! 3. **Inverter.** `V` acts on the adder bits when `$4100` loads them, and on
//!    the high bits when the CPU reads them \[2]\[3]\[6].
//! 4. **Mapper `173`, CHR A14** is a pin that always shows the inverse of `V`. A
//!    write to `$4101` moves it at once, with no write to `$8000` \[5]\[6]. `Q1`
//!    goes to a ROM pin that is A15 only on a 64 KiB chip. No such cartridge
//!    exists \[6], and the loader refuses that size.
//! 5. **Mapper `173` with 8 KiB CHR-ROM.** The A14 pin of the socket is the
//!    program pin of the smaller chip, and `V` = 1 turns CHR-ROM off \[5]. A
//!    pattern read then returns the low address byte, which the PPU leaves on
//!    its shared bus (`TopEmu policy`, `U-3458`).
//! 6. **Mapper `172`, mirroring.** The write to `$8000–$FFFF` also sets the
//!    mirroring: horizontal if `V` = 0, vertical if `V` = 1 \[4].
//! 7. **Mapper `36`** decodes `$4300` as both the chip and the CHR latch,
//!    because each decoder tests one address line only \[1].
//! 8. **No bus conflicts.** The banking write ignores the data bus \[1]–\[5]\[7].
//! 9. **Mapper `147`** also covers a later board with 64 KiB PRG-ROM and a plain
//!    latch at `$4102` in place of the chip. Its program still makes the full
//!    write sequence of the chip, so one model runs both \[7]. The latch board
//!    has bus conflicts at `$C102–$FFFE`, which this model does not have
//!    (`TopEmu policy`).
//! 10. **Bank wrap:** a bank above the populated ROM wraps (`TopEmu policy`).
//! 11. **Power-on and reset (`TopEmu policy`).** Not documented. All latches
//!     start at 0, and mapper `172` starts with horizontal mirroring, which is
//!     what `V` = 0 selects. The chip has no reset pin \[6], so a console reset
//!     changes nothing.
//!
//! Register storage: `select` holds `P`, `outer` holds `R`, and `mode` holds `V`
//! in bit 0 and `C` in bit 1, all in chip bit order. `prg[0]` and `chr[0]` hold
//! the bank bits of `Q`; on mapper `36` `chr[0]` is the `74175` latch.
//!
//! # Known unknowns
//!
//! - The power-on value of each latch.
//! - `U-3458`: the value of a pattern read while CHR-ROM is off on mapper `173`.
//! - `U-3457`: whether `V` inverts output `Q4` of `JV001`. The pinout page says so for
//!   `05-00002-010` \[6]. The page of mapper `136` copies `R` without inversion
//!   \[3], and TopEmu follows it. `Q4` selects PRG-ROM there.
//! - Mapper `132` boards that have a `74LS161` in place of the chip work as
//!   mapper `66` \[2]. An image cannot show this.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 036, <https://www.nesdev.org/wiki/INES_Mapper_036> (revision `4196`).
//! 2. `NESdev` Wiki, iNES Mapper 132, <https://www.nesdev.org/wiki/INES_Mapper_132> (revision `4967`).
//! 3. `NESdev` Wiki, iNES Mapper 136, <https://www.nesdev.org/wiki/INES_Mapper_136> (revision `21611`).
//! 4. `NESdev` Wiki, iNES Mapper 172, <https://www.nesdev.org/wiki/INES_Mapper_172> (revision `5257`).
//! 5. `NESdev` Wiki, iNES Mapper 173, <https://www.nesdev.org/wiki/INES_Mapper_173> (revision `5274`).
//! 6. `NESdev` Wiki, TXC 05-00002-010 pinout, <https://www.nesdev.org/wiki/TXC_05-00002-010_pinout> (revision `11652`).
//! 7. `NESdev` Wiki, iNES Mapper 147, <https://www.nesdev.org/wiki/INES_Mapper_147> (revision `5057`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by `claude-opus-5-6` from the references above
//! only. No emulator source was opened. References 2 and 5 mention how
//! emulators treat some images; nothing from those remarks is used.

use super::{CpuReadResult, KIB, Mirroring, Registers, Tier2Board, hv};

/// `Registers::mode` bits.
const INVERT: u8 = 1;
const INCREMENT: u8 = 2;
/// `R` bits above the adder. The CPU reads them through the inverter.
const HIGH: u8 = 0x30;

const fn is_jv001(mapper: u16) -> bool {
    matches!(mapper, 136 | 147 | 172)
}

/// Adder bits that the board can observe.
const fn adder(mapper: u16) -> u8 {
    match mapper {
        136 | 147 | 172 => 0x0f,
        36 => 3,
        _ => 7,
    }
}

/// Reverse the order of six data lines.
const fn mirrored(value: u8) -> u8 {
    value.reverse_bits() >> 2
}

/// CPU data byte as the chip's data pins see it.
const fn to_pins(mapper: u16, value: u8) -> u8 {
    match mapper {
        36 => (value >> 4) & 3,
        136 => value & 0x3f,
        147 => value >> 2,
        172 => mirrored(value),
        _ => (value & 7) | ((value & 8) << 1),
    }
}

/// Chip data pins as the CPU sees them, and the CPU lines they drive.
const fn from_pins(mapper: u16, pins: u8) -> (u8, u8) {
    match mapper {
        36 => ((pins & 3) << 4, 0x30),
        136 => (pins & 0x3f, 0x3f),
        147 => ((pins & 0x3f) << 2, 0xfc),
        172 => (mirrored(pins), 0x3f),
        _ => ((pins & 7) | ((pins & 0x10) >> 1), 0x0f),
    }
}

pub(super) fn registers_valid(regs: &Registers, mapper: u16) -> bool {
    let (prg, chr, input, value) = match mapper {
        36 => (3, 15, 3, 3),
        132 => (1, 3, 7, 0x17),
        136 => (1, 7, 0x3f, 0x3f),
        147 => (3, 15, 0x3f, 0x3f),
        172 => (0, 3, 0x3f, 0x3f),
        _ => (0, 3, 7, 0x17),
    };
    let banks = Registers {
        select: 0,
        outer: 0,
        mode: 0,
        ..*regs
    };
    banks.only_latches(prg, [chr, 0])
        && regs.select & !input == 0
        && regs.outer & !value == 0
        && regs.mode <= INVERT | INCREMENT
        && (mapper != 172
            || regs.mirroring == Mirroring::Horizontal as u8
            || regs.mirroring == Mirroring::Vertical as u8)
}

impl Tier2Board {
    pub(super) fn write_txc(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        let regs = &mut self.state.regs;
        if mapper == 36 && addr & 0xe200 == 0x4200 {
            regs.chr[0] = value & 15;
        }
        if addr >= 0x8000 {
            self.latch_txc_output();
            return;
        }
        let pins = to_pins(mapper, value);
        let counted = adder(mapper);
        match addr & 0xe103 {
            0x4100 => {
                let low = if regs.mode & INCREMENT != 0 {
                    regs.outer + 1
                } else if regs.mode & INVERT != 0 {
                    !regs.select
                } else {
                    regs.select
                };
                let high = if is_jv001(mapper) && regs.mode & INCREMENT == 0 {
                    regs.select
                } else {
                    regs.outer
                };
                regs.outer = (high & !counted) | (low & counted);
            }
            0x4101 => regs.mode = (regs.mode & !INVERT) | (pins & 1),
            0x4102 if is_jv001(mapper) => regs.select = pins,
            0x4102 => {
                regs.select = pins & counted;
                regs.outer = (regs.outer & counted) | (pins & !counted);
            }
            0x4103 => regs.mode = (regs.mode & !INCREMENT) | ((pins & 1) << 1),
            _ => {}
        }
    }

    fn latch_txc_output(&mut self) {
        let regs = &mut self.state.regs;
        let value = regs.outer;
        match self.config.mapper {
            36 => regs.prg[0] = value & 3,
            132 => {
                regs.prg[0] = (value >> 2) & 1;
                regs.chr[0] = value & 3;
            }
            136 => {
                regs.prg[0] = (value >> 4) & 1;
                regs.chr[0] = value & 7;
            }
            147 => {
                regs.prg[0] = ((value >> 4) & 2) | (value & 1);
                regs.chr[0] = (value >> 1) & 15;
            }
            172 => {
                regs.chr[0] = value & 3;
                let horizontal = regs.mode & INVERT == 0;
                self.set_mirroring(hv(horizontal));
            }
            _ => regs.chr[0] = value & 3,
        }
    }

    /// Chip read port. Data lines without a chip pin keep the bus value.
    pub(super) const fn peek_txc(&self, addr: u16) -> CpuReadResult {
        if addr & 0xe100 != 0x4100 {
            return CpuReadResult::OpenBus;
        }
        let regs = &self.state.regs;
        let inverted = if regs.mode & INVERT != 0 { HIGH } else { 0 };
        let (value, mask) = from_pins(self.config.mapper, regs.outer ^ inverted);
        CpuReadResult::Partial { value, mask }
    }

    /// 8 KiB CHR-ROM bank of mapper `173`, or `None` while the ROM is off.
    pub(super) fn txc173_chr_bank(&self) -> Option<usize> {
        let regs = &self.state.regs;
        let a14 = regs.mode & INVERT == 0;
        if self.chr.len() == 8 * KIB && !a14 {
            return None;
        }
        Some(usize::from(regs.chr[0] & 1) | (usize::from(a14) << 1))
    }
}
