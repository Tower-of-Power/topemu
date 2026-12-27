// SPDX-License-Identifier: MPL-2.0
//! J.Y. Company ASIC (`Mappers 90.0, 209.0, 211.0`).
//!
//! # Used in
//!
//! Unlicensed Famicom / NES cartridges built around the J.Y. Company custom
//! ASIC (18 catalogue entries across mappers `90`, `209` and `211`, plus larger
//! multicarts up to `2048 KiB` PRG-ROM and `2048 KiB` CHR-ROM) \[1]\[2]\[5].
//!
//! # Overview
//!
//! One custom ASIC provides four PRG banking modes (32 KiB, 16 KiB, 8 KiB, and
//! bit-reversed 8 KiB) with an optional `$6000–$7FFF` PRG-ROM window, four CHR
//! banking modes (8, 4, 2, and 1 KiB) with 16-bit bank registers or 256 KiB
//! outer blocks, per-quadrant CIRAM / CHR-ROM nametables, an 8×8 unsigned
//! multiplier, a 1-byte scratch register, and a prescaled 8-bit IRQ counter
//! driven by CPU `M2`, unfiltered PPU `A12` rises, PPU reads, or CPU writes
//! \[1]\[2]\[3]\[4]\[5] (`consensus`).
//!
//! The three mapper numbers select jumper/silicon variants of the same ASIC:
//!
//! - **Mapper `90.0`:** Extended nametable control permanently disabled (uses
//!   `$D001` standard mirroring only) and no MMC2-style `$FD8`/`$FE8` CHR
//!   latches \[1]\[2]\[3]\[4] (`consensus`).
//! - **Mapper `209.0`:** Extended nametable control gated by `$D000` bit `5`,
//!   plus MMC2-style `$0FD8`/`$0FE8` and `$1FD8`/`$1FE8` 4 KiB CHR latches
//!   \[1]\[2]\[3]\[4] (`consensus`).
//! - **Mapper `211.0`:** Extended nametable control permanently enabled
//!   regardless of `$D000` bit `5`, without MMC2-style CHR latches
//!   \[1]\[2]\[3]\[4] (`consensus`).
//!
//! # Register / port map
//!
//! CPU `$5000–$5FFF` decodes with mask `$F803`. CPU `$8000–$DFFF` decodes with
//! mask `$F007` (PRG and mode registers repeat every 4 bytes). No bus
//! conflicts \[1]\[2]\[3].
//!
//! ```text
//! Addr         R/W  Bit layout & meaning
//! $5000        R    DD......  DIP switches on bits 7..6 (fixed 0); bits 5..0 open bus
//! $5800        R/W  AAAAAAAA  W: multiplier factor A; R: (A * B) low byte
//! $5801        R/W  BBBBBBBB  W: multiplier factor B; R: (A * B) high byte
//! $5803        R/W  RRRRRRRR  Single-byte internal scratch RAM
//! $8000-$8003  W    .PPPPPPP  PRG bank registers 0..3 (7 bits stored)
//! $9000-$9007  W    LLLLLLLL  CHR bank registers 0..7 low byte
//! $A000-$A007  W    HHHHHHHH  CHR bank registers 0..7 high byte
//! $B000-$B003  W    LLLLLLLL  Nametable quadrant 0..3 low byte (bit 7 RAM/ROM, bit 0 CIRAM page)
//! $B004-$B007  W    HHHHHHHH  Nametable quadrant 0..3 high byte (ROM nametable upper bits)
//! $C000        W    .......E  IRQ enable (1 = enable; 0 = disable and acknowledge /IRQ)
//! $C001        W    DD..FSCC  IRQ mode: DD=dir (01=up, 10=down, else stop), F=funky,
//!                             S=small 3-bit prescaler (0=8-bit), CC=clock source
//!                             (0=M2, 1=PPU A12 rise, 2=PPU read, 3=CPU write)
//! $C002        W    ........  IRQ disable and acknowledge /IRQ
//! $C003        W    ........  IRQ enable
//! $C004        W    PPPPPPPP  Load IRQ prescaler = value XOR irq_xor
//! $C005        W    CCCCCCCC  Load IRQ counter = value XOR irq_xor
//! $C006        W    XXXXXXXX  IRQ XOR mask register
//! $C007        W    FFFFFFFF  IRQ funky-mode register
//! $D000        W    ERNCCLPB  E=PRG ROM at $6000, R=ROM-only NT, N=extended NT enable,
//!                             CC=CHR mode (0..3), L=last PRG switchable, PB=PRG mode (0..3)
//! $D001        W    ....X.MM  X=extended CIRAM-only NT on 209 (when $D000.5=0),
//!                             MM=standard mirroring: 0=V, 1=H, 2=1A, 3=1B
//! $D002        W    R.......  Extended NT CIRAM select polarity (matches $B000..3 bit 7)
//! $D003        W    M.DCCHPB  M=CHR reg 2/3 mirror 0/1 in 1K/2K mode, D=disable 256K CHR
//!                             block mode (0=block mode on), CC=CHR block bits 2..1 (bits 4..3),
//!                             H=PRG 512K outer bank (bits 2..1), B=CHR block bit 0 (bit 0)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **PRG banking and outer 512 KiB block (`consensus` across \[2]\[3]\[4]\[5],
//!    divergence vs \[1], `U-3914`).**
//!    - Inner 8 KiB PRG offsets are 6-bit (`0..63`, covering 512 KiB); `$D003`
//!      bits `2..1` supply PRG A20..A19 (`outer_8k = (d003 & 0x06) << 5`),
//!      extending addressable PRG-ROM to `2048 KiB`. On cartridges `<= 512 KiB`
//!      the outer offset wraps modulo PRG length.
//!    - Mode `0` (`32 KiB`): `$8000–$FFFF` maps 32 KiB bank `(prg[3] & 0x0F)`
//!      when `$D000.2 == 1`, or fixed last 32 KiB of the 512 KiB block (`0x0F`,
//!      8 KiB banks `0x3C..=0x3F`) when `$D000.2 == 0`. `$6000–$7FFF` (when
//!      `$D000.7 == 1`) maps 8 KiB bank `((prg[3] << 2) | 3) & 0x3F`.
//!    - Mode `1` (`16 KiB`): `$8000–$BFFF` maps 16 KiB bank `(prg[1] & 0x1F)`;
//!      `$C000–$FFFF` maps `(prg[3] & 0x1F)` when `$D000.2 == 1` or fixed
//!      `0x1F` (`0x3E..=0x3F`) when `$D000.2 == 0`. `$6000–$7FFF` (when
//!      `$D000.7 == 1`) maps `((prg[3] << 1) | 1) & 0x3F`.
//!    - Mode `2` (`8 KiB`): `$8000/$A000/$C000` map `prg[0..=2] & 0x3F`;
//!      `$E000` maps `prg[3] & 0x3F` (`$D000.2 == 1`) or fixed `0x3F`
//!      (`$D000.2 == 0`); `$6000` maps `prg[3] & 0x3F`.
//!    - Mode `3` (`8 KiB` bit-reversed): identical to Mode `2`, except each
//!      `prg[i]` passes through 7-bit reversal `(v & 0x7F).reverse_bits() >> 1`
//!      (reversing bits `6..0`, matching \[3]\[4]\[5]; \[1]\[2] drop bit `3` —
//!      recorded in `U-3914`).
//!    - When `$D000.7 == 0`, `$6000–$7FFF` exposes optional 8 KiB PRG-RAM if
//!      populated, or CPU open bus otherwise \[4].
//! 2. **CHR banking, outer blocks, and Mapper 209 latches (`consensus` \[1]\[2]\[3]\[4],
//!    `U-3914`).**
//!    - Modes `0..=3` select 8 KiB (`reg[0]`), 4 KiB (`reg[latch[0]]` and
//!      `reg[latch[1]]`), 2 KiB (`reg[0, 2, 4, 6]`), and 1 KiB (`reg[0..8]`).
//!    - When `$D003` bit `5` is `0` (cold zero policy; \[1] starts with block
//!      mode off, `U-3914`), inner bank registers are masked to a 256 KiB
//!      window and prefixed with the 3-bit outer block
//!      `((d003 & 0x18) >> 2) | (d003 & 0x01)` (`0..=7`, up to `2048 KiB`),
//!      derived from the bit layout in \[5]. When `$D003` bit `5` is `1`, full
//!      16-bit `(chr_high << 8) | chr_low` bank values are used directly
//!      \[1]\[2]\[3].
//!    - When `$D003` bit `7` is `1` and `chr_mode >= 2` (2 KiB or 1 KiB),
//!      CHR registers `2` and `3` mirror registers `0` and `1` \[1]\[3]
//!      (`U-3914` records \[4]'s alternate `$D003.7` latch-enable wiring).
//!    - On **Mapper `209`** only, pattern-table reads (`addr14 < $2000`) at
//!      `$0FD8–$0FDF` set `chr_latch[0] = 0`, `$0FE8–$0FEF` set
//!      `chr_latch[0] = 2`, `$1FD8–$1FDF` set `chr_latch[1] = 4`, and
//!      `$1FE8–$1FEF` set `chr_latch[1] = 6` after the read completes (matching
//!      MMC2/MMC4 post-read timing in \[2]\[4]; \[1] latches on address change
//!      before the read, `U-3914`). Power-on latches are `[0, 4]`.
//! 3. **Extended and ROM nametables (`consensus` \[1]\[2]\[3]\[4]\[5], `U-3914`).**
//!    - Full extended mode (CIRAM or CHR-ROM per quadrant) is active on Mapper
//!      `211` always, on Mapper `209` when `$D000.5 == 1`, and never on Mapper
//!      `90`. On Mapper `209` with `$D000.5 == 0` and `$D001.3 == 1`, per-quadrant
//!      CIRAM selection (`nt_low[q] & 1`) is enabled without ROM nametables \[4]\[5].
//!    - For each quadrant `q` (`0..=3`), a **PPU read** comes from 1 KiB CHR
//!      page `(nt_high[q] << 8) | nt_low[q]` when `$D000.6 == 1` or
//!      `(nt_low[q] & 0x80) != ($D002 & 0x80)`. Otherwise it reads CIRAM page
//!      `nt_low[q] & 1`.
//!    - **PPU writes** to `$2000–$3EFF` always write to CIRAM page
//!      `nt_low[q] & 1` (or standard `$D001` mirroring when extended mode is
//!      off), even when a quadrant reads from CHR-ROM \[1]\[5].
//! 4. **IRQ prescaler and counter (`consensus` \[1]\[2]\[3]\[4], `U-3914`).**
//!    - Clocked on `M2` (`source == 0`), unfiltered PPU `A12` `0 -> 1` rise
//!      (`source == 1`), PPU read (`source == 2`), or CPU write (`source == 3`,
//!      across all `$0000–$FFFF` writes observed on the CPU bus).
//!    - Direction `1` counts up: the masked prescaler (`0x07` if `$C001.2 == 1`,
//!      else `0xFF`) increments while leaving upper prescaler bits untouched;
//!      on wrap to `0`, `irq_counter` increments and asserts `/IRQ` when it
//!      wraps to `0x00` and IRQ is enabled.
//!    - Direction `2` counts down: the masked prescaler decrements while
//!      leaving upper prescaler bits untouched; on underflow (`0 -> mask`),
//!      `irq_counter` decrements and asserts `/IRQ` when it wraps to `0xFF`
//!      and IRQ is enabled (symmetric underflow matching \[2]\[3]\[4]; \[1]
//!      clocks on `1 -> 0`, `U-3914`).
//!    - Directions `0` and `3` hold the prescaler and counter stopped.
//!      Disabling IRQ via `$C000.0 == 0` or `$C002` clears `/IRQ`.
//!    - `$C001.3` and `$C007` (funky mode) are stored in state and otherwise
//!      inactive, matching \[1] (`U-3914`).
//! 5. **Savestate layout (`NJYC` v1, `TopEmu` policy).**
//!    - `NESC` v13 stays unchanged (`Registers::cold(Mirroring::Vertical)`).
//!      Mounted `90`/`209`/`211` boards attach an optional `NJYC` v1 chunk at
//!      path `[9, 0, 0, 0]`, keeping existing boards' boot identities, epochs,
//!      and File layouts byte-identical.
//!
//! # Known unknowns
//!
//! - `U-3914` (`docs/unknowns/U-3914-nes-jy-company-asic.md`): `$D003` outer
//!   PRG/CHR bits and bit-7 meaning, `$D002.6` CHR-RAM write enable, `$5802`
//!   adder and `$5000` DIP decode, `$C001.3`/`$C007` funky IRQ mode, prescaler
//!   down-wrap and disable gating, ROM nametable outer-block wrapping,
//!   Mapper `209` latch timing, and power-on/reset behaviour.
//!
//! # References
//!
//! 1. **Mesen2** (`SourMesen`), <https://github.com/SourMesen/Mesen2>, commit
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/NES/Mappers/JyCompany/JyCompany.h:8-453` (M-NES baseline).
//! 2. **Nestopia UE**, <https://github.com/0ldsk00l/nestopia>,
//!    `source/core/board/NstBoardJyCompany.cpp:393-858`.
//! 3. **MAME**, <https://github.com/mamedev/mame>,
//!    `src/devices/bus/nes/jy.cpp:98-485`.
//! 4. **`puNES`**, <https://github.com/punesemu/puNES>,
//!    `src/core/mappers/JYASIC.c:56-535` and `src/core/mappers/mapper_209.c:30-76`.
//! 5. **`NESdev` Wiki & Forums** — J.Y. Company ASIC, iNES Mappers `090`,
//!    `209`, and `211`, <https://www.nesdev.org/wiki/J.Y._Company_ASIC>,
//!    <https://www.nesdev.org/wiki/INES_Mapper_090>, and
//!    <https://forums.nesdev.org/viewtopic.php?t=17198> (ROM nametable write
//!    redirection to CIRAM).

use top_state::Pod;

use super::{
    CpuReadResult, KIB, Mirroring, Registers, Tier2Board, Tier2IrqDebug, Tier2State, ciram_index,
    vh_screen,
};

const JY_IRQ_ENABLED: u8 = 1 << 0;
const JY_IRQ_PENDING: u8 = 1 << 1;
const JY_IRQ_A12_HIGH: u8 = 1 << 2;
const JY_IRQ_FLAGS_MASK: u8 = JY_IRQ_ENABLED | JY_IRQ_PENDING | JY_IRQ_A12_HIGH;

/// Optional `NJYC` v1 scalar continuation for J.Y. Company ASIC boards
/// (`90`, `209`, `211`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct JyCompanyState {
    #[id(1)]
    prg: [u8; 4],
    #[id(2)]
    chr_low: [u8; 8],
    #[id(3)]
    chr_high: [u8; 8],
    #[id(4)]
    nt_low: [u8; 4],
    #[id(5)]
    nt_high: [u8; 4],
    #[id(6)]
    chr_latch: [u8; 2],
    #[id(7)]
    mode: [u8; 4],
    #[id(8)]
    mul: [u8; 2],
    #[id(9)]
    scratch: u8,
    #[id(10)]
    irq_mode: u8,
    #[id(11)]
    irq_prescaler: u8,
    #[id(12)]
    irq_counter: u8,
    #[id(13)]
    irq_xor: u8,
    #[id(14)]
    irq_funky: u8,
    #[id(15)]
    irq_flags: u8,
}

impl Default for JyCompanyState {
    fn default() -> Self {
        Self::cold()
    }
}

impl JyCompanyState {
    /// Deterministic power-on state matching the J.Y. Company ASIC contract.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            prg: [0; 4],
            chr_low: [0; 8],
            chr_high: [0; 8],
            nt_low: [0; 4],
            nt_high: [0; 4],
            chr_latch: [0, 4],
            mode: [0; 4],
            mul: [0; 2],
            scratch: 0,
            irq_mode: 0,
            irq_prescaler: 0,
            irq_counter: 0,
            irq_xor: 0,
            irq_funky: 0,
            irq_flags: 0,
        }
    }

    /// Whether every latch, mode bit, CHR latch and IRQ flag is reachable on `mapper`.
    #[must_use]
    pub fn valid(&self, mapper: u16) -> bool {
        let latch_ok = if mapper == 209 {
            matches!(self.chr_latch[0], 0 | 2) && matches!(self.chr_latch[1], 4 | 6)
        } else {
            self.chr_latch == [0, 4]
        };
        let mode1_mask = if mapper == 209 { 0x0b } else { 0x03 };
        self.prg.iter().all(|&bank| bank <= 0x7f)
            && latch_ok
            && self.mode[1] & !mode1_mask == 0
            && self.mode[2] & !0x80 == 0
            && self.mode[3] & 0x40 == 0
            && self.irq_mode & 0x30 == 0
            && self.irq_flags & !JY_IRQ_FLAGS_MASK == 0
            && (self.irq_flags & JY_IRQ_PENDING == 0 || self.irq_flags & JY_IRQ_ENABLED != 0)
    }

    const fn prg_mode(&self) -> u8 {
        self.mode[0] & 3
    }

    const fn last_prg_switchable(&self) -> bool {
        self.mode[0] & 0x04 != 0
    }

    const fn chr_mode(&self) -> u8 {
        (self.mode[0] >> 3) & 3
    }

    const fn extended_nt(&self, mapper: u16) -> bool {
        match mapper {
            211 => true,
            209 => self.mode[0] & 0x20 != 0,
            _ => false,
        }
    }

    const fn extended_ciram(&self, mapper: u16) -> bool {
        self.extended_nt(mapper) || (mapper == 209 && self.mode[1] & 0x08 != 0)
    }

    const fn disable_nt_ram(&self) -> bool {
        self.mode[0] & 0x40 != 0
    }

    const fn prg_at_6000(&self) -> bool {
        self.mode[0] & 0x80 != 0
    }

    fn prg_outer_8k(&self) -> usize {
        usize::from(self.mode[3] & 0x06) << 5
    }

    const fn chr_block_mode(&self) -> bool {
        self.mode[3] & 0x20 == 0
    }

    fn chr_block(&self) -> usize {
        usize::from(((self.mode[3] & 0x18) >> 2) | (self.mode[3] & 1))
    }

    const fn mirror_chr(&self) -> bool {
        self.mode[3] & 0x80 != 0
    }

    const fn irq_source(&self) -> u8 {
        self.irq_mode & 3
    }

    const fn irq_small_prescaler(&self) -> bool {
        self.irq_mode & 4 != 0
    }

    const fn irq_direction(&self) -> u8 {
        self.irq_mode >> 6
    }

    const fn irq_enabled(&self) -> bool {
        self.irq_flags & JY_IRQ_ENABLED != 0
    }

    const fn irq_pending(&self) -> bool {
        self.irq_flags & JY_IRQ_PENDING != 0
    }

    fn clock_irq(&mut self) {
        let direction = self.irq_direction();
        if !matches!(direction, 1 | 2) {
            return;
        }
        let mask = if self.irq_small_prescaler() {
            0x07
        } else {
            0xff
        };
        let low = self.irq_prescaler & mask;
        let (next_low, carry) = if direction == 1 {
            let next = low.wrapping_add(1) & mask;
            (next, next == 0)
        } else {
            let next = low.wrapping_sub(1) & mask;
            (next, low == 0)
        };
        self.irq_prescaler = (self.irq_prescaler & !mask) | next_low;
        if !carry {
            return;
        }
        let fired = if direction == 1 {
            self.irq_counter = self.irq_counter.wrapping_add(1);
            self.irq_counter == 0
        } else {
            self.irq_counter = self.irq_counter.wrapping_sub(1);
            self.irq_counter == 0xff
        };
        if fired && self.irq_enabled() {
            self.irq_flags |= JY_IRQ_PENDING;
        }
    }

    fn prg_8k_bank(&self, addr: u16) -> usize {
        let outer = self.prg_outer_8k();
        let last_switch = self.last_prg_switchable();
        let inner = match self.prg_mode() {
            0 => {
                if addr < 0x8000 {
                    usize::from(((self.prg[3].wrapping_shl(2)) | 3) & 0x3f)
                } else {
                    let block32 = usize::from(if last_switch {
                        self.prg[3] & 0x0f
                    } else {
                        0x0f
                    });
                    (block32 << 2) | usize::from((addr >> 13) & 3)
                }
            }
            1 => {
                if addr < 0x8000 {
                    usize::from(((self.prg[3].wrapping_shl(1)) | 1) & 0x3f)
                } else if addr < 0xc000 {
                    (usize::from(self.prg[1] & 0x1f) << 1) | usize::from((addr >> 13) & 1)
                } else {
                    let block16 = usize::from(if last_switch {
                        self.prg[3] & 0x1f
                    } else {
                        0x1f
                    });
                    (block16 << 1) | usize::from((addr >> 13) & 1)
                }
            }
            mode => {
                let reverse = mode == 3;
                let transform = |value: u8| -> usize {
                    usize::from(if reverse {
                        reverse7(value) & 0x3f
                    } else {
                        value & 0x3f
                    })
                };
                if addr < 0x8000 {
                    transform(self.prg[3])
                } else {
                    match (addr >> 13) & 3 {
                        0 => transform(self.prg[0]),
                        1 => transform(self.prg[1]),
                        2 => transform(self.prg[2]),
                        _ if last_switch => transform(self.prg[3]),
                        _ => 0x3f,
                    }
                }
            }
        };
        outer | inner
    }

    fn chr_reg(&self, mut index: usize) -> usize {
        let mode = self.chr_mode();
        if mode >= 2 && self.mirror_chr() && matches!(index, 2 | 3) {
            index -= 2;
        }
        if self.chr_block_mode() {
            let (mask, shift) = match mode {
                0 => (0x1f_usize, 5),
                1 => (0x3f, 6),
                2 => (0x7f, 7),
                _ => (0xff, 8),
            };
            (usize::from(self.chr_low[index]) & mask) | (self.chr_block() << shift)
        } else {
            usize::from(self.chr_low[index]) | (usize::from(self.chr_high[index]) << 8)
        }
    }

    fn chr_1k_bank(&self, slot: usize) -> usize {
        match self.chr_mode() {
            0 => (self.chr_reg(0) << 3) | slot,
            1 => {
                let reg = usize::from(self.chr_latch[slot >> 2]);
                (self.chr_reg(reg) << 2) | (slot & 3)
            }
            2 => (self.chr_reg((slot >> 1) << 1) << 1) | (slot & 1),
            _ => self.chr_reg(slot),
        }
    }

    fn nt_uses_chr(&self, mapper: u16, quadrant: usize) -> bool {
        self.extended_nt(mapper)
            && (self.disable_nt_ram() || (self.nt_low[quadrant] ^ self.mode[2]) & 0x80 != 0)
    }

    fn nt_chr_1k_bank(&self, quadrant: usize) -> usize {
        usize::from(self.nt_low[quadrant]) | (usize::from(self.nt_high[quadrant]) << 8)
    }

    fn nt_ciram_page(&self, mapper: u16, addr14: u16) -> usize {
        if self.extended_ciram(mapper) {
            let quadrant = usize::from((addr14 >> 10) & 3);
            usize::from(self.nt_low[quadrant] & 1)
        } else {
            ciram_index(addr14, vh_screen(self.mode[1] & 3)) / KIB
        }
    }

    fn mirroring(&self, mapper: u16) -> Mirroring {
        if !self.extended_ciram(mapper) {
            return vh_screen(self.mode[1] & 3);
        }
        match [
            self.nt_low[0] & 1,
            self.nt_low[1] & 1,
            self.nt_low[2] & 1,
            self.nt_low[3] & 1,
        ] {
            [0, 1, 0, 1] => Mirroring::Vertical,
            [0, 0, 1, 1] => Mirroring::Horizontal,
            [0, 0, 0, 0] => Mirroring::OneScreenLow,
            [1, 1, 1, 1] => Mirroring::OneScreenHigh,
            _ => vh_screen(self.mode[1] & 3),
        }
    }

    fn irq_debug(&self) -> Tier2IrqDebug {
        let mut flags = 0;
        if self.irq_enabled() {
            flags |= 1;
        }
        if self.irq_pending() {
            flags |= 2;
        }
        if self.irq_flags & JY_IRQ_A12_HIGH != 0 {
            flags |= 8;
        }
        Tier2IrqDebug {
            counter: u16::from(self.irq_counter),
            latch: u16::from(self.irq_xor),
            flags,
            width: self.irq_mode,
            delay: self.irq_funky,
            low: 0,
            divider: self.irq_prescaler,
        }
    }
}

/// Reverse the low seven bits (`b6..b0` -> `b0..b6`), preserving bit `3`.
const fn reverse7(value: u8) -> u8 {
    (value & 0x7f).reverse_bits() >> 1
}

pub(super) const fn handles(mapper: u16) -> bool {
    matches!(mapper, 90 | 209 | 211)
}

pub(super) struct JyCompany {
    state: JyCompanyState,
}

impl JyCompany {
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(super) const fn new() -> Self {
        Self {
            state: JyCompanyState::cold(),
        }
    }
}

impl Tier2State {
    /// Validate optional `NJYC` continuation against the mounted board tag.
    #[must_use]
    pub fn valid_jy(&self, jy: Option<&JyCompanyState>) -> bool {
        match (handles(self.mapper), jy) {
            (true, Some(state)) => state.valid(self.mapper),
            (true, None) | (false, Some(_)) => false,
            (false, None) => true,
        }
    }
}

impl Tier2Board {
    /// Snapshot the optional `NJYC` continuation when a J.Y. Company board is mounted.
    #[must_use]
    pub fn jy_state(&self) -> Option<JyCompanyState> {
        self.jy.as_ref().map(|unit| unit.state)
    }

    /// Install a previously validated `NJYC` continuation alongside `NESC`.
    pub fn restore_jy(&mut self, state: JyCompanyState) {
        if let Some(unit) = &mut self.jy {
            unit.state = state;
        }
    }

    pub(super) fn jy_prg_at_6000(&self) -> bool {
        self.jy
            .as_ref()
            .is_some_and(|unit| unit.state.prg_at_6000())
    }

    pub(super) fn jy_prg_offset(&self, addr: u16) -> usize {
        let bank = self
            .jy
            .as_ref()
            .map_or(0, |unit| unit.state.prg_8k_bank(addr));
        (bank * 8 * KIB + usize::from(addr & 0x1fff)) % self.prg.len()
    }

    pub(super) fn jy_prg_fixed(&self) -> [bool; 4] {
        let Some(unit) = &self.jy else {
            return [false, false, false, true];
        };
        let fixed_last = !unit.state.last_prg_switchable();
        match unit.state.prg_mode() {
            0 => [fixed_last; 4],
            1 => [false, false, fixed_last, fixed_last],
            _ => [false, false, false, fixed_last],
        }
    }

    pub(super) fn jy_chr_bank(&self, slot: usize) -> usize {
        self.jy
            .as_ref()
            .map_or(slot, |unit| unit.state.chr_1k_bank(slot))
    }

    pub(super) fn jy_nametable_offset(&self, addr14: u16) -> usize {
        let page = self.jy.as_ref().map_or(0, |unit| {
            unit.state.nt_ciram_page(self.config.mapper, addr14)
        });
        page * KIB + usize::from(addr14 & 0x03ff)
    }

    pub(super) fn jy_nametable_chr_offset(&self, addr14: u16) -> Option<(bool, usize)> {
        let unit = self.jy.as_ref()?;
        let quadrant = usize::from((addr14 >> 10) & 3);
        if !unit.state.nt_uses_chr(self.config.mapper, quadrant) {
            return None;
        }
        let len = self.chr.len().max(self.config.chr_ram);
        if len == 0 {
            return None;
        }
        let bank = unit.state.nt_chr_1k_bank(quadrant);
        let offset = (bank * KIB + usize::from(addr14 & 0x03ff)) % len;
        Some((self.chr.is_empty(), offset))
    }

    pub(super) fn jy_mirroring(&self) -> Mirroring {
        self.jy.as_ref().map_or(self.config.mirroring, |unit| {
            unit.state.mirroring(self.config.mapper)
        })
    }

    pub(super) fn jy_peek_cpu(&self, addr: u16) -> Option<CpuReadResult> {
        let unit = self.jy.as_ref()?;
        if !(0x5000..0x6000).contains(&addr) {
            return None;
        }
        let product = u16::from(unit.state.mul[0]) * u16::from(unit.state.mul[1]);
        match addr & 0xf803 {
            0x5000 => Some(CpuReadResult::Partial {
                value: 0,
                mask: 0xc0,
            }),
            0x5800 => Some(CpuReadResult::Driven(product.to_le_bytes()[0])),
            0x5801 => Some(CpuReadResult::Driven(product.to_le_bytes()[1])),
            0x5803 => Some(CpuReadResult::Driven(unit.state.scratch)),
            _ => None,
        }
    }

    pub(super) fn write_jy(&mut self, addr: u16, value: u8) {
        let Some(unit) = &mut self.jy else {
            return;
        };
        let state = &mut unit.state;
        if addr < 0x8000 {
            if (0x5000..0x6000).contains(&addr) {
                match addr & 0xf803 {
                    0x5800 => state.mul[0] = value,
                    0x5801 => state.mul[1] = value,
                    0x5803 => state.scratch = value,
                    _ => {}
                }
            }
            return;
        }
        match addr & 0xf007 {
            0x8000..=0x8007 => state.prg[usize::from(addr & 3)] = value & 0x7f,
            0x9000..=0x9007 => state.chr_low[usize::from(addr & 7)] = value,
            0xa000..=0xa007 => state.chr_high[usize::from(addr & 7)] = value,
            0xb000..=0xb003 => state.nt_low[usize::from(addr & 3)] = value,
            0xb004..=0xb007 => state.nt_high[usize::from(addr & 3)] = value,
            0xc000 => {
                if value & 1 != 0 {
                    state.irq_flags |= JY_IRQ_ENABLED;
                } else {
                    state.irq_flags &= !(JY_IRQ_ENABLED | JY_IRQ_PENDING);
                }
            }
            0xc001 => state.irq_mode = value & 0xcf,
            0xc002 => state.irq_flags &= !(JY_IRQ_ENABLED | JY_IRQ_PENDING),
            0xc003 => state.irq_flags |= JY_IRQ_ENABLED,
            0xc004 => state.irq_prescaler = value ^ state.irq_xor,
            0xc005 => state.irq_counter = value ^ state.irq_xor,
            0xc006 => state.irq_xor = value,
            0xc007 => state.irq_funky = value,
            0xd000 | 0xd004 => state.mode[0] = value,
            0xd001 | 0xd005 => {
                let mask = if self.config.mapper == 209 {
                    0x0b
                } else {
                    0x03
                };
                state.mode[1] = value & mask;
            }
            0xd002 | 0xd006 => state.mode[2] = value & 0x80,
            0xd003 | 0xd007 => state.mode[3] = value & 0xbf,
            _ => {}
        }
    }

    pub(super) fn jy_tick_m2(&mut self) {
        if let Some(unit) = &mut self.jy
            && unit.state.irq_source() == 0
        {
            unit.state.clock_irq();
        }
    }

    pub(super) fn jy_observe_ppu_addr(&mut self, addr14: u16) {
        if let Some(unit) = &mut self.jy {
            let a12 = addr14 & 0x1000 != 0;
            let prev = unit.state.irq_flags & JY_IRQ_A12_HIGH != 0;
            if unit.state.irq_source() == 1 && a12 && !prev {
                unit.state.clock_irq();
            }
            if a12 {
                unit.state.irq_flags |= JY_IRQ_A12_HIGH;
            } else {
                unit.state.irq_flags &= !JY_IRQ_A12_HIGH;
            }
        }
    }

    pub(super) fn jy_on_ppu_read(&mut self) {
        if let Some(unit) = &mut self.jy
            && unit.state.irq_source() == 2
        {
            unit.state.clock_irq();
        }
    }

    pub(super) fn jy_update_chr_latch(&mut self, addr14: u16) {
        if self.config.mapper != 209 || addr14 >= 0x2000 {
            return;
        }
        let Some(unit) = &mut self.jy else {
            return;
        };
        match addr14 & 0x1ff8 {
            0x0fd8 => unit.state.chr_latch[0] = 0,
            0x0fe8 => unit.state.chr_latch[0] = 2,
            0x1fd8 => unit.state.chr_latch[1] = 4,
            0x1fe8 => unit.state.chr_latch[1] = 6,
            _ => {}
        }
    }

    pub(super) fn jy_observe_cpu_write(&mut self) {
        if let Some(unit) = &mut self.jy
            && unit.state.irq_source() == 3
        {
            unit.state.clock_irq();
        }
    }

    pub(super) fn jy_irq_pending(&self) -> bool {
        self.jy
            .as_ref()
            .is_some_and(|unit| unit.state.irq_pending())
    }

    pub(super) fn jy_reset_irq(&mut self) {
        if let Some(unit) = &mut self.jy {
            unit.state.irq_flags &= !(JY_IRQ_ENABLED | JY_IRQ_PENDING);
        }
    }

    pub(super) fn jy_irq_debug(&self) -> Option<Tier2IrqDebug> {
        self.jy.as_ref().map(|unit| unit.state.irq_debug())
    }

    pub(super) fn jy_debug_regs(&self, base: Registers) -> Registers {
        let Some(unit) = &self.jy else {
            return base;
        };
        let state = &unit.state;
        Registers {
            prg: [state.prg[0], state.prg[1], state.prg[2]],
            chr: state.chr_low,
            select: state.prg[3],
            outer: state.mode[3],
            mode: state.mode[0],
            ram_control: state.scratch,
            nametables: [state.nt_low[0], state.nt_low[1]],
            ..base
        }
    }
}
