// SPDX-License-Identifier: MPL-2.0
//! Future Media (mapper 117)
//!
//! ## Used in
//!
//! Unlicensed Taiwanese cartridges with 128 or 256 KiB each of PRG and
//! CHR ROM. Both chips have the same size, with no RAM or battery \[1].
//!
//! ## Overview
//!
//! M2 writes select banks and nametable wiring. A scanline down-counter
//! drives IRQ. No audio. Consensus on banking \[2]\[3], single-source
//! for mirroring and the distinct IRQ ports \[2].
//!
//! ## Register map
//!
//! ```text
//! CPU write     Data        Function
//! $8000-8002    PPPP PPPP   8 KiB PRG slots at $8000, $A000 and $C000
//! $A000-A007    CCCC CCCC   1 KiB CHR slots starting at PPU $0000
//! $C001         LLLL LLLL   scanline latch
//! $C002         ........    acknowledge
//! $C003         ........    load counter from latch
//! $D000         .... ...M   CIRAM A10 from PPU A10 (0) or A11 (1)
//! $E000         .... ...E   enable counting and IRQ, acknowledge
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. The last 8 KiB of PRG always supplies the vectors. Ignore bank
//!    bits above each populated chip's address width \[1]\[2]\[3].
//! 2. Use the separate latch and load strobes of \[2]. The same value
//!    was observed on both in \[3]. Loading starts a new interval. Only
//!    $C002 and $E000 clear a request. Unassigned ports do nothing.
//! 3. Model the scanline clock of \[3] with the MMC3 filter \[4]: a PPU
//!    A12 rise following three low M2 samples. Count enabled nonzero
//!    intervals down to zero once. This clock and terminal behaviour
//!    are provisional. Reset clears the shared IRQ state and preserves
//!    the bank and mirroring latches, initially zero (policy).
//!
//! ## Known unknowns
//!
//! U-3912 covers IRQ timing, register aliases, conflicts and startup.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob 6984216187b7e7aa7d903f9a177645dcbf402b1f, `nes20db.xml:22546-22553`
//! and `nes20db.xml:22961-22968`.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] iNES Mapper 117, revision 24692, `mapper__ines-mapper-117.html:24-100`.
//!
//! \[3] Martin Korth, [Everynes, Future](https://github.com/kingcons/famiclom/blob/e8e519461af3e35e3278bad22c4ac7ccf22065cd/docs/everynes.txt#L4056-L4082),
//! `docs/everynes.txt:4056-4082`.
//!
//! \[4] MMC3, revision 24445, `mapper__mmc3.html:345-347`.

use super::{Mirroring, Registers, Tier2Board, hv};

impl Registers {
    pub(super) fn valid_future_media(mut self) -> bool {
        self.prg = [0; 3];
        self.chr = [0; 8];
        self == Self::cold(Mirroring::Horizontal) || self == Self::cold(Mirroring::Vertical)
    }
}

impl Tier2Board {
    pub(super) fn write_future_media(&mut self, addr: u16, value: u8) {
        match addr {
            0x8000..=0x8002 => self.state.regs.prg[usize::from(addr & 3)] = value,
            0xa000..=0xa007 => self.state.regs.chr[usize::from(addr & 7)] = value,
            0xd000 => self.set_mirroring(hv(value & 1 != 0)),
            0xc001..=0xc003 | 0xe000 => self.state.irq.write_future_media(addr, value),
            _ => {}
        }
    }
}
