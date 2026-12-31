// SPDX-License-Identifier: MPL-2.0
//! Unlicensed discrete boards and small bank latches
//!
//! ## Used in
//!
//! Eight standard-console mapper IDs from the release census in #2131.
//! Only the 32 + 8 KiB Mi Hun Che assignment of 27 is covered, and both
//! wirings of 285. The older VRC assignment and the A65AS UNIF name, shared
//! by both wirings, do not identify a board reliably \[1]\[3]\[9].
//!
//! ## Overview
//!
//! Writes on M2 latch bank lines. Subor LOGO also samples the PPU bus.
//! No counter, IRQ, audio or battery. Sizes in KiB are from \[9]. A dash
//! means no chip. H/V pads follow the header except where marked latch.
//!
//! ```text
//! Board                  PRG ROM   CHR ROM/RAM  CPU RAM  CIRAM
//!  27 Mi Hun Che              32       8 / -       -     latch
//! 244 C&E Decathlon          128      64 / -       -     pads
//! 285.0 A65AS             128/512      - / 8       -     latch
//! 285.1 JY-066            128/512      - / 8       -     latch
//! 481 Subor 045N             256       - / 8       -     pads
//! 497 Subor LOGO              32       - / 32      8     pads
//! 521 DREAMTECH01            144       - / 8       -     pads
//! 533 Sachen 3014             32      16 / -       -     pads
//! 553 Sachen 3013             16       8 / -       -     pads
//! ```
//!
//! ## Register map
//!
//! ```text
//! CPU address    R/W   D7..D0    Effect
//!  27 $8000       W    .......C  C drives CHR A12 and CIRAM A10
//!     $8001-FFFF  W    ........  CPU A0 drives those same two pins
//! 244 $8000-FFFF  W    .SSSTBBB  permute bank B, T=0 PRG, T=1 CHR
//! 285.0 $8000-FFFF W   SPMOOBBB  S,M mirroring, P,O,B banking
//! 285.1 $8000-FFFF W   SPQOHBBB  S,Q,H mirroring, P,Q,O,B banking
//! 481 $8000-FFFF  W    O....BBB  outer 128 KiB O, inner 16 KiB B
//! 497 $6000-7FFF  RW   RRRRRRRR  unbanked work RAM
//!     $8000-FFFF  W    ......MM  pattern RAM mode
//! 521 $5020       W    ....BBBB  lower 16 KiB PRG bank, mask $F030
//! 533 $8000-FFFF  W    LLLC....  four-bit latch, C drives CHR A13
//!     $E000-EFFF  R    RRRRLLLC  high nibble from ROM, low from latch
//! 553 $8000-BFFF  R    00111010  constant from the buffer
//! ```
//!
//! ## Behaviour and quirks
//!
//! Register behaviour is single-source for each board. ROM is fixed at
//! $8000-$FFFF and patterns at $0000-$1FFF unless specified below.
//!
//! 1. Both pattern tables repeat the selected 4 KiB on 27. The two
//!    outputs must always agree, including after state restore \[1].
//! 2. On 244 the two latches are independent. S0 complements both PRG
//!    bits, S1 exchanges them. For CHR apply the swaps 0/1, 1/2, 2/0 in
//!    order for S0, S1, S2. Code 7 complements all three bits instead.
//!    PRG and CHR windows are 32 and 8 KiB respectively \[2].
//! 3. JY-066 selects the 128 KiB block with Q:O, A65AS with its two O
//!    bits (D4 is PRG A18). On both, with P clear, $8000
//!    selects B, $C000 selects 7. With P set, CPU A14 replaces B0.
//!    S clear selects vertical/horizontal via H on JY-066 and via M on
//!    A65AS. S set selects one screen via Q or M. Smaller chips omit unconnected high lines \[3].
//!    Keeping the block in paired mode on the large chip is policy (U-3908).
//! 4. On 481 both windows follow O. The upper one always selects
//!    inner bank 7, even when the lower one is also on 7 \[4].
//! 5. On 497 the lower 4 KiB always uses page 0. Modes 0/1 map page 1
//!    above it. Modes 2/3 select page 2 plus the tile row's high bits
//!    (PPU A9:A8 sampled at A13 rise). Mode 3 substitutes page 1 for
//!    page 5. Attribute fetches do not supply a new row \[5]. Save the
//!    row even in fixed mode and the previous A13 level in `mode`.
//! 6. The ninth 16 KiB bank on 521 is a separate chip at $C000. Only
//!    the first eight banks wrap at $8000. $5030 misses the latch \[6].
//! 7. The shared write conflict resolver samples the old ROM byte on
//!    244 and 533 \[2]\[7]. On 533 the readback driver wins D3:D0 in
//!    the decoded range, leaving D7:D4 connected to ROM \[7]. Treat
//!    the driver as dominant on every read (policy, U-3908).
//! 8. On 553 only $C000-$FFFF selects ROM. The 74LS244 drives $3A on
//!    the other half. No writes affect either output \[8].
//! 9. Use existing tier-2 registers only. Save bank numbers, the full
//!    285 latch in `prg[0]` and the full 3014 nibble in `chr[0]`.
//!    Cold latches are zero and CPU reset preserves them (policy).
//!
//! ## Known unknowns
//!
//! U-3908 covers latch startup, undocumented conflicts, the 27 assignment,
//! unused 244 code 6, 285 outer lines, LOGO edge cases and 3014 contention.
//!
//! ## References
//!
//! Wiki revisions below were read in the [December 2026 reference](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item).
//!
//! \[1] `NESdev` iNES Mapper 027, rev 23209, Mi Hun Che,
//! `mapper__ines-mapper-027.html:63-66`.
//!
//! \[2] Martin Korth, [Everynes, Mapper 244](https://github.com/kingcons/famiclom/blob/e8e519461af3e35e3278bad22c4ac7ccf22065cd/docs/everynes.txt#L4479-L4499),
//! `docs/everynes.txt:4479-4499`.
//!
//! \[3] `NESdev` NES 2.0 Mapper 285, rev 22915, `mapper__nes-2-0-mapper-285.html:24-77`.
//!
//! \[4] `NESdev` NES 2.0 Mapper 481, rev 22323, `mapper__nes-2-0-mapper-481.html:24-47`.
//!
//! \[5] `NESdev` NES 2.0 Mapper 497, rev 22873, `mapper__nes-2-0-mapper-497.html:24-117`.
//!
//! \[6] `NESdev` NES 2.0 Mapper 521, rev 22137, `mapper__nes-2-0-mapper-521.html:24-49`.
//!
//! \[7] `NESdev` NES 2.0 Mapper 533, rev 8137, `mapper__nes-2-0-mapper-533.html:24-61`.
//!
//! \[8] `NESdev` NES 2.0 Mapper 553, rev 8192, `mapper__nes-2-0-mapper-553.html:24-32`.
//!
//! \[9] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:21342-21349,
//! 22581-22596,22629-22636,23003-23010,27569-27577,27803-27810,29588-29595,
//! 29840-29847,59204-59211`. The last range is a 512 KiB multicart outside
//! the release count. Header evidence only.

use super::{Mirroring, Registers, Tier2Board, hv, one_screen};

fn mirroring_285(submapper: u8, latch: u8) -> Mirroring {
    if latch & 0x80 == 0 {
        let horizontal = if submapper == 0 { 0x20 } else { 8 };
        hv(latch & horizontal != 0)
    } else {
        one_screen(latch & 0x20 != 0)
    }
}

/// Exchange two bank output lines, leaving every other bit alone.
fn exchange(bank: u8, a: u8, b: u8) -> u8 {
    if (bank & a == 0) == (bank & b == 0) {
        bank
    } else {
        bank ^ (a | b)
    }
}

impl Registers {
    pub(super) fn valid_simple_latches(self, mapper: u16, submapper: u8) -> bool {
        match mapper {
            27 => {
                self.only_latches(0, [1, 0]) && self.mirroring == one_screen(self.chr[0] != 0) as u8
            }
            244 => self.only_latches(3, [7, 0]),
            285 => {
                self.only_latches(u8::MAX, [0, 0])
                    && self.mirroring == mirroring_285(submapper, self.prg[0]) as u8
            }
            481 | 521 => self.only_latches(15, [0, 0]),
            497 => self.mode <= 1 && Self { mode: 0, ..self }.only_latches(0, [3, 3]),
            533 => self.only_latches(0, [15, 0]),
            553 => self.only_latches(0, [0, 0]),
            _ => false,
        }
    }

    fn latch_decathlon(&mut self, data: u8) {
        let control = (data >> 4) & 7;
        if data & 8 == 0 {
            let bank = (data & 3) ^ if control & 1 == 0 { 0 } else { 3 };
            self.prg[0] = if control & 2 == 0 {
                bank
            } else {
                exchange(bank, 1, 2)
            };
            return;
        }
        let mut bank = data & 7;
        match control {
            7 => bank ^= 7,
            6 => {} // Unused combination, see U-3908.
            _ => {
                for (enable, a, b) in [(1, 1, 2), (2, 2, 4), (4, 4, 1)] {
                    if control & enable != 0 {
                        bank = exchange(bank, a, b);
                    }
                }
            }
        }
        self.chr[0] = bank;
    }

    /// The two upper PRG lines remain common to both 16 KiB slots.
    pub(super) fn bank_285(&self, submapper: u8, upper: bool) -> usize {
        let latch = self.prg[0];
        let block = (latch >> u8::from(submapper != 0)) & 0x18;
        let inner = if latch & 0x40 != 0 {
            (latch & 6) | u8::from(upper)
        } else if upper {
            7
        } else {
            latch & 7
        };
        usize::from(block | inner)
    }

    pub(super) fn observe_logo(&mut self, addr: u16) {
        let high = addr & 0x2000 != 0;
        if high && self.mode == 0 && addr & 0x03ff < 0x03c0 {
            self.chr[1] = addr.to_be_bytes()[0] & 3;
        }
        self.mode = u8::from(high);
    }

    pub(super) fn logo_chr_bank(&self, slot: usize) -> usize {
        let page = match (slot, self.chr[0], self.chr[1]) {
            (0..=3, _, _) => 0,
            (_, 0 | 1, _) | (_, 3, 3) => 1,
            (_, _, row) => 2 + row,
        };
        usize::from(page) * 4 + slot % 4
    }
}

impl Tier2Board {
    pub(super) fn write_simple_latch(&mut self, addr: u16, value: u8) {
        let submapper = self.config.submapper;
        let regs = &mut self.state.regs;
        match (self.config.mapper, addr) {
            (27, 0x8000..) => {
                let bit = if addr == 0x8000 {
                    value & 1
                } else {
                    u8::from(addr & 1 != 0)
                };
                regs.chr[0] = bit;
                self.set_mirroring(one_screen(bit != 0));
            }
            (244, 0x8000..) => regs.latch_decathlon(value),
            (285, 0x8000..) => {
                regs.prg[0] = value;
                self.set_mirroring(mirroring_285(submapper, value));
            }
            (481, 0x8000..) => regs.prg[0] = ((value >> 4) & 8) | (value & 7),
            (497, 0x8000..) => regs.chr[0] = value & 3,
            (521, _) if addr & 0xf030 == 0x5020 => regs.prg[0] = value & 15,
            (533, 0x8000..) => regs.chr[0] = value >> 4,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_latches_reject_unwired_state_and_inconsistent_outputs() {
        for (mapper, sub) in [
            (27, 0),
            (244, 0),
            (285, 0),
            (285, 1),
            (481, 0),
            (497, 0),
            (521, 0),
            (533, 0),
            (553, 0),
        ] {
            let mut regs = Registers::cold(if mapper == 27 {
                Mirroring::OneScreenLow
            } else {
                Mirroring::Vertical
            });
            assert!(regs.valid_simple_latches(mapper, sub));
            regs.select = 1;
            assert!(!regs.valid_simple_latches(mapper, sub));
            regs.select = 0;
            match mapper {
                27 => regs.chr[0] = 1,
                244 => regs.chr[0] = 8,
                285 => regs.prg[0] = if sub == 0 { 0x20 } else { 8 },
                481 | 521 => regs.prg[0] = 16,
                497 => regs.mode = 2,
                533 => regs.chr[0] = 16,
                _ => regs.prg[0] = 1,
            }
            assert!(!regs.valid_simple_latches(mapper, sub));
        }
    }
}
