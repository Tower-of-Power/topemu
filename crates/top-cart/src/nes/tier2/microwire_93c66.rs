// SPDX-License-Identifier: MPL-2.0
//! Dongda PEC-9588 / Yancheng cy2000-3 (mapper 164) and Yancheng YC-03-09
//! (mapper 558) with 93C66 Microwire serial EEPROM.
//!
//! ## Used in
//!
//! Unlicensed Chinese role-playing and educational cartridges. Chip sizes
//! in KiB (EEPROM in bytes) from the standard-console census in \[1]:
//!
//! ```text
//! Mapper  Board              PRG ROM     CHR RAM   Work RAM     Save chip
//! 164.0   PEC-9588/cy2000-3  512-1024    8         0 / 2 / 8    512 B 93C66
//! 558.0   Yancheng YC-03-09  512-1024    8         -            8 KiB SRAM or
//!                                                               512 B 93C66
//! ```
//!
//! ## Overview
//!
//! Both boards decode registers across `$5000-$55FF` and use 8 KiB unbanked
//! CHR-RAM, no IRQ and no bus conflicts \[2]\[3]. Mapper 164 pairs a `UxROM` /
//! `BxROM` PRG switch with the 1 bpp pattern-table mode also seen on PEC-586
//! \[4] and an inverted 93C66 data readback \[2]. Mapper 558 drops `UxROM`
//! and 1 bpp mode, reverses CPU D0/D1 on the PCB (inverted `$5300.0` swap
//! polarity compared to mapper 163), reads 93C66 DO non-inverted, and uses
//! NES 2.0 PRG-NVRAM size (512 B vs 8 KiB) to distinguish the EEPROM and
//! battery SRAM board populations \[3].
//!
//! Register evidence is single-source (`NESdev`) per board \[2]\[3]; the
//! 93C66 512x8-bit (`ORG = GND`) serial protocol follows the official
//! Microchip datasheet \[5].
//!
//! ## Register map
//!
//! ```text
//! CPU port      Mask   R/W  Bits        Function
//! 164 $5000     FF00   W    CSQM PPPp   C=1 bpp, S/Q/M=PRG mode & mirroring,
//!                                       PPPp=PRG A18..A14 (M=0) or A18..A15 (M=1)
//! 164 $5100     FF00   W    .... ..PP   PRG A20..A19
//! 164 $5200     FF00   W    .T.S .C.D   S=CS, C=CLK, D=DI (T=#2 CS, unpopulated)
//! 164 $5300     FF00   W    M... ....   Mirroring when $5000.4=1 (0=H, 1=V)
//! 164 $5500     FF00   R    .... .A..   Inverted 93C66 DO on bit 2
//!
//! 558 $5000     FF00   W    .... PPPP   PRG A18..A15 (D0/D1 swapped if $5300.0=0)
//! 558 $5100     FB00   W    .... ..PP   PRG A20..A19 (D0/D1 swapped if $5300.0=0)
//! 558 $5200     FF00   W    .... .SDC   CS=D2; post-swap CLK=D1, DI=D0
//! 558 $5300     FF00   W    .... .A.B   A=0 forces PRG A16:A15=11; B=0 swaps D0/D1
//! 558 $5500     FF00   R    .... .A..   Non-inverted 93C66 DO on bit 2
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset (`single-source` \[2]\[3]).** Both boards clear all banking
//!    and control registers to `$00` on console reset. Mapper 164 therefore
//!    resets into `UxROM` mode (`M = 0`, `S = 0`) with 16 KiB bank `31` (`$1F`)
//!    at `$C000-$FFFF` and vertical mirroring; mapper 558 resets with
//!    `$5300.2 = 0`, forcing 32 KiB bank `3` at `$8000-$FFFF`. Dropping `CS`
//!    on reset aborts any in-flight Microwire transfer while retaining EEPROM
//!    array contents and `EWEN` (policy, `U-3913`).
//! 2. **Mapper 164 PRG and 1 bpp CHR (`single-source` \[2]).** With `M = 0`,
//!    `$8000-$BFFF` maps 16 KiB bank `(high << 5) | QPPPp` and `$C000-$FFFF`
//!    maps `(high << 5) | 0x1F` (`S = 0`) or `(high << 5) | 0x1C | ((p & 1) << 1)`
//!    (`S = 1`), with vertical mirroring forced. With `M = 1`, `$8000-$FFFF`
//!    maps 32 KiB bank `(high << 4) | PPPp` and `$5300.7` selects horizontal
//!    (`0`) or vertical (`1`) mirroring. With `C = 1`, pattern-table accesses
//!    replace `CHR A12` and `CHR A3` with `PPU A9` and `PPU A0` latched on
//!    the last rising edge of `PPU A13` \[2]\[4].
//! 3. **Mapper 558 D0/D1 swap and `$5300` bit positions (`single-source` \[3]).**
//!    The wiki text confirms bit 0 (`$5300.0`) controls D0/D1 swapping on
//!    writes to `$5000-$5200` (`0` = swap, `1` = pass through) and bit 2
//!    (`$5300.2`) gates `PRG A16:A15` (`0` = forced `11`, `1` = from `$5000`),
//!    matching the shared ASIC layout of mappers 162/163. On `$5200`, applying
//!    the D0/D1 swap first yields `D2 = CS`, `D1 = CLK`, `D0 = DI` in both
//!    modes \[3]. Changing `$5300.0` does not alter already-latched values.
//! 4. **93C66 (`ORG = GND`, 512 × 8-bit) protocol (`official` \[5]).**
//!    Rising `CLK` while `CS = 1` captures `DI` (MSB first) and shifts `DO`.
//!    After a start bit `1`, 2 opcode bits and 9 address bits select:
//!    `10` = `READ` (drives dummy `0` on `A0` rising edge, then `D7..D0`,
//!    auto-incrementing address with 512-byte wrap while `CS` stays high);
//!    `01` = `WRITE` (8 data bits); `11` = `ERASE` (writes `$FF`);
//!    `00` + `A8:A7` = `00` `EWDS`, `11` `EWEN`, `10` `ERAL`, `01` `WRAL`.
//!    Programming completes immediately in M2 time so `DO = 1` (ready) once
//!    the command clocks in (`U-3913`). Virgin EEPROM starts erased (`$FF`).
//!    When no EEPROM is populated (8 KiB SRAM `558.0`), `$5500` reads return
//!    open bus (`U-3913`).
//! 5. **State layout (zero schema changes).** `prg[0..3]` store `$5000`,
//!    `$5100`, `$5300`; `select` stores the 1 bpp latch on 164; `ram_control`
//!    stores the `$5200` pin latch; `chr[0..5]` store the 93C66 flags/phase,
//!    bit counter, 11-bit opcode+address, and 8-bit data shift register.
//!    On 164, `prg_ram` (key 1) holds the durable 512 B EEPROM and `auxiliary`
//!    (key 3) holds optional volatile 2 KiB or 8 KiB CPU work RAM.
//!
//! ## Known unknowns
//!
//! `U-3913` covers 93C66 write-busy duration, `$5500` readback without an
//! EEPROM, unpopulated second-EEPROM CS on 164, and 1 bpp PPU write gating.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:24540-24548`,
//! `24707-24715`, `24979-24996`, `25237-25245`, `25443-25451`, `25751-25759`,
//! `27299-27327`, `27336-27371`, `27492-27500`.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] iNES Mapper 164, revision `22865`, `mapper__ines-mapper-164.html:24-110`.
//!
//! \[3] NES 2.0 Mapper 558, revision `23362`, `mapper__nes-2-0-mapper-558.html:24-120`.
//!
//! \[4] NES 2.0 Mapper 257, revision `23118`, `crates/top-cart/src/nes/tier2/education.rs:111-128`.
//!
//! \[5] Microchip Technology, *93AA66A/B/C, 93LC66A/B/C, 93C66A/B/C 4K Microwire
//! Compatible Serial EEPROM* (`DS21795`), §§2–3 (instruction set, ORG=GND 8-bit
//! organization, sequential read and EWEN/EWDS).

use top_state::MemBlock;

use super::{KIB, Mirroring, Registers, Tier2Board, hv};

const MW_EWEN: u8 = 0x01;
const MW_DO_HIGH: u8 = 0x02;
const MW_PREV_CS: u8 = 0x04;
const MW_PREV_CLK: u8 = 0x08;
const MW_PHASE_SHIFT: u8 = 4;
const MW_PHASE_MASK: u8 = 0x70;

const PHASE_IDLE: u8 = 0;
const PHASE_CMD: u8 = 1;
const PHASE_DATA_IN: u8 = 2;
const PHASE_DATA_OUT: u8 = 3;
const PHASE_DONE: u8 = 4;

const EEPROM_BYTES: usize = 512;
const MODE_A: u8 = 4;
const MODE_B: u8 = 1;

impl Registers {
    pub(super) fn power_microwire(&mut self, has_eeprom: bool) {
        if has_eeprom {
            self.chr[0] = MW_DO_HIGH;
        }
    }

    pub(super) fn valid_microwire_board(self, mapper: u16) -> bool {
        if self.outer != 0
            || self.mode != 0
            || self.nametables != [0; 2]
            || self.rom_timer != 0
            || self.chr[5..] != [0; 3]
        {
            return false;
        }
        let regs_ok = if mapper == 164 {
            let expected_mirror = if self.prg[0] & 0x10 == 0 {
                Mirroring::Vertical
            } else {
                hv(self.prg[2] & 0x80 == 0)
            };
            self.prg[1] <= 3
                && self.prg[2] & !0x80 == 0
                && self.select <= 7
                && self.ram_control & !0x15 == 0
                && self.mirroring == expected_mirror as u8
        } else {
            self.prg[0] <= 15
                && self.prg[1] <= 3
                && self.prg[2] & !(MODE_A | MODE_B) == 0
                && self.select == 0
                && self.ram_control <= 7
                && (self.mirroring == Mirroring::Horizontal as u8
                    || self.mirroring == Mirroring::Vertical as u8)
        };
        if !regs_ok {
            return false;
        }
        if self.chr[..5] == [0; 5] {
            // Unpopulated EEPROM (allowed on 558 8 KiB SRAM or 164 without EEPROM).
            return true;
        }
        let flags = self.chr[0];
        let phase = (flags & MW_PHASE_MASK) >> MW_PHASE_SHIFT;
        let bits = self.chr[1];
        let cmd_lo = self.chr[2];
        let cmd_hi = self.chr[3];
        let shift = self.chr[4];
        if flags & 0x80 != 0 || phase > PHASE_DONE || cmd_hi > 7 {
            return false;
        }
        if flags & MW_PREV_CS == 0 && (phase != PHASE_IDLE || flags & MW_DO_HIGH == 0) {
            return false;
        }
        match phase {
            PHASE_IDLE | PHASE_DONE => bits == 0 && cmd_lo == 0 && cmd_hi == 0 && shift == 0,
            PHASE_CMD => bits <= 10 && shift == 0,
            PHASE_DATA_IN | PHASE_DATA_OUT => bits <= 7,
            _ => false,
        }
    }

    pub(super) const fn microwire_do_high(&self) -> bool {
        self.chr[0] & MW_DO_HIGH != 0
    }

    fn set_mw_phase(&mut self, phase: u8) {
        self.chr[0] = (self.chr[0] & !MW_PHASE_MASK) | (phase << MW_PHASE_SHIFT);
    }

    fn set_mw_do(&mut self, high: bool) {
        if high {
            self.chr[0] |= MW_DO_HIGH;
        } else {
            self.chr[0] &= !MW_DO_HIGH;
        }
    }

    fn mw_cmd(&self) -> u16 {
        u16::from_le_bytes([self.chr[2], self.chr[3]])
    }

    fn set_mw_cmd(&mut self, cmd: u16) {
        let [lo, hi] = (cmd & 0x07ff).to_le_bytes();
        self.chr[2] = lo;
        self.chr[3] = hi;
    }

    /// Drive 93C66 (`ORG = GND`, 512 × 8-bit) serial pins `(cs, clk, di)`.
    pub(super) fn clock_93c66(&mut self, mem: &mut MemBlock, cs: bool, clk: bool, di: bool) {
        let prev_cs = self.chr[0] & MW_PREV_CS != 0;
        let prev_clk = self.chr[0] & MW_PREV_CLK != 0;
        self.chr[0] = (self.chr[0] & !(MW_PREV_CS | MW_PREV_CLK))
            | if cs { MW_PREV_CS } else { 0 }
            | if clk { MW_PREV_CLK } else { 0 };
        if !cs {
            self.set_mw_phase(PHASE_IDLE);
            self.chr[1] = 0;
            self.chr[2] = 0;
            self.chr[3] = 0;
            self.chr[4] = 0;
            self.set_mw_do(true);
            return;
        }
        if !prev_cs {
            // Fresh CS rising edge starts an instruction frame.
            self.set_mw_phase(PHASE_IDLE);
            self.chr[1] = 0;
            self.chr[2] = 0;
            self.chr[3] = 0;
            self.chr[4] = 0;
            self.set_mw_do(true);
        }
        if prev_clk || !clk {
            return;
        }
        // Rising edge of CLK while CS is high.
        let phase = (self.chr[0] & MW_PHASE_MASK) >> MW_PHASE_SHIFT;
        match phase {
            PHASE_IDLE => {
                if di {
                    self.set_mw_phase(PHASE_CMD);
                    self.chr[1] = 0;
                    self.chr[2] = 0;
                    self.chr[3] = 0;
                    self.chr[4] = 0;
                }
            }
            PHASE_CMD => {
                let next_cmd = (self.mw_cmd() << 1) | u16::from(di);
                self.set_mw_cmd(next_cmd);
                self.chr[1] += 1;
                if self.chr[1] == 11 {
                    self.finish_93c66_cmd(mem, next_cmd);
                }
            }
            PHASE_DATA_IN => {
                self.chr[4] = (self.chr[4] << 1) | u8::from(di);
                self.chr[1] += 1;
                if self.chr[1] == 8 {
                    let data = self.chr[4];
                    let cmd = self.mw_cmd();
                    let op = cmd >> 9;
                    let addr = usize::from(cmd & 0x01ff);
                    if self.chr[0] & MW_EWEN != 0 {
                        if op == 1 {
                            let _ = mem.set(addr, data);
                        } else if op == 0 {
                            let _ = mem.fill(0, EEPROM_BYTES, data);
                        }
                    }
                    self.enter_93c66_done();
                }
            }
            PHASE_DATA_OUT => {
                let bit = self.chr[4] & 0x80 != 0;
                self.set_mw_do(bit);
                self.chr[4] <<= 1;
                self.chr[1] += 1;
                if self.chr[1] == 8 {
                    self.chr[1] = 0;
                    let next_addr = (usize::from(self.mw_cmd() & 0x01ff) + 1) % EEPROM_BYTES;
                    let next_cmd = (self.mw_cmd() & 0x0600) | u16::try_from(next_addr).unwrap_or(0);
                    self.set_mw_cmd(next_cmd);
                    self.chr[4] = mem.get(next_addr).unwrap_or(0xff);
                }
            }
            _ => {}
        }
    }

    fn finish_93c66_cmd(&mut self, mem: &mut MemBlock, cmd: u16) {
        let op = cmd >> 9;
        let addr = usize::from(cmd & 0x01ff);
        let ewen = self.chr[0] & MW_EWEN != 0;
        match op {
            2 => {
                // READ: output dummy 0 bit on A0 rising edge, then shift D7..D0.
                self.set_mw_phase(PHASE_DATA_OUT);
                self.chr[1] = 0;
                self.chr[4] = mem.get(addr).unwrap_or(0xff);
                self.set_mw_do(false);
            }
            1 => {
                // WRITE: receive 8 data bits.
                self.set_mw_phase(PHASE_DATA_IN);
                self.chr[1] = 0;
                self.chr[4] = 0;
                self.set_mw_do(true);
            }
            3 => {
                // ERASE: program addressed byte to $FF if write-enabled.
                if ewen {
                    let _ = mem.set(addr, 0xff);
                }
                self.enter_93c66_done();
            }
            _ => match (addr >> 7) & 3 {
                0 => {
                    // EWDS
                    self.chr[0] &= !MW_EWEN;
                    self.enter_93c66_done();
                }
                3 => {
                    // EWEN
                    self.chr[0] |= MW_EWEN;
                    self.enter_93c66_done();
                }
                2 => {
                    // ERAL
                    if ewen {
                        let _ = mem.fill(0, EEPROM_BYTES, 0xff);
                    }
                    self.enter_93c66_done();
                }
                _ => {
                    // WRAL: receive 8 data bits to write across entire array.
                    self.set_mw_phase(PHASE_DATA_IN);
                    self.chr[1] = 0;
                    self.chr[4] = 0;
                    self.set_mw_do(true);
                }
            },
        }
    }

    fn enter_93c66_done(&mut self) {
        self.set_mw_phase(PHASE_DONE);
        self.chr[1] = 0;
        self.chr[2] = 0;
        self.chr[3] = 0;
        self.chr[4] = 0;
        self.set_mw_do(true);
    }

    pub(super) fn reset_microwire(&mut self, has_eeprom: bool) {
        self.prg = [0; 3];
        self.ram_control = 0;
        if has_eeprom {
            let ewen = self.chr[0] & MW_EWEN;
            self.chr = [0; 8];
            self.chr[0] = ewen | MW_DO_HIGH;
        }
    }

    pub(super) fn prg_bank_164(&self, upper: bool) -> usize {
        let low = self.prg[0];
        let high = usize::from(self.prg[1] & 3);
        if low & 0x10 != 0 {
            // BxROM 32 KiB mode: PRG A18..A15 = PPPp, PRG A14 = CPU A14.
            (high << 5) | (usize::from(low & 0x0f) << 1) | usize::from(upper)
        } else if !upper {
            // UxROM lower 16 KiB: PRG A18..A14 = QPPPp.
            let inner = usize::from((low & 0x0f) | ((low & 0x20) >> 1));
            (high << 5) | inner
        } else if low & 0x40 != 0 {
            // UxROM upper 16 KiB, S=1: PRG A18..A14 = 111p0 (0x1C or 0x1E).
            (high << 5) | 0x1c | (usize::from(low & 1) << 1)
        } else {
            // UxROM upper 16 KiB, S=0: PRG A18..A14 = 11111 (0x1F).
            (high << 5) | 0x1f
        }
    }

    pub(super) fn prg_bank_558(&self) -> usize {
        let low = if self.prg[2] & MODE_A != 0 {
            self.prg[0] & 3
        } else {
            3
        };
        (usize::from(self.prg[1] & 3) << 4) | usize::from((self.prg[0] & 0x0c) | low)
    }
}

impl Tier2Board {
    pub(super) const fn has_93c66(&self) -> bool {
        matches!(self.config.mapper, 164 | 558) && self.config.prg_ram == EEPROM_BYTES
    }

    pub(super) fn write_microwire_board(&mut self, addr: u16, value: u8) {
        if self.config.mapper == 164 {
            match addr & 0xff00 {
                0x5000 => {
                    self.state.regs.prg[0] = value;
                    let mirror = if value & 0x10 == 0 {
                        Mirroring::Vertical
                    } else {
                        hv(self.state.regs.prg[2] & 0x80 == 0)
                    };
                    self.set_mirroring(mirror);
                }
                0x5100 => self.state.regs.prg[1] = value & 3,
                0x5200 => {
                    self.state.regs.ram_control = value & 0x15;
                    if self.has_93c66()
                        && let Some(eeprom) = &mut self.prg_ram
                    {
                        self.state.regs.clock_93c66(
                            eeprom,
                            value & 0x10 != 0,
                            value & 0x04 != 0,
                            value & 0x01 != 0,
                        );
                    }
                }
                0x5300 => {
                    self.state.regs.prg[2] = value & 0x80;
                    if self.state.regs.prg[0] & 0x10 != 0 {
                        self.set_mirroring(hv(value & 0x80 == 0));
                    }
                }
                _ => {}
            }
            return;
        }
        // Mapper 558: swap D0/D1 on $5000-$5200 when $5300.0 == 0.
        let swapped = if self.state.regs.prg[2] & MODE_B == 0 {
            (value & !3) | ((value & 1) << 1) | ((value >> 1) & 1)
        } else {
            value
        };
        if addr & 0xfb00 == 0x5100 {
            self.state.regs.prg[1] = swapped & 3;
            return;
        }
        match addr & 0xff00 {
            0x5000 => self.state.regs.prg[0] = swapped & 15,
            0x5200 => {
                if self.has_93c66() {
                    let pins = swapped & 7;
                    self.state.regs.ram_control = pins;
                    if let Some(eeprom) = &mut self.prg_ram {
                        self.state.regs.clock_93c66(
                            eeprom,
                            pins & 4 != 0,
                            pins & 2 != 0,
                            pins & 1 != 0,
                        );
                    }
                }
            }
            0x5300 => self.state.regs.prg[2] = value & (MODE_A | MODE_B),
            _ => {}
        }
    }

    /// Bit 2 of CPU `$5500` on 93C66-equipped boards (inverted on 164, non-inverted on 558).
    pub(super) fn read_microwire_port(&self, addr: u16) -> Option<u8> {
        if !self.has_93c66() || addr & 0xff00 != 0x5500 {
            return None;
        }
        let high = self.state.regs.microwire_do_high();
        let driven = if self.config.mapper == 164 {
            !high
        } else {
            high
        };
        Some(if driven { 4 } else { 0 })
    }

    pub(super) fn reset_microwire_board(&mut self) {
        let has_eeprom = self.has_93c66();
        self.state.regs.reset_microwire(has_eeprom);
        if self.config.mapper == 164 {
            self.set_mirroring(Mirroring::Vertical);
        }
    }

    pub(super) fn microwire_prg_offset(&self, addr: u16) -> usize {
        let offset = if self.config.mapper == 164 {
            let bank16 = self.state.regs.prg_bank_164(addr >= 0xc000);
            bank16 * 16 * KIB + usize::from(addr & 0x3fff)
        } else {
            let bank32 = self.state.regs.prg_bank_558();
            bank32 * 32 * KIB + usize::from(addr & 0x7fff)
        };
        offset % self.prg.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microwire_states_validate_and_reject_invalid_fields() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        regs.power_microwire(true);
        assert!(regs.valid_microwire_board(164));
        assert!(regs.valid_microwire_board(558));

        // 164 rejects horizontal mirroring while in UxROM mode ($5000.4 == 0).
        regs.mirroring = Mirroring::Horizontal as u8;
        assert!(!regs.valid_microwire_board(164));
        assert!(regs.valid_microwire_board(558));

        // Phase > PHASE_DONE is rejected.
        regs.mirroring = Mirroring::Vertical as u8;
        regs.chr[0] = (5 << MW_PHASE_SHIFT) | MW_PREV_CS | MW_DO_HIGH;
        assert!(!regs.valid_microwire_board(164));
        assert!(!regs.valid_microwire_board(558));

        // Active phase while CS is low is rejected.
        regs.chr[0] = (PHASE_CMD << MW_PHASE_SHIFT) | MW_DO_HIGH;
        assert!(!regs.valid_microwire_board(164));
    }
}
