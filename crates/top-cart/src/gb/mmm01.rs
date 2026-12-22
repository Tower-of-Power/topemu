// SPDX-License-Identifier: MPL-2.0
//! MMM01 — Nintendo / Taito multi-game compilation mapper (`DMG-MMM01`).
//!
//! # Used in
//!
//! Licensed Game Boy multi-game compilation cartridges (`$0B` MMM01, `$0C`
//! MMM01+RAM, `$0D` MMM01+RAM+BATTERY): *Taito Variety Pack* (`DMG-M-PEAN-10`),
//! *Momotarou Collection 2* (`DMG-MC-SFCN-01`, the only commercial MMM01 cart
//! with 8 KiB battery-backed SRAM), and *Mani 4-in-1* compilations
//! (`DMG-MMM-BEAN-M11`) \[1]\[2]\[5].
//!
//! # Overview
//!
//! MMM01 hosts multiple independent MBC1-compatible games inside up to 8 MiB
//! of ROM (512 × 16 KiB banks) and 128 KiB of SRAM (16 × 8 KiB banks). On
//! power-up it starts in **unmapped (unlocked) mode**, mapping the **last
//! 32 KiB** of the ROM (`rom_size - $8000`) to `$0000–$7FFF` where the boot
//! header and menu program reside. The menu writes base bank offsets, bank
//! masks, and multiplex flags into the extended upper bits of four 7-bit
//! registers, then sets the one-way **lock bit** (`mapping enable`) to switch
//! into **mapped mode**, which locks out all extended bits and emulates an
//! isolated MBC1 for the selected sub-game until power cycle \[1]\[2].
//!
//! # Register / port map
//!
//! All four registers are 7 bits wide (`bits 6..0`, bit 7 ignored) and reset
//! to `$00` on power-on (with `ROM_BANK_LOW` anti-masked `$00` acting as `$01`)
//! \[2]:
//!
//! ```text
//! CPU window    Dir  Bits  Name                Writable when      Function
//! $0000-$1FFF   W    3..0  RAM_ENABLE          always             (val & $0F) == $0A enables SRAM
//!                    5..4  RAM_BANK_MASK       unmapped only      Write-lock mask on RAM_BANK_LOW[1:0]
//!                    6     MAP_LOCK            unmapped only      1 = enter mapped mode permanently until power cycle
//! $2000-$3FFF   W    4..0  ROM_BANK_LOW        unmasked bits*     Game ROM bank[4:0] (*bits where ROM_BANK_MASK=1 locked)
//!                    6..5  ROM_BANK_MID        unmapped only      Outer ROM bank[6:5] (or RAM bank[1:0] if MUX=1)
//! $4000-$5FFF   W    1..0  RAM_BANK_LOW        unmasked bits*     Game RAM bank[1:0] (or ROM[6:5] if MUX=1)
//!                    3..2  RAM_BANK_HIGH       unmapped only      Outer RAM bank[3:2]
//!                    5..4  ROM_BANK_HIGH       unmapped only      Outer ROM bank[8:7]
//!                    6     MODE_WRITE_DISABLE  unmapped only      1 = lock MBC1_MODE against further writes
//! $6000-$7FFF   W    0     MBC1_MODE           MODE_WR_DIS == 0   MBC1 mode 0 / mode 1 select
//!                    5..2  ROM_BANK_MASK[4:1]  unmapped only      Write-lock mask on ROM_BANK_LOW[4:1] (bit 0 always 0)
//!                    6     MULTIPLEX           unmapped only      1 = swap ROM_BANK_MID and RAM_BANK_LOW roles
//! ```
//!
//! ## Effective bank mapping
//!
//! ```text
//! State                     $0000-$3FFF (ROM0)                                $4000-$7FFF (ROM1)
//! Unmapped (LOCK=0)         (last_bank - 1) = ...1111110                      last_bank = ...1111111*
//! Mapped, MUX=0             (R_HI<<7)|(R_MID<<5)|(R_LO & R_MASK)              (R_HI<<7)|(R_MID<<5)|adj(R_LO, R_MASK)
//! Mapped, MUX=1, MODE=0     (R_HI<<7)|((A_LO & A_MASK)<<5)|(R_LO & R_MASK)    (R_HI<<7)|(A_LO<<5)|adj(R_LO, R_MASK)
//! Mapped, MUX=1, MODE=1     (R_HI<<7)|(A_LO<<5)|(R_LO & R_MASK)               (R_HI<<7)|(A_LO<<5)|adj(R_LO, R_MASK)
//!
//! State                     $A000-$BFFF (RAM bank)
//! Mapped, MUX=0, MODE=0     (A_HI<<2) | (A_LO & A_MASK)
//! Mapped, MUX=0, MODE=1     (A_HI<<2) | A_LO
//! Mapped, MUX=1 (any MODE)  (A_HI<<2) | R_MID
//! ```
//!
//! Here `R_MASK = (rom_bank_mask_4bit << 1)` (bit 0 is always `0`, so bit 0 of
//! `ROM_BANK_LOW` is always writable), and `adj(r_lo, r_mask) = if (r_lo & !r_mask) == 0 { r_lo | 1 } else { r_lo }`
//! (anti-masked zero forces bit 0 high without altering the stored register) \[2].
//! `*` See U-2062 for unmapped `$4000–$7FFF` bit-0 behavior.
//!
//! # Behaviour and quirks
//!
//! 1. **Startup mapping at end of ROM and dump layout normalization.**
//!    Hardware maps the **last 32 KiB** of the ROM chip (`rom_banks - 2` at
//!    `$0000–$3FFF` and `rom_banks - 1` at `$4000–$7FFF`) while `MAP_LOCK == 0`.
//!    Standard No-Intro and MAME dumps preserve this physical layout, placing
//!    the active Nintendo header and menu at `(rom_size - $8000) + $0100`
//!    (consensus \[1]\[2]\[3]\[4]\[5]).
//!    - *Legacy "menu-at-start" dumps:* `SameBoy` (`Core/mbc.c:141-147`) detects
//!      legacy dumps that erroneously placed the 32 KiB menu at offset `$0000`
//!      (indicated by `$0147 ∈ {$0B..$0D}` at `$0100` rather than at the tail)
//!      and rotates the first 32 KiB to the end \[1]. `TopEmu` keeps ROM bytes
//!      immutable for hashing (`top_cart::gb`) and handles legacy menu-at-start
//!      images via a logical bank-offset rotation flag in the resolved board
//!      profile if explicitly detected!
//!
//! 2. **Write-lock masks (`ROM_BANK_MASK`, `RAM_BANK_MASK`) and optimal init order.**
//!    Masked bits (`mask_bit == 1`) prevent writes to the corresponding bit of
//!    `ROM_BANK_LOW` or `RAM_BANK_LOW` **even while still in unmapped mode**
//!    \[2]. Setting `ROM_BANK_MASK` isolates smaller sub-games (e.g. `11110` =
//!    32 KiB, `11100` = 64 KiB, `11000` = 128 KiB, `10000` = 256 KiB, `00000`
//!    = 512 KiB). Because of write locks, menus configure registers in order:
//!    `$2000` (ROM bank) -> `$6000` (ROM mask/mode/mux) -> `$4000` (RAM/ROM
//!    high/mode-lock) -> `$0000` (RAM mask + `MAP_LOCK = 1`) \[2].
//!    - *Divergence (`SameBoy` bugs):*
//!      - `SameBoy` (`Core/mbc.c:115-120`) has identical `if`/`else` arms for
//!        `mbc1_mode` when `multiplex_mode == 0` (failing to mask `RAM_BANK_LOW`
//!        in mode 0) and initializes `ram_bank_mask = 0x3` (`-1`) instead of `0`
//!        at reset (`Core/mbc.c:261`) \[1].
//!      - `SameBoy` (`Core/memory.c:892`) applies `ram_bank_low = value | ~ram_bank_mask`
//!        instead of preserving masked bits `(old & mask) | (value & !mask)`.
//!      - mGBA (`licensed.c:10-55`) and ares (`board/mmm01.cpp:1-106`) implement
//!        simplified subsets without bank masks or multiplex mode; Gambatte
//!        rejects MMM01 \[3]\[4].
//!    - **Contract:** `TopEmu` implements the full Pan Docs / Tauwasser 7-bit
//!      register specification (preserving masked bits `(old & mask) | (new & !mask)`
//!      and applying `A_LO & A_MASK` in `MUX=0, MODE=0`), which matches all
//!      commercial MMM01 compilations and hardware documentation \[2].
//!
//! 3. **Multiplex mode (`$6000` bit 6).**
//!    When `MULTIPLEX == 1`, `ROM_BANK_MID` and `RAM_BANK_LOW` swap roles so a
//!    sub-game can control 1 MiB or 2 MiB of ROM via its MBC1 `$4000–$5FFF`
//!    register (equivalent to standard large-ROM MBC1), while SRAM is locked to
//!    a single 8 KiB bank selected by `(RAM_BANK_HIGH << 2) | ROM_BANK_MID`
//!    \[1]\[2]. No commercial MMM01 cartridge used multiplex mode.
//!
//! 4. **Anti-masked `00 -> 01` adjustment.**
//!    Only the unmasked bits of `ROM_BANK_LOW` participate in the zero check:
//!    if `(rom_bank_low & !rom_mask) == 0`, bank 1 of the sub-game (`rom_bank_low | 1`)
//!    is mapped at `$4000–$7FFF` without mutating the stored register \[2].
//!
//! 5. **Lock bit (`MAP_LOCK`) permanence.**
//!    Once bit 6 of `$0000–$1FFF` is written `1`, `MAP_LOCK` remains `1` until
//!    a hard power cycle (cannot be cleared by software; consensus \[1]\[2]\[3]\[4]).
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads.
//! - `U-2062` — MMM01 unmapped-mode RAM access, `$4000–$7FFF` LSB while unmapped, and simultaneous `RAM_BANK_MASK` + `MAP_LOCK` write precedence.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:105-125,141-159,259-263`, `Core/memory.c:888-921`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MMM01.md:1-415` (citing Tauwasser's MMM01 hardware documentation).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:280-285,562-565`, `src/gb/mbc/licensed.c:10-55`.
//! 4. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mmm01.cpp:1-106`, `mia/medium/game-boy.cpp:69-81`.
//! 5. MAME 0.289 software list (`gameboy.xml`, CC0-1.0), `varpack`, `momocol2`, `4in1_602..605`.

use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    enable: u8,
    #[id(2)]
    rom: u8,
    #[id(3)]
    ram: u8,
    #[id(4)]
    mode: u8,
}

impl Registers {
    pub const ZERO: Self = Self {
        enable: 0,
        rom: 0,
        ram: 0,
        mode: 0,
    };

    #[must_use]
    pub fn valid(self) -> bool {
        (self.enable | self.rom | self.ram | self.mode) < 128 && self.mode & 2 == 0
    }

    #[must_use]
    pub const fn locked(self) -> bool {
        self.enable & 0x40 != 0
    }

    #[must_use]
    pub const fn ram_enabled(self) -> bool {
        self.locked() && self.enable & 15 == 10
    }

    fn rom_mask(self) -> u8 {
        (self.mode >> 1) & 0x1e
    }

    fn ram_mask(self) -> u8 {
        (self.enable >> 4) & 3
    }

    fn multiplex(self) -> bool {
        self.mode & 0x40 != 0
    }

    #[must_use]
    pub fn rom_bank(self, upper: bool, banks: u16) -> u16 {
        if !self.locked() {
            return banks - 2 + u16::from(upper);
        }
        let low = self.rom & 31;
        let mask = self.rom_mask();
        let low = if upper {
            low | u8::from(low & !mask == 0)
        } else {
            low & mask
        };
        let middle = if self.multiplex() {
            let mask = if upper || self.mode & 1 != 0 {
                3
            } else {
                self.ram_mask()
            };
            self.ram & mask
        } else {
            self.rom >> 5
        };
        (u16::from(self.ram & 0x30) << 3) | (u16::from(middle) << 5) | u16::from(low)
    }

    #[must_use]
    pub fn ram_bank(self) -> u8 {
        let low = if self.multiplex() {
            self.rom >> 5
        } else if self.mode & 1 == 0 {
            self.ram & self.ram_mask()
        } else {
            self.ram & 3
        };
        (self.ram & 0x0c) | low
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        let extended = if self.locked() { 0 } else { 0x7f };
        let (reg, writable) = match addr {
            0..=0x1fff => (&mut self.enable, 15 | extended),
            0x2000..=0x3fff => {
                let mask = (31 & !self.rom_mask()) | (extended & 0x60);
                (&mut self.rom, mask)
            }
            0x4000..=0x5fff => {
                let mask = (3 & !self.ram_mask()) | (extended & 0x7c);
                (&mut self.ram, mask)
            }
            0x6000..=0x7fff => {
                let mask = u8::from(self.ram & 0x40 == 0) | (extended & 0x7c);
                (&mut self.mode, mask)
            }
            _ => return,
        };
        *reg = (*reg & !writable) | (value & writable);
    }
}
