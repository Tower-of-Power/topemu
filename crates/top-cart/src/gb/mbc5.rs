// SPDX-License-Identifier: MPL-2.0
//! MBC5 — Nintendo 9-bit memory bank controller with optional rumble motor (`DMG-MBC5`).
//!
//! # Used in
//!
//! Majority of Game Boy Color (CGB) and late dual-mode retail cartridges up to
//! 8 MiB ROM and 128 KiB SRAM (guaranteed for CGB double-speed operation), plus
//! rumble-equipped titles (e.g. *Pokémon Pinball*, *The Legend of Zelda:
//! Oracle* / *Perfect Dark*, *Star Wars Episode I: Racer*). Cartridge type
//! codes `$19` (MBC5), `$1A` (MBC5+RAM), `$1B` (MBC5+RAM+BATTERY), `$1C`
//! (MBC5+RUMBLE), `$1D` (MBC5+RUMBLE+RAM) and `$1E` (MBC5+RUMBLE+RAM+BATTERY)
//! \[1]\[2]\[3].
//!
//! # Overview
//!
//! MBC5 maps up to 512 × 16 KiB ROM banks (8 MiB) via a 9-bit ROM bank number
//! split across two registers (`ROMB0` 8-bit low, `ROMB1` 1-bit high) and up
//! to 16 × 8 KiB SRAM banks (128 KiB) via a 4-bit `RAMB` register. Unlike
//! earlier MBCs, ROM bank `0` really selects bank `0` at `$4000–$7FFF` (no
//! `0 -> 1` translation). On rumble cartridges (`$1C–$1E`), `RAMB` bit 3 is
//! wired to the motor driver rather than SRAM `A16`, restricting SRAM to at
//! most 8 banks (64 KiB) \[1]\[2]\[3].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name   Bits  Reset  Function
//! $0000-$1FFF   W    RAMG   7..0  $00    RAM gate: full byte == $0A enables SRAM, else disables (see note 1)
//! $2000-$2FFF   W    ROMB0  7..0  $01    ROM bank bits 7..0 for $4000-$7FFF (0 maps bank 0)
//! $3000-$3FFF   W    ROMB1  0     $0     ROM bank bit 8 for $4000-$7FFF (bits 7..1 ignored)
//! $4000-$5FFF   W    RAMB   3..0  $0     RAM bank bits 3..0 (on rumble carts: bit 3 = motor, bits 2..0 = RAM bank)
//! $6000-$7FFF   W    -      -     -      Ignored
//! $A000-$BFFF   R/W  SRAM   7..0  -      Selected 8 KiB SRAM bank (open bus when disabled or absent)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **RAM enable (`$0000–$1FFF`) full 8-bit check.**
//!    Unlike MBC1/MBC2/MBC3 (which check only the low nibble), MBC5 checks all
//!    8 data bits: **only `$0A` enables SRAM**; any other byte (including
//!    `$1A` or `$FA`) disables SRAM (hw-measured in `gb-ctr` \[3] `mbc5.typ:12-30`;
//!    `SameBoy` `Core/memory.c:864` \[1], consensus (`SameBoy`, gb-ctr)).
//!    - *Divergence:* Pan Docs (`MBC5.md:27`), Gambatte (`cartridge.cpp:627`)
//!      and ares (`board/mbc5.cpp:39`) check `(value & $0F) == $0A`; mGBA
//!      (`mbc/mbc.c:214-224`) enables on `$0A`, disables on `$00`, and ignores
//!      other values \[2]\[4]\[5]\[6]. `TopEmu` follows the SameBoy/gb-ctr
//!      contract (`value == $0A`) and tracks silicon-revision variance in
//!      U-2055.
//!
//! 2. **9-bit ROM banking and true bank 0.**
//!    The effective ROM bank at `$4000–$7FFF` is `((ROMB1 & 1) << 8) | ROMB0`,
//!    masked by `(rom_banks - 1)`. Writing `0` to both `ROMB0` and `ROMB1`
//!    maps bank `0` into `$4000–$7FFF` without adjustment (hw-measured via
//!    Mooneye `emulator-only/mbc5/rom_*` \[7], consensus \[1]\[2]\[3]\[4]\[5]\[6]).
//!    At power-on, `ROMB0 = $01` and `ROMB1 = $00` (effective bank `1`).
//!
//! 3. **Rumble cartridges (`$1C`, `$1D`, `$1E`) — pin masking and effect contract.**
//!    - On rumble PCBs, `RAMB` bit 3 (`$08`) drives the rumble motor actuator
//!      (`1` = motor on, `0` = motor off) and is disconnected from SRAM
//!      addressing. The SRAM bank number is therefore masked to 3 bits
//!      (`value & $07`, max 64 KiB; all licensed rumble carts fit 0, 8 KiB,
//!      or 32 KiB SRAM) \[1]\[2]\[5].
//!    - Both `$4000–$4FFF` and `$5000–$5FFF` control `RAMB` and rumble
//!      (consensus \[1]\[2]\[5]\[6]). *Divergence:* Gambatte
//!      (`cartridge.cpp:638`) checks rumble only in `$4000–$4FFF` \[4].
//!    - **Rumble is an effect output, never durable state.** Software modulates
//!      intensity via PWM (toggling bit 3 across frames/lines, as in *Pokémon
//!      Pinball*). Inside `top-core`, the mapper accumulates `rumble_on_ticks`
//!      and `rumble_off_ticks` per frame (`SameBoy` `Core/rumble.c:12-24`,
//!      `Core/timing.c:550-551` \[1]) and reports the normalized duty cycle
//!      `[0.0, 1.0]` to the host output channel. Rumble duty is reset on
//!      power-on, retained in savestates only for deterministic register
//!      replay, and **never** written to `.sav` files.
//!
//! 4. **Non-rumble RAM banking (`$19`, `$1A`, `$1B`).**
//!    All 4 low bits (`value & $0F`) select SRAM bank `0..15` (up to 128 KiB),
//!    masked by `(ram_banks - 1)`. Setting bit 3 on a non-rumble cartridge
//!    selects SRAM banks `8..15` and never triggers rumble output \[1]\[2]\[3].
//!
//! 5. **Power-on defaults.**
//!    `RAMG = false`, `ROMB0 = $01`, `ROMB1 = $00`, `RAMB = $00`,
//!    `rumble = false` (consensus \[1]\[3]\[5]\[6]).
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads.
//! - `U-2055` — MBC5 `RAMG` 8-bit vs 4-bit compare across silicon revisions.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:97-101,264-268`, `Core/memory.c:860-876`, `Core/rumble.c:1-25`,
//!    `Core/timing.c:550-551`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC5.md:1-61`.
//! 3. Joonas Javanainen (Gekkio), [gb-ctr at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/mbc5.typ:1-93`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:607-657`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc/mbc.c:210-250`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc5.cpp:1-88`.
//! 7. `c-sp`, [gameboy-test-roms v7.0 (`8e1f6d7f3a`)](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0),
//!    `mooneye-test-suite/emulator-only/mbc5/*.gb` in `corpus/testroms/gb.sha1`.

use top_bus::{
    DevicePath,
    av::{Level, RumbleMotor},
};
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub ram_enable: bool,
    #[id(2)]
    pub rom_bank: u16,
    #[id(3)]
    pub ram_bank: u8,
    #[id(4)]
    rumble_on: bool,
    #[id(5)]
    on_ticks: u64,
    #[id(6)]
    total_ticks: u64,
    #[id(7)]
    field_strength: u16,
}

impl Registers {
    pub const COLD: Self = Self {
        ram_enable: false,
        rom_bank: 1,
        ram_bank: 0,
        rumble_on: false,
        on_ticks: 0,
        total_ticks: 0,
        field_strength: 0,
    };

    pub fn write(&mut self, addr: u16, value: u8, rumble: bool) {
        match addr {
            0..=0x1fff => self.ram_enable = value == 0x0a,
            0x2000..=0x2fff => self.rom_bank = (self.rom_bank & 0x100) | u16::from(value),
            0x3000..=0x3fff => self.rom_bank = (self.rom_bank & 0xff) | (u16::from(value & 1) << 8),
            0x4000..=0x5fff => {
                self.ram_bank = value & if rumble { 7 } else { 15 };
                self.rumble_on = rumble && value & 8 != 0;
            }
            _ => {}
        }
    }

    pub const fn set_rumble(&mut self, enabled: bool) {
        self.rumble_on = enabled;
    }

    pub fn tick(&mut self, ticks: u64) {
        self.total_ticks = self.total_ticks.saturating_add(ticks);
        if self.rumble_on {
            self.on_ticks = self.on_ticks.saturating_add(ticks);
        }
    }

    pub fn finish_field(&mut self) {
        let scaled = u128::from(self.on_ticks) * u128::from(u16::MAX);
        let strength = scaled
            .checked_div(u128::from(self.total_ticks))
            .unwrap_or_default();
        self.field_strength = u16::try_from(strength).unwrap_or(u16::MAX);
        self.on_ticks = 0;
        self.total_ticks = 0;
    }

    #[must_use]
    pub const fn field_level(self, port: u32) -> Level {
        Level::Rumble {
            at: DevicePath::port(port),
            motor: RumbleMotor::Strong,
            strength: self.field_strength,
        }
    }

    #[must_use]
    pub const fn valid(self, rumble: bool) -> bool {
        self.rom_bank < 512
            && self.ram_bank < if rumble { 8 } else { 16 }
            && self.on_ticks <= self.total_ticks
            && (rumble || (!self.rumble_on && self.total_ticks == 0 && self.field_strength == 0))
    }

    #[must_use]
    pub const fn level(self, port: u32) -> Level {
        Level::Rumble {
            at: DevicePath::port(port),
            motor: RumbleMotor::Strong,
            strength: if self.rumble_on { u16::MAX } else { 0 },
        }
    }
}
