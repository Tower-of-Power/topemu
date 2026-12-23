// SPDX-License-Identifier: MPL-2.0
//! MBC1 and MBC1M — Nintendo first-generation memory bank controller (`DMG-MBC1`, `MBC1A`, `MBC1B`, `MBC1B1`).
//!
//! # Used in
//!
//! Majority of monochrome Game Boy (DMG) retail cartridges (up to 2 MiB ROM or
//! 32 KiB RAM) and 1 MiB multi-game compilation cartridges using alternate PCB
//! wiring ("MBC1M", PCBs `DMG-M-BFAN-01/10` and `DMG-MC-DFCN-01`, e.g.
//! *Bomberman Collection*, *Genjin Collection*, *Momotarou Collection*,
//! *Mortal Kombat I & II*) \[1]\[2]\[3]\[7]. Cartridge type codes `$01` (MBC1),
//! `$02` (MBC1+RAM) and `$03` (MBC1+RAM+BATTERY).
//!
//! # Overview
//!
//! MBC1 contains four write-only control registers decoded solely from address
//! bits `A15..A13` (lower address lines `A12..A0` are not connected to the
//! chip). It drives ROM upper address pins `A14..A20` (up to 128 × 16 KiB =
//! 2 MiB) and SRAM upper address pins `A13..A14` (up to 4 × 8 KiB = 32 KiB)
//! \[2]\[3].
//!
//! The 2-bit secondary bank register (`BANK2`) shares two physical output pins
//! on the MBC1 IC. Board wiring determines its role:
//!
//! - **Small ROM / banked RAM (≤ 512 KiB ROM, up to 32 KiB RAM):** `BANK2`
//!   drives SRAM `A14..A13`.
//! - **Large ROM (1 MiB / 2 MiB ROM, ≤ 8 KiB RAM):** `BANK2` drives ROM
//!   `A20..A19` (`<< 5`), leaving at most 8 KiB of unbanked SRAM.
//! - **MBC1M multicart (1 MiB ROM, ≤ 8 KiB RAM):** The same MBC1 silicon is
//!   wired with `BANK1` bit 4 (`RA18`) disconnected and `BANK2` routed to ROM
//!   `A19..A18` (`<< 4`), partitioning the 1 MiB ROM into four 256 KiB (16-bank)
//!   sub-game slots \[2]\[3].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name   Bits   Reset  Function
//! $0000-$1FFF   W    RAMG   3..0   $0     RAM enable: low nibble == $A enables SRAM, else disables
//! $2000-$3FFF   W    BANK1  4..0   $0*    Low 5 ROM bank bits (*treated as $01 when 5-bit reg == 0)
//! $4000-$5FFF   W    BANK2  1..0   $0     Upper 2 ROM bank bits or 2-bit RAM bank number
//! $6000-$7FFF   W    MODE   0      $0     0 = simple (0000-3FFF & A000-BFFF fixed to 0); 1 = advanced
//! ```
//!
//! ## Effective bank mapping
//!
//! ```text
//! Wiring    Window       MODE=0                             MODE=1
//! Standard  $0000-$3FFF  0                                  BANK2 << 5
//! Standard  $4000-$7FFF  (BANK2 << 5) | adj5(BANK1)         (BANK2 << 5) | adj5(BANK1)
//! Standard  $A000-$BFFF  0                                  BANK2
//! MBC1M     $0000-$3FFF  0                                  BANK2 << 4
//! MBC1M     $4000-$7FFF  (BANK2 << 4) | (adj5(BANK1) & $F)  (BANK2 << 4) | (adj5(BANK1) & $F)
//! MBC1M     $A000-$BFFF  0                                  0  (unbanked 8 KiB max; see note 4)
//! ```
//!
//! Here `adj5(b) = if (b & 0x1F) == 0 { 1 } else { b & 0x1F }`. All effective
//! ROM and RAM bank indices are subsequently masked by `(bank_count - 1)` (the
//! connected address pins of the fitted ROM/RAM chips) \[1]\[2]\[3].
//!
//! # Behaviour and quirks
//!
//! 1. **Zero-to-one translation on `BANK1` (`$00/$20/$40/$60` quirk).**
//!    The zero check inspects all 5 bits of `BANK1` **before** applying ROM
//!    chip pin masking and **ignoring** `BANK2` (hw-measured via Mooneye
//!    `emulator-only/mbc1/rom_*` \[3]\[7], consensus \[1]\[2]\[4]\[5]\[6]).
//!    Two hardware consequences follow directly:
//!    - On 1 MiB / 2 MiB standard carts, requesting ROM banks `$00`, `$20`,
//!      `$40` or `$60` in `$4000–$7FFF` leaves `BANK1 == 0`, which translates
//!      to `$01`, `$21`, `$41` or `$61` instead. Banks `$20`, `$40` and `$60`
//!      are reachable **only** through `$0000–$3FFF` while `MODE == 1`.
//!    - On smaller ROMs (≤ 256 KiB, using ≤ 4 ROM bank pins), writing `$10` to
//!      `BANK1` bypasses the 5-bit zero check (`$10 != 0`), after which chip
//!      masking strips bit 4 (`$10 & $0F == $00`), legitimately mapping ROM
//!      bank `0` into `$4000–$7FFF` \[2]\[3].
//!
//! 2. **Mode 0 vs Mode 1 coupling.**
//!    Inside the MBC1 IC, `MODE == 0` AND-gates `BANK2` with `A14` so accesses
//!    to `$0000–$3FFF` (`A14 = 0`) force the `BANK2` pins low. Because external
//!    RAM (`$A000–$BFFF`) also has `A14 = 0`, `MODE == 0` locks **both**
//!    `$0000–$3FFF` and `$A000–$BFFF` to bank 0, whereas `MODE == 1` exposes
//!    `BANK2` on **both** regions simultaneously \[2]\[3]. Switching `MODE`
//!    takes effect immediately on the next bus cycle (hw-measured via Mooneye
//!    `bits_mode` \[3]\[7], consensus \[1]\[5]\[6]).
//!    - *Divergence:* Gambatte (`cartridge.cpp:111-114`) defers updating
//!      mappings on a `MODE` write until a subsequent bank write \[4]. `TopEmu`
//!      follows hardware/SameBoy immediate switching.
//!
//! 3. **RAM enable and disabled reads.**
//!    Only bits `3..0` of `$0000–$1FFF` are checked: `(value & 0x0F) == 0x0A`
//!    enables SRAM, and any other low nibble disables it (hw-measured via
//!    Mooneye `bits_ramg`, consensus \[1]\[2]\[3]\[4]\[5]\[6]). Writes to
//!    `$A000–$BFFF` while disabled (or when no SRAM is fitted) are ignored;
//!    reads return open bus (see parent `cart` note 3).
//!
//! 4. **MBC1M multicart wiring (`BANK1` bit 4 disconnected).**
//!    On MBC1M boards, `BANK1` bit 4 is not routed to the ROM chip, and
//!    `BANK2` drives ROM `A19..A18` (`<< 4`) \[1]\[2]\[3]. Crucially, the
//!    internal 5-bit `00 -> 01` comparator inside the MBC1 IC is unchanged:
//!    - Writing `BANK1 = $00` still adjusts to `$01`, mapping sub-game bank 1
//!      (`$01`, `$11`, `$21`, `$31`) into `$4000–$7FFF`.
//!    - Writing `BANK1 = $10` passes the 5-bit zero check (`$10 != 0`), then
//!      drops disconnected bit 4, mapping sub-game bank `0` (`$00`, `$10`,
//!      `$20`, `$30`) into `$4000–$7FFF` (hw-measured via Mooneye
//!      `emulator-only/mbc1/multicart_rom_8Mb` \[3]\[7], consensus \[1]\[5]).
//!    - *RAM in Mode 1:* `SameBoy` (`Core/mbc.c:75`) locks `mbc_ram_bank = 0`
//!      for MBC1M because the `BANK2` pins are routed to ROM rather than RAM,
//!      matching *Momotarou Collection* (`DMG-MC-DFCN-01`, 8 KiB unbanked
//!      SRAM; single-source (`SameBoy`) \[1]).
//!    - *Divergence:* ares (`board/mbc1m.cpp:36-47`) truncates `BANK1` to 4
//!      bits on write, omits the `00 -> 01` check, and omits the RAM enable
//!      gate; mGBA (`mbc/mbc.c:60-76`) passes `bankHi & 3` to SRAM banking in
//!      mode 1 (masked to bank 0 on 8 KiB SRAM). `TopEmu` follows `SameBoy` /
//!      Mooneye hardware behavior.
//!
//! 5. **MBC1M detection (handoff from `top_cart::gb`).**
//!    Because MBC1M uses standard header codes `$01–$03`, `top_cart::gb`
//!    selects MBC1M first by SHA-1 fact-table match, and otherwise by
//!    structural heuristic: ROM size ≥ 1 MiB (or ≥ `$44000` bytes) with valid
//!    Nintendo logo bytes repeated at `$40104` (and `$80104` or `$C0104` for
//!    standard 1 MiB compilations) \[1]\[2]\[3]\[5].
//!
//! 6. **Power-on defaults.**
//!    `RAMG = 0` (disabled), `BANK1 = 0` (effective bank 1), `BANK2 = 0`,
//!    `MODE = 0` (consensus \[1]\[2]\[3]\[5]\[6]).
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads (shared across mappers).
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:45-80,242-246`, `Core/memory.c:829-835`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC1.md:1-208`.
//! 3. Joonas Javanainen (Gekkio), [gb-ctr at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/mbc1.typ:1-327`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:74-189`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:150-173,372-380`, `src/gb/mbc/mbc.c:58-112`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc1.cpp:1-88`, `ares/gb/cartridge/board/mbc1m.cpp:1-72`.
//! 7. `c-sp`, [gameboy-test-roms v7.0 (`8e1f6d7f3a`)](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0),
//!    `mooneye-test-suite/emulator-only/mbc1/*.gb` in `corpus/testroms/gb.sha1`.

use top_state::Pod;

/// Mutable MBC1 / MBC1M bank-controller registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Mbc1Regs {
    /// `RAMG` (`$0000–$1FFF`): enabled when low nibble equals `$0A`.
    #[id(1)]
    pub ram_enable: bool,
    /// `BANK1` (`$2000–$3FFF`): 5-bit ROM bank register (`0..32`, zero maps to 1).
    #[id(2)]
    pub bank1: u8,
    /// `BANK2` (`$4000–$5FFF`): 2-bit upper ROM or RAM bank register (`0..4`).
    #[id(3)]
    pub bank2: u8,
    /// `MODE` (`$6000–$7FFF`): `false` = simple (mode 0), `true` = advanced (mode 1).
    #[id(4)]
    pub mode: bool,
}

impl Mbc1Regs {
    /// Deterministic power-on defaults (quirk 6).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            ram_enable: false,
            bank1: 0,
            bank2: 0,
            mode: false,
        }
    }

    /// Validate register bit widths for savestate restore.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.bank1 < 32 && self.bank2 < 4
    }

    /// Decode and latch a register write in `$0000–$7FFF` (immediate effect).
    pub const fn write_reg(&mut self, addr: u16, value: u8) {
        match addr {
            0x0000..=0x1fff => self.ram_enable = (value & 0x0f) == 0x0a,
            0x2000..=0x3fff => self.bank1 = value & 0x1f,
            0x4000..=0x5fff => self.bank2 = value & 0x03,
            0x6000..=0x7fff => self.mode = (value & 0x01) != 0,
            _ => {}
        }
    }

    /// Effective 16 KiB ROM bank mapped at `$0000–$3FFF`.
    /// `rom_banks` must be a power of two `>= 2`.
    #[must_use]
    pub fn rom0_bank(&self, multicart: bool, rom_banks: u16) -> u16 {
        let raw = if self.mode {
            u16::from(self.bank2) << if multicart { 4 } else { 5 }
        } else {
            0
        };
        raw & (rom_banks - 1)
    }

    /// Effective 16 KiB ROM bank mapped at `$4000–$7FFF`.
    ///
    /// Applies the 5-bit `00 -> 01` translation before chip pin masking and
    /// before MBC1M bit-4 disconnection (quirks 1 and 4).
    #[must_use]
    pub fn rom1_bank(&self, multicart: bool, rom_banks: u16) -> u16 {
        let adj5 = if self.bank1 == 0 { 1 } else { self.bank1 };
        let raw = if multicart {
            (u16::from(self.bank2) << 4) | u16::from(adj5 & 0x0f)
        } else {
            (u16::from(self.bank2) << 5) | u16::from(adj5)
        };
        raw & (rom_banks - 1)
    }

    /// Effective 8 KiB SRAM bank mapped at `$A000–$BFFF`.
    /// MBC1M locks SRAM to bank 0 (quirk 4).
    #[must_use]
    pub fn ram_bank(&self, multicart: bool, ram_banks: u16) -> u16 {
        if multicart || !self.mode || ram_banks <= 1 {
            0
        } else {
            u16::from(self.bank2) & (ram_banks - 1)
        }
    }
}
