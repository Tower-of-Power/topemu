// SPDX-License-Identifier: MPL-2.0
//! RAMBO-1, MMC3 and VRC4 boards with extra address decoding
//!
//! ## Used in
//!
//! Six unlicensed boards from #2131. Memory sizes in KiB are from the
//! standard-console entries in \[10]. All use submapper zero.
//!
//! ```text
//! ID   PCB                 PRG ROM   CHR ROM   CHR RAM   Battery RAM
//! 158  Tengen 800037           128       128         -             -
//! 298  TF1201                  128       128         -             -
//! 516  EduBank Cocoma Pack     512       512         -             -
//! 523  Jncota FS005 variant    512       512         -             8
//! 542  Unmarked VRC4 clone     256       512         -             -
//! 544  Waixing FS306           256       512         2             8
//! ```
//!
//! ## Overview
//!
//! Extra gates change the bank outputs or register selects of three
//! existing controllers. M2 clocks CPU writes. Interrupts come from PPU
//! A12 or M2 on 158, A12 on 516/523 and M2 on the VRC4 boards. No audio
//! or bus conflicts. Register evidence is single-source (`NESdev`) unless
//! marked as an inference or model choice below.
//!
//! ## Register map
//!
//! ```text
//! CPU address    Access   Function
//! 158/516/523    W        mask E001 on 158, E011 on 516, E003 on 523
//! $8000/1                 select (C,P,K,index) / bank data
//! $A000/1                 mirroring (516 only) / RAM control (523 only)
//! $C000/1                 IRQ latch / reload (158 D0 selects M2/4)
//! $E000/1                 disable and ack / enable
//! 516 $8010      W        mask 8010, address A3:2 CHR, A1:0 PRG
//! 523 $5010-3    W        mask F013, mode, PRG base, CHR base, extended
//!     $5000-5FFF RW       alternate RAM window via $A001
//!     $6000-7FFF RW       work RAM via $A001
//!
//! VRC4           W        chip A0,A1 from CPU A1,A0 (298), A0,A1 (542),
//!                         A10,A11 (544). Below, x is the chip subaddress.
//! $8xxx/$Axxx             D4:0 select 8 KiB PRG banks 0/1
//! $9000/$9002             D1:0 V/H/low/high, D1 PRG swap (298/542)
//! $B00x-$E00x             two 1 KiB banks per group, x1 selects bank,
//!                         x0 selects low four / high five bits
//! $F00x                   latch low/high nibble, control, acknowledge
//! 542 $6000-7FFF R        fixed PRG bank 15
//!     $D800/$E800 W       mask F800, set/clear pattern CIRAM overlay
//! 544 $6000-7FFF RW       work RAM, always selected
//!     $9C00      W        external select, A2 low, D4:0 PRG bank 2
//!     $9C04-7    W        external select, A2 high, D0 per CIRAM quadrant
//!     PPU $0000-1FFF W    pattern bank number clocks the RAM selector
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. On 158 CHR A17 drives CIRAM A10. Take bit 7 of the bank at the
//!    corresponding pattern address, before folding it into ROM. For
//!    $3000–3EFF keep A12 high (inference from \[13]). Invert
//!    the halves with C. With K clear R0/R1 supply pairs, with K set
//!    use R0/R8/R1/R9. The other half uses R2–5. Ignore $A000 \[1].
//!    Use the existing RAMBO-1 PRG rotation and counter \[2], including
//!    a 31-dot low interval on A12 and a two-M2 delay (one in CPU mode).
//!    The PRG table in \[1] disagrees when P is set (U-3910).
//! 2. On 516 CPU A4 selects the PAL instead of the AX5202P. The low
//!    address nibble replaces the high two bank bits of both ROMs,
//!    even for the last two PRG banks. Data is immaterial \[3]. Both
//!    MMC3 boards use standard IRQs \[4]. A qualified A12 rise after
//!    three low M2 edges reloads or decrements, asserting on enabled zero.
//! 3. On 523 use the FS005 controller \[5]\[6] with H/V pads and its
//!    PPU A10 input grounded. Shift the chip's CHR outputs one line up
//!    and put PPU A10 directly on the ROM. Thus the four 2 KiB banks
//!    come from R0,R1,R2,R4 in extended mode, ignoring R3,R5,RA,RB.
//!    In ordinary mode R0/R1 lose bit zero. This wiring also applies to
//!    outer and NROM modes. R8/R9 replace the two fixed PRG banks in
//!    extended mode. Retain the FS005 $46/$47 exchange, $A001 RAM
//!    configuration and A4 pad policy. Only 8 KiB of RAM is populated,
//!    so all RAM banks alias. There is no pattern RAM.
//! 4. VRC4 \[7] switches $8000 and $A000, fixing the last two 8 KiB
//!    banks unless swapped or overridden. Swap exchanges $8000/$C000.
//!    On 298 and 542 only chip port $9000 controls mirroring and only
//!    $9002 controls swap. Assume $9001 is inert and $9003 has no
//!    external latch on either board (U-3910). This follows \[7] over
//!    the broader tier-1 decode \[14].
//!    IRQ control D2:0 selects direct M2 clock, enable and enable after
//!    ack. A write clears IRQ and resets the 341/3 prescaler, loading
//!    the counter if enabled. Overflow reloads the latch \[8]. TF1201
//!    ($F001 control, $F003 ack) leaves enable alone on ack \[9].
//!    Discard its unused control D0 so it cannot change the state hash.
//! 5. On 542 the extra ROM window is independent of swap. A write
//!    to $D800–DFFF connects CIRAM page 1 to $0C00–0FFF until a write
//!    to $E800–EFFF. The VRC4 still receives those writes (inference).
//!    The underlying CHR register remains writable \[11].
//! 6. FS306 \[12] uses VRC4 external select instead of swap. CPU A1:0
//!    select one of four independent nametables when A2 is high. A PPU
//!    write to a bank with bit 7 set latches bank bits 7,6,4,3,1. Bit 4
//!    disables RAM. Otherwise $80/$82/$88/$8A replace four pages starting
//!    at $28/$00/$4C/$64. $C0/$C2/$C8 replace two at $46/$7C/$04.
//!    $CA selects ROM only. Ignore bit 8 for matching and mirror the two
//!    RAM pages in four-page windows. Power up at $80. Use the reported
//!    extra M2 of IRQ delay (tentative).
//! 7. Use the existing tier-2 state. VRC4 `select` packs CHR bit 8 for
//!    each slot. `mode` holds swap (bit 1) and overlay (bit 0). FS306
//!    uses `outer` for the RAM selector and `nametables[0]` for the four
//!    page bits. Start at zero except for FS005 defaults \[6], the FS306
//!    selector and MMC3 header mirroring. Reset clears IRQ state only
//!    (policy). No new state fields or revisions.
//!
//! ## Known unknowns
//!
//! U-3910 covers startup, RAMBO-1 rotation, clone timing and partial
//! address decoding. U-1149 and U-3480/3481 cover the shared controllers.
//!
//! ## References
//!
//! [NESdev Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[1] iNES 158, rev 21299, `mapper__ines-mapper-158.html:24-26` and
//! RAMBO-1, rev 24679, `mapper__rambo-1.html:144-348`.
//!
//! \[2] Shared RAMBO-1 contract, `crates/top-cart/src/nes/tier2.rs:582-620`.
//!
//! \[3] NES 2.0 516, rev 8088, `mapper__nes-2-0-mapper-516.html:24-35`.
//!
//! \[4] MMC3, rev 24445, `mapper__mmc3.html:148-233,282-351`.
//!
//! \[5] NES 2.0 523, rev 23888, `mapper__nes-2-0-mapper-523.html:24-43`.
//!
//! \[6] iNES 176, rev 24008, `mapper__ines-mapper-176.html:33-90,140-363`,
//! `crates/top-cart/src/nes/tier2/enhanced_mmc3.rs:25-115`.
//!
//! \[7] VRC2 and VRC4, rev 24169, `mapper__vrc2-and-vrc4.html:382-514`.
//!
//! \[8] VRC IRQ, rev 22720, `misc__vrc-irq.html:26-69`.
//!
//! \[9] NES 2.0 298, rev 7772, `mapper__nes-2-0-mapper-298.html:24-26`.
//!
//! \[10] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:21639-21646,
//! 23357-23364,27063-27071,27529-27538,28277-28284,29824-29839`.
//!
//! \[11] NES 2.0 542, rev 8160, `mapper__nes-2-0-mapper-542.html:24-53`.
//!
//! \[12] NES 2.0 544, rev 24263, `mapper__nes-2-0-mapper-544.html:24-98`.
//!
//! \[13] iNES 118, rev 24058, `mapper__ines-mapper-118.html:24-36`.
//!
//! \[14] Tier-1 VRC4 decode, `crates/top-cart/src/nes/mod.rs:969-972`.

use super::{KIB, Mirroring, Registers, Tier2Board, mmc3_boards, vh_screen};

const SWAP: u8 = 2;
const OVERLAY: u8 = 1;

impl Registers {
    pub(super) fn valid_wired_board(self, mapper: u16) -> bool {
        if self.rom_timer != 0 || self.ram_control != 0 || self.nametables[1] != 0 {
            return false;
        }
        let fixed = self.mirroring == Mirroring::OneScreenLow as u8;
        if mapper == 158 {
            return fixed
                && self.select & 0x10 == 0
                && self.mode == 0
                && self.outer == 0
                && self.nametables[0] == 0;
        }
        if self.prg.iter().any(|&bank| bank > 31) {
            return false;
        }
        if mapper == 544 {
            return fixed
                && self.mode == 0
                && self.nametables[0] <= 15
                && mmc3_boards::valid_ram_selector(self.outer);
        }
        let mask = if mapper == 542 { SWAP | OVERLAY } else { SWAP };
        self.mode & !mask == 0
            && self.prg[2] == 0
            && self.nametables[0] == 0
            && self.outer == 0
            && self.mirroring != Mirroring::FourScreen as u8
    }

    fn set_vrc_pattern(&mut self, slot: usize, high: bool, value: u8) {
        let bank = &mut self.chr[slot];
        if high {
            *bank = (*bank & 15) | (value << 4);
            self.select = (self.select & !(1 << slot)) | (((value >> 4) & 1) << slot);
        } else {
            *bank = (*bank & 0xf0) | (value & 15);
        }
    }

    pub(super) fn vrc_pattern(self, slot: usize) -> usize {
        usize::from(self.chr[slot]) | (usize::from((self.select >> slot) & 1) << 8)
    }

    pub(super) const fn swaps_prg(self) -> bool {
        self.mode & SWAP != 0
    }
}

impl Tier2Board {
    pub(super) fn write_vrc_variant(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        let port = match mapper {
            298 => ((addr & 1) << 1) | ((addr >> 1) & 1),
            544 => (addr >> 10) & 3,
            _ => addr & 3,
        };
        let regs = &mut self.state.regs;
        if mapper == 542 {
            match addr & 0xf800 {
                0xd800 => regs.mode |= OVERLAY,
                0xe800 => regs.mode &= !OVERLAY,
                _ => {}
            }
        }
        match addr >> 12 {
            8 => regs.prg[0] = value & 31,
            9 if mapper == 544 && port == 3 => {
                if addr & 4 == 0 {
                    regs.prg[2] = value & 31;
                } else {
                    let bit = addr & 3;
                    let pages = &mut regs.nametables[0];
                    *pages = (*pages & !(1 << bit)) | ((value & 1) << bit);
                }
            }
            9 if mapper != 544 && port == 0 => self.set_mirroring(vh_screen(value)),
            9 if mapper != 544 && port == 2 => regs.mode = (regs.mode & !SWAP) | (value & SWAP),
            10 => regs.prg[1] = value & 31,
            group @ 11..=14 => {
                let slot = usize::from((group - 11) * 2 + (port >> 1));
                regs.set_vrc_pattern(slot, port & 1 != 0, value);
            }
            15 => match port {
                0 | 1 => self.state.irq.vrc4_latch_nibble(value, port == 1, false),
                2 => self.state.irq.vrc4_control(value, mapper),
                _ => self.state.irq.vrc4_ack(mapper != 298),
            },
            _ => {}
        }
    }

    pub(super) fn write_cocoma(&mut self, addr: u16, value: u8) {
        if addr & 0x8010 == 0x8010 {
            self.state.regs.outer = addr.to_le_bytes()[0] & 15;
        } else if addr >= 0x8000 {
            self.state.mmc3.write_tier2(false, addr, value);
        }
    }

    /// Physical console RAM behind the extra CIRAM wiring on 158, 542 and
    /// 544. The debugger must resolve these before applying ordinary mirroring.
    #[must_use]
    pub fn wired_ciram_offset(&self, addr: u16) -> Option<usize> {
        let regs = &self.state.regs;
        let quadrant = usize::from((addr >> 10) & 3);
        let page = match (self.config.mapper, addr) {
            (158, 0x2000..=0x3eff) => self.rambo_chr_bank(usize::from((addr >> 10) & 7)) >> 7,
            (544, 0x2000..=0x3eff) => usize::from((regs.nametables[0] >> quadrant) & 1),
            (542, 0x0c00..=0x0fff) if regs.mode & OVERLAY != 0 => 1,
            _ => return None,
        };
        Some(page * KIB + usize::from(addr & 0x3ff))
    }

    /// The four actual targets are reported separately for irregular layouts.
    pub(super) fn wired_mirroring(&self) -> Mirroring {
        let pages = [0x2000, 0x2400, 0x2800, 0x2c00]
            .map(|addr| self.wired_ciram_offset(addr).unwrap_or(0) / KIB);
        match pages {
            [0, 0, 0, 0] => Mirroring::OneScreenLow,
            [1, 1, 1, 1] => Mirroring::OneScreenHigh,
            [0, 0, 1, 1] | [1, 1, 0, 0] => Mirroring::Horizontal,
            _ => Mirroring::Vertical,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Mirroring, Tier2State};

    #[test]
    fn wired_board_states_reject_unconnected_latches() {
        for mapper in [158, 298, 516, 523, 542, 544] {
            let mut state = Tier2State::cold();
            state.mapper = mapper;
            match mapper {
                158 | 544 => state.regs.mirroring = Mirroring::OneScreenLow as u8,
                523 => state.cold_8025(),
                _ => {}
            }
            if mapper == 544 {
                state.regs.outer = 0x80;
            }
            assert!(state.valid_shape());
            match mapper {
                158 => state.regs.select = 0x10,
                298 => state.regs.mode = 1,
                516 => state.regs.outer = 16,
                523 => state.regs.ram_control = 0x80,
                542 => state.regs.prg[2] = 1,
                _ => state.regs.nametables[0] = 16,
            }
            assert!(!state.valid_shape());
        }
    }
}
