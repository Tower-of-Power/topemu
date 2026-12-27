// SPDX-License-Identifier: MPL-2.0
//! Nintendo Campus Challenge 1991, NES-EVENT2 (mapper 555.0)
//!
//! ## Used in
//!
//! The `retroUSB` reproduction \[1]. The original competition board had
//! additional hardware, including a score connection \[3]. This description
//! covers the reproduction only.
//!
//! ## Overview
//!
//! An MMC3 selects banks inside a region chosen by the competition program.
//! The MMC3 scanline interrupt and an M2-driven competition timer operate
//! independently. Software polls the latter. The NES 2.0 entry specifies
//! 512 KiB PRG-ROM, 256 KiB CHR-ROM, 16 KiB volatile PRG memory and 8 KiB
//! CHR-RAM (single-source \[2]). Only 10 KiB of PRG memory is addressed (consensus \[3–5]).
//!
//! ## Register map
//!
//! ```text
//! CPU $5000-$57FF  RW           2 KiB competition work RAM
//!     $5800-$5BFF   W  ....THML run timer, half, pass PRG A17 and A16
//!     $5C00-$5FFF   W  DDDDDDDD second latch, outputs unknown
//!     $5800-$5FFF  R   E1011100 time expired in D7
//!     $6000-$7FFF  RW           8 KiB game RAM
//!     $8000-$FFFF  R            four MMC3 program windows
//!     $8000/$8001   W           bank select and layout / bank data
//!     $A000/$A001   W           CIRAM routing / game RAM protection
//!     $C000/$C001   W           IRQ latch / reload request
//!     $E000/$E001   W           IRQ disable and clear / enable
//! PPU $0000-$1FFF  RW           MMC3 pattern windows, writes to RAM only
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. H drives PRG A18 and normally CHR A17. PRG A15:A13 always come
//!    from the MMC3. M and L independently pass the next two bank bits,
//!    grounding each disabled line. This applies to the fixed banks too
//!    (consensus \[3–5]). The MMC3 retains its registers on region changes.
//! 2. Only H low and M high enable mixed CHR (consensus \[3–5]). In that
//!    mode bank bit 6 selects RAM, addressed by the low three bits.
//!    With bit 6 clear, bit 7 still reaches ROM A17 (single-source \[4]\[5], U-3907).
//!    Otherwise all seven low bits address ROM in half H.
//! 3. The competition RAM is always accessible. Use the MMC3 enable and
//!    write-protect bits for the game RAM (single-source \[5], U-3907).
//!    Keep the second write latch without assigning it any outputs
//!    (single-source \[4]\[5]).
//! 4. T low clears the timer and holds it there. T high counts M2 cycles
//!    without restarting on another high write. Expiry sets D7 until
//!    cleared. It never asserts IRQ (consensus \[3–5]). Keep the terminal count as
//!    the expired state. D6:D0 read as $5C (single-source \[4]\[5], U-3907).
//!    Fix the four switches at 4, the default in \[3] (policy). The limit
//!    is (16 + switches) times 2^25 cycles, about 375 s at NTSC speed.
//! 5. The standard MMC3 handles A12 filtering, IRQ and mirroring \[6].
//!    Reset the timer, both latches and MMC3 together, preserving RAM
//!    (policy from \[3–5], U-3907). Start with horizontal mirroring per \[2] and
//!    the usual zeroed MMC3 banks. In the tier-2 state, `outer` holds
//!    THML, `mode` the second latch and `rom_timer` the elapsed cycles.
//!
//! ## Known unknowns
//!
//! U-3907 covers status pins, latch outputs, RAM gating, CHR A17 and reset.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, [NES 2.0 Mapper 555](https://www.nesdev.org/w/index.php?title=NES_2.0_Mapper_555&oldid=8198).
//!
//! \[2] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:13647-13656`.
//!
//! \[3] `ref: MAME@7dda01a8b9de916b4f3898af4488b2e496ab0957:src/devices/bus/nes/event.cpp:86-106,174-257,264-282,292-295,314-318`.
//!
//! \[4] `ref: Nestopia@7b5c87d8dc3c817211545449683d1fcd897324ca:source/core/board/NstBoardEvent.cpp:271,378-387,435-504`.
//!
//! \[5] `ref: Furbtendulator@421b811e4cfa4c4c4ee89266fdbedef455ef7ada:src/src-mappers/src/iNES/MMC3-based/mapper555.cpp:4-41,48-64,82-91`
//! and `src/src-mappers/src/Hardware/h_MMC3.cpp:25-39,196-209` at that revision.
//!
//! \[6] [MMC3](super::super::mmc3), `crates/top-cart/src/nes/mmc3.rs:2-36`.

use super::{KIB, Mirroring, Registers, Tier2Board};

const RUN: u8 = 8;
const UPPER: u8 = 4;
const SWITCHES: u32 = 4;
const LIMIT: u32 = (16 + SWITCHES) << 25;

impl Registers {
    pub(super) fn valid_event2(self) -> bool {
        self.outer <= 0x0f
            && self.rom_timer <= LIMIT
            && (self.outer & RUN != 0 || self.rom_timer == 0)
            && Self {
                outer: 0,
                mode: 0,
                rom_timer: 0,
                ..self
            } == Self::cold(Mirroring::Horizontal)
    }

    pub(super) fn event2_status(&self) -> u8 {
        if self.rom_timer == LIMIT { 0xdc } else { 0x5c }
    }
}

impl Tier2Board {
    pub(super) fn write_event2(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr {
            0x5800..=0x5bff => {
                regs.outer = value & 0x0f;
                if regs.outer & RUN == 0 {
                    regs.rom_timer = 0;
                }
            }
            0x5c00..=0x5fff => regs.mode = value,
            0x8000..=0xffff => self.state.mmc3.write_tier2(false, addr, value),
            _ => {}
        }
    }

    pub(super) fn tick_event2(&mut self) {
        self.state.mmc3.tick_a12_low();
        let regs = &mut self.state.regs;
        if regs.outer & RUN != 0 && regs.rom_timer < LIMIT {
            regs.rom_timer += 1;
        }
    }

    pub(super) fn event2_prg_bank(&self, slot: usize) -> usize {
        let control = self.state.regs.outer;
        let half = if control & UPPER == 0 { 0 } else { 32 };
        let pass = 7 | (usize::from(control & 3) << 3);
        half + (self.state.mmc3.prg_bank(slot, 64) & pass)
    }

    pub(super) fn event2_chr_location(&self, slot: usize) -> (bool, usize) {
        let bank = usize::from(self.state.mmc3.chr_bank(slot));
        let control = self.state.regs.outer;
        match control & 6 {
            2 if bank & 0x40 != 0 => (true, (bank & 7) * KIB),
            2 => (false, bank * KIB),
            0 => (false, (bank & 0x7f) * KIB),
            _ => (false, (bank | 0x80) * KIB),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tier2State;
    use super::*;

    #[test]
    fn event2_rejects_unwired_registers_and_invalid_mmc3_state() {
        let mut state = Tier2State::cold();
        state.mapper = 555;
        state.regs.outer = 0x0f;
        state.regs.mode = 0xff;
        state.regs.rom_timer = LIMIT;
        assert!(state.valid_shape());
        let mut bad = state;
        bad.regs.outer |= 0x10;
        assert!(!bad.valid_shape());
        bad = state;
        bad.regs.prg[0] = 1;
        assert!(!bad.valid_shape());
        bad = state;
        bad.mmc3.mirroring = Mirroring::FourScreen as u8;
        assert!(!bad.valid_shape());
        state.mmc3.banks[0] = 1;
        assert!(!state.valid_shape());
    }
}
