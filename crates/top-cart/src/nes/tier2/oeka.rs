// SPDX-License-Identifier: MPL-2.0
//! Bandai Oeka Kids, 74x161, 74x02 and 74x74 (mapper 96.0)
//!
//! ## Used in
//!
//! Two Japanese Famicom drawing and learning cartridges \[1]\[2]. The tablet
//! plugs into the console expansion port. Its serial interface is separate
//! from the cartridge pins \[4].
//!
//! ## Overview
//!
//! A CPU latch selects a 32 KiB quarter of the 128 KiB program ROM and a
//! 16 KiB half of the 32 KiB pattern RAM. A second latch uses the tile row
//! on the PPU bus to select patterns within that half. CIRAM A10 follows
//! PPU A10 (vertical mirroring). There is no work RAM or IRQ \[1]\[2].
//!
//! ## Register map
//!
//! ```text
//! CPU $8000-$FFFF  W  .....CPP   C = CHR A14, PP = PRG A16:A15
//! PPU $2000-$2FFF     on entry  capture PPU A9:A8
//! PPU $0000-$0FFF  RW           selected 4 KiB of half C
//! PPU $1000-$1FFF  RW           first physical 4 KiB of half C
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. ROM remains enabled during writes (single-source \[1]). The shared
//!    conflict resolver ANDs the CPU data with the old bank's byte before
//!    updating either output of the 161.
//! 2. The 74x74 clocks when A13 becomes high with A12 low, or when A12
//!    falls with A13 high. It samples once on entry to $2xxx, including
//!    from $3xxx, even without a read or write strobe (consensus \[1]\[3]).
//!    A following attribute fetch in the same window cannot clock it.
//!    Save the previous decoder level in `mode` along with the captured
//!    pair in `chr[0]`. The CPU controls `prg[0]` and `chr[1]` independently.
//! 3. The two NOR gates invert the captured bits for the lower table and
//!    force both outputs low for the upper table (single-source \[1]).
//!    In physical RAM order the lower pages run 3, 2, 1, 0. Logical page 3
//!    therefore aliases the upper table, including after changing halves.
//! 4. Start with zero latches and the decoder low. Keep them across CPU
//!    reset (tier-2 policy, U-3906).
//!
//! ## Known unknowns
//!
//! U-3906 tracks cold latch levels and the effect of reset on the PPU pins.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, [iNES Mapper 096](https://www.nesdev.org/w/index.php?title=INES_Mapper_096&oldid=24545),
//! Registers and Hardware.
//!
//! \[2] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:6178-6193`.
//!
//! \[3] `ref: ares@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/fc/cartridge/board/bandai-oeka.cpp:20-44,50-60`
//! (logical page numbering).
//!
//! \[4] `NESdev` Wiki, [Oeka Kids tablet](https://www.nesdev.org/w/index.php?title=Oeka_Kids_tablet&oldid=23824).

use super::{Mirroring, Registers};

impl Registers {
    pub(super) fn latch_oeka(&mut self, data: u8) {
        self.prg[0] = data & 3;
        self.chr[1] = (data >> 2) & 1;
    }

    pub(super) fn observe_oeka(&mut self, addr: u16) {
        let selected = addr & 0x3000 == 0x2000;
        if selected && self.mode == 0 {
            self.chr[0] = addr.to_be_bytes()[0] & 3;
        }
        self.mode = u8::from(selected);
    }

    /// The two NOR outputs are physical RAM A13:A12.
    pub(super) fn oeka_chr_bank(&self, slot: usize) -> usize {
        let page = if slot < 4 { self.chr[0] ^ 3 } else { 0 };
        usize::from(self.chr[1]) * 16 + usize::from(page) * 4 + slot % 4
    }

    pub(super) fn valid_oeka(self) -> bool {
        self.mirroring == Mirroring::Vertical as u8
            && self.mode <= 1
            && Self { mode: 0, ..self }.only_latches(3, [3, 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oeka_rejects_unwired_latch_bits_and_invalid_decoder_levels() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        regs.latch_oeka(0xff);
        regs.observe_oeka(0x2fff);
        assert!(regs.valid_oeka());
        let mut bad = regs;
        bad.chr[0] = 4;
        assert!(!bad.valid_oeka());
        bad = regs;
        bad.chr[1] = 2;
        assert!(!bad.valid_oeka());
        bad = regs;
        bad.prg[0] = 4;
        assert!(!bad.valid_oeka());
        regs.mode = 2;
        assert!(!regs.valid_oeka());
    }
}
