// SPDX-License-Identifier: MPL-2.0
//! MBC2 — Nintendo memory bank controller with integrated 512 × 4-bit RAM (`DMG-MBC2`, `MBC2A`).
//!
//! # Used in
//!
//! Monochrome Game Boy (DMG) cartridges with up to 256 KiB ROM (16 banks) and
//! small save requirements (e.g. *Final Fantasy Adventure*, *Kirby's Pinball
//! Land*, *Kid Icarus*, *Wave Race*). Cartridge type codes `$05` (MBC2) and
//! `$06` (MBC2+BATTERY); header `$0149` is always `$00` because RAM is
//! integrated inside the MBC2 silicon \[1]\[2]\[3].
//!
//! # Overview
//!
//! MBC2 supports 16 × 16 KiB ROM banks (256 KiB max) and embeds 512 nibbles
//! (512 × 4 bits) of static RAM directly on the mapper die, optionally backed
//! by a CR1616 battery (`$06`). Unlike MBC1/3/5, both control registers live
//! inside `$0000–$3FFF` and are selected by address bit **A8** (`addr & $0100`)
//! rather than `A13` \[1]\[2]\[3].
//!
//! # Register / port map
//!
//! ```text
//! CPU window              Dir  Name  Bits  Reset  Function
//! $0000-$3FFF (A8 = 0)    W    RAMG  3..0  $0     RAM gate: (val & $0F) == $0A enables RAM, else disables
//! $0000-$3FFF (A8 = 1)    W    ROMB  3..0  $0*    4-bit ROM bank for $4000-$7FFF (*0 treated as 1)
//! $4000-$7FFF             W    -     -     -      Ignored (A14 = 1 disables register writes)
//! $A000-$A1FF             R/W  RAM   3..0  $F*    512 x 4-bit internal RAM (bits 7..4 ignored on W, $F on R)
//! $A200-$BFFF             R/W  Echo  3..0  -      15 mirrors of $A000-$A1FF (address masked by A8..A0)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Address bit A8 register selection (`$0000–$3FFF`).**
//!    MBC2 decodes `A15 = 0`, `A14 = 0`, and `A8`:
//!    - `(addr & $4100) == $0000` (e.g. `$0000–$00FF`, `$0200–$02FF`, ...,
//!      `$3E00–$3EFF`): writes `RAMG` (`(val & $0F) == $0A` enables RAM, any
//!      other low nibble disables it).
//!    - `(addr & $4100) == $0100` (e.g. `$0100–$01FF`, `$0300–$03FF`, ...,
//!      `$3F00–$3FFF`; `$2100` is canonical): writes 4-bit `ROMB` (`val & $0F`).
//!    - Writes to `$4000–$7FFF` (`A14 = 1`) are completely ignored
//!      (hw-measured via Mooneye `emulator-only/mbc2/bits_ramg`, `bits_romb`,
//!      `bits_unused` \[3]\[7], consensus \[1]\[2]\[5]\[6]).
//!    - *Divergence:* Gambatte (`cartridge.cpp:455`) checks `P & $6100`
//!      (matching only `$0000` for `RAMG` and `$2100` for `ROMB`), missing
//!      `$2000` and `$0100` mirrors \[4]. `TopEmu` follows hardware/SameBoy
//!      `A14 = 0` + `A8` decode.
//!
//! 2. **ROM bank zero-to-one adjustment and masking.**
//!    Writing `0` to `ROMB` (`(val & $0F) == 0`) maps bank `1` into
//!    `$4000–$7FFF`; bank `0` is always mapped at `$0000–$3FFF`. If the ROM
//!    has fewer than 16 banks (e.g. 64 KiB = 4 banks or 128 KiB = 8 banks),
//!    the 4-bit zero check runs **before** ROM-size masking, so writing `$04`
//!    on a 64 KiB cart maps bank `0` into `$4000–$7FFF` (hw-measured via
//!    Mooneye `emulator-only/mbc2/rom_512kb..rom_2Mb` \[3]\[7], consensus
//!    \[1]\[2]\[5]\[6]).
//!
//! 3. **Built-in 512 × 4-bit RAM and upper nibble read behavior.**
//!    - Only address lines `A8..A0` reach the internal array (`addr & $01FF`),
//!      producing 16 identical 512-byte windows across `$A000–$BFFF` (consensus
//!      \[1]\[2]\[3]\[5]\[6]).
//!    - Only data lines `D3..D0` are stored; bits `7..4` of writes are
//!      discarded.
//!    - On reads while RAM is enabled, MBC2 does not drive `D7..D4`; on
//!      hardware those lines float (typically pulled high to `1`, yielding
//!      `$F0 | (cell & $0F)`). `SameBoy` (`Core/memory.c:453-455`), mGBA
//!      (`src/gb/mbc/mbc.c:164`), and ares (`board/mbc2.cpp:30-31`) all return
//!      `0xF0 | nibble` (consensus emulation contract; physical floating-nibble
//!      behavior tracked in U-2052).
//!    - On reads while RAM is disabled, the entire byte returns open bus
//!      (parent `cart` note 3; `SameBoy` `data_bus` decay to `$FF`, consensus
//!      \[1]\[3]). Writes while disabled are ignored.
//!
//! 4. **Durable save layout (cross-reference to `top_cart::gb`).**
//!    Emulators split between 512-byte unpacked saves (1 byte per 4-bit cell;
//!    `SameBoy`, Gambatte, BGB) and 256-byte nibble-packed saves (2 cells per
//!    byte; mGBA, ares). Inside `top-core`, internal RAM is stored as 512
//!    4-bit cells (`[u8; 512]` masked to `0x0F`, initialized to `$0F` on
//!    cold power-on without save); `top_cart::gb` exports canonical 512-byte
//!    unpacked `.sav` and imports both 512-byte and 256-byte layouts.
//!
//! 5. **Power-on defaults.**
//!    `RAMG = 0` (disabled), `ROMB = 0` (effective bank `1`), volatile RAM
//!    cells filled with `$0F` (`$FF` before nibble mask; consensus \[1]\[3]).
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads (shared across mappers).
//! - `U-2052` — Physical electrical behavior of undriven `D7..D4` on MBC2 RAM reads.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:82-86,190-192`, `Core/memory.c:453-456,837-841`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC2.md:1-56`.
//! 3. Joonas Javanainen (Gekkio), [gb-ctr at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/mbc2.typ:1-133`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:445-475`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:381-385`, `src/gb/mbc/mbc.c:114-166`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc2.cpp:1-75`.
//! 7. `c-sp`, [gameboy-test-roms v7.0 (`8e1f6d7f3a`)](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0),
//!    `mooneye-test-suite/emulator-only/mbc2/*.gb` in `corpus/testroms/gb.sha1`.

use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub ram_enable: bool,
    #[id(2)]
    bank: u8,
}

impl Registers {
    pub const ZERO: Self = Self {
        ram_enable: false,
        bank: 0,
    };

    pub fn write(&mut self, addr: u16, value: u8) {
        if addr < 0x4000 {
            if addr & 0x100 == 0 {
                self.ram_enable = value & 0x0f == 0x0a;
            } else {
                self.bank = value & 0x0f;
            }
        }
    }

    #[must_use]
    pub fn bank(self) -> u16 {
        u16::from(self.bank.max(1))
    }

    #[must_use]
    pub const fn valid(self) -> bool {
        self.bank < 16
    }
}
