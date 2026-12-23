// SPDX-License-Identifier: MPL-2.0
//! Unlicensed and aftermarket Game Boy mappers — Wisdom Tree, Sachen MMC1/MMC2, Li Cheng, BBD, Hitek, NT Old/New, Sintax, M161 and scope boundary.
//!
//! # Used in
//!
//! Unlicensed retail and compilation cartridges for DMG and GBC (Wisdom Tree
//! religious titles, Sachen 4-in-1 / 8-in-1 carts, Mani 4-in-1 `M161`, and
//! Asian CGB unlicensed/bootleg boards: Li Cheng, BBD, Hitek, NT Old/New,
//! Sintax) \[2]\[3]\[4]\[5]. None of these boards use licensed `$0147` codes;
//! they are identified via the SHA-1 fact table or structural heuristics in
//! `top_cart::gb`.
//!
//! # Overview
//!
//! `SameBoy` and ares do not implement unlicensed commercial mappers (`SameBoy`
//! implements only the modern homebrew `TPP1` specification), Gambatte
//! implements only Sachen MMC1, and mGBA implements the widest clean-room
//! catalog of documented unlicensed boards \[1]\[3]\[4]. `TopEmu` explicitly
//! partitions unlicensed mappers into **Supported (Tier 2)** — boards with
//! clear, deterministic hardware behavior documented by Pan Docs, Gambatte, or
//! mGBA — and **Explicitly Out-of-Scope** — boards with undumped/incomplete
//! protection logic or unverified hardware specs.
//!
//! # Register / port map
//!
//! ## Support matrix and register summary
//!
//! ```text
//! Mapper        Status           ROM banking / protection summary
//! Wisdom Tree   Supported (T2)   W $0000-$7FFF: 32 KiB bank = addr[7:0] (data ignored; 74LS377); no RAM
//! M161          Supported (T2)   W $0000-$7FFF (one-shot): 32 KiB bank = val[2:0], locks until power cycle
//! Sachen MMC1   Supported (T2)   A0<->A6, A1<->A4 scramble on $0100-$01FF; A7=1 lock for 49 reads; base/bank/mask regs
//! Sachen MMC2   Supported (T2)   Same scramble/banking as MMC1 + 2-stage DMG->CGB unlock; optional always-on SRAM
//! Li Cheng      Supported (T2)   MBC5 clone ignoring writes in $2101-$2FFF (copy-protection filter)
//! BBD           Supported (T2)   MBC5 clone + $2001 data bit-reorder (3-bit) + $2080 bank bit-reorder (3-bit)
//! Hitek         Supported (T2)   BBD-family MBC5 clone with full 8-mode reorder tables (reset mode=7), ignores $0300
//! NT Old 1 / 2  Supported (T2)   MBC3-like + $5000-$5003 multicart base/mask/bit-swap (Type 2 adds rumble)
//! NT New        Supported (T2)   MBC5-like + $14xx enables split 8 KiB banks ($2000-$23FF / $2400-$27FF, min bank 2)
//! Sintax        Supported (T2)   MBC5-like + $5x1x 4-bit bank reorder (reset $F) + $7x2x..$7x5x 4-entry XOR key
//! Rocket        Out of scope     Incomplete hardware documentation (mGBA TODO / AUTODETECT; U-2063)
//! GGB81 / PKJD  Out of scope     Single-publisher bootleg protection; incomplete specs (U-2063)
//! EMS / Bung    Out of scope     Unverified flashcart multicart protocols (Pan Docs unverified warning; U-2063)
//! TPP1          Deferred (T3)    Modern homebrew spec (SameBoy supports; not a historical retail mapper)
//! Misc bootlegs Out of scope     VF001, Liebao, Yong, Chong, SLMulti, Lasama, SM3SP, GBCK003, NewGBCHK (U-2063)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Wisdom Tree (`74LS377` octal latch).**
//!    - A single 74LS377 latches the lower address lines `A7..A0` on the rising
//!      edge of `/WR` for any write to `$0000–$7FFF` (mGBA checks `$0000–$3FFF`,
//!      `unlicensed.c:11-23`; Pan Docs specifies `$0000–$7FFF`, `othermbc.md:77-83`).
//!      The written data byte is ignored because the bus data is invalid on
//!      `/WR` rising edge (consensus \[2]\[4]).
//!    - Switches the **entire 32 KiB** (`$0000–$7FFF`) as one bank:
//!      `rom0_bank = bank * 2`, `rom1_bank = bank * 2 + 1`, masked modulo
//!      `(rom_banks - 1)`. No external RAM.
//!    - Power-on bank is undefined on real 74LS377 silicon (all banks duplicate
//!      headers and init stubs); `TopEmu` initializes deterministically to 32 KiB
//!      bank `0`.
//!
//! 2. **M161 (Mani 4-in-1 compilation).**
//!    - First write to `$0000–$7FFF` latches `bank = value & $07` (selecting
//!      32 KiB slot `bank * 2` and `bank * 2 + 1`) and permanently sets a lock
//!      bit so all subsequent writes are ignored until power cycle
//!      (`single-source (mGBA)` \[4] `mbc/mbc.c:564-576`). No SRAM.
//!
//! 3. **Sachen MMC1 and MMC2.**
//!    - **Header address scramble:** Whenever CPU address is in `$0100–$01FF`
//!      (`A15..A9 = 0, A8 = 1`), the mapper swaps address bits pairwise:
//!      `A0 <-> A6` and `A1 <-> A4` (an involution:
//!      `(addr & !$53) | ((addr>>6)&1) | ((addr>>3)&2) | ((addr<<3)&$10) | ((addr<<6)&$40)`)
//!      (consensus \[3]\[4]).
//!    - **Logo boot lock:** At power-on, the mapper starts locked, forcing
//!      `A7 = 1` on reads in `$0100–$01FF` so the boot ROM's logo display pass
//!      reads the Sachen logo at `$0184–$01B3`. After `$31` (49) `A15`
//!      high-to-low transitions / `$01xx` reads (48 logo reads in Gambatte's
//!      approximation), MMC1 unlocks (`A7` unforced) so the boot ROM's logo
//!      verification pass reads the genuine Nintendo logo at `$0104–$0133`
//!      (consensus \[3]\[4]). On MMC2, a two-stage lock transitions
//!      `LOCKED_DMG -> LOCKED_CGB` upon `$C000+` access or `$31` reads of
//!      `(addr & $8700) == $0100`, and `LOCKED_CGB -> UNLOCKED` after another
//!      `$31` reads (`single-source (mGBA)` \[4] `unlicensed.c:434-508`, U-2063).
//!    - **Banking registers:**
//!      - `$0000–$1FFF` (W): `base_bank = value`, **gated** on `(rom_bank & $30) == $30`.
//!      - `$2000–$3FFF` (W): `rom_bank = if value == 0 { 1 } else { value }`.
//!      - `$4000–$5FFF` (W): `bank_mask = value`, **gated** on `(rom_bank & $30) == $30`.
//!      - Effective banks: `rom0 = base_bank & bank_mask`,
//!        `rom1 = (base_bank & bank_mask) | (rom_bank & !bank_mask)`
//!        (consensus \[3]\[4]).
//!    - MMC1 has no SRAM; MMC2 may fit always-enabled SRAM (`$A000–$BFFF`).
//!
//! 4. **Li Cheng.**
//!    - Identical to MBC5 except writes to `$2101–$2FFF` (`addr > $2100 && addr < $3000`)
//!      are silently ignored as copy protection (`single-source (mGBA)` \[4]
//!      `unlicensed.c:425-432`).
//!
//! 5. **BBD and Hitek.**
//!    - MBC5-derived boards intercepting `$2000`, `$2001`, and `$2080` (decoded
//!      by `addr & $F0FF`):
//!      - `$2001`: sets 3-bit `data_swap_mode` (`value & 7`), applying a mode-indexed
//!        8-bit permutation to every byte read from `$4000–$7FFF`.
//!      - `$2080`: sets 3-bit `bank_swap_mode` (`value & 7`), applying a mode-indexed
//!        8-bit permutation to the bank value written at `$2000` before forwarding
//!        to MBC5.
//!      - BBD resets modes to `0` (identity); known permutations are data modes
//!        `{0, 4, 5, 7}` and bank modes `{0, 3, 5}` (modes `1, 2, 6` data and
//!        `1, 2, 4, 6, 7` bank are unconfirmed, tracked in U-2063).
//!      - Hitek defines all 8 data and bank permutations, resets both modes to
//!        `7`, and ignores writes to `(addr & $F0FF) == $0300`
//!        (`single-source (mGBA)` \[4] `unlicensed.c:260-390`).
//!
//! 6. **NT Old (Type 1 / Type 2) and NT New.**
//!    - **NT Old 1/2:** `$0000–$1FFF` delegates to MBC3 RAM enable;
//!      `$2000–$3FFF` selects bank (5-bit on Type 1, 8-bit on Type 2; `0 -> 1`,
//!      optional bit-reorder permutation if `swapped`, masked to `bank_count`,
//!      offset by `base_bank`); `$5000–$5003` (`addr & 3`) sets multicart
//!      `base_bank = (val & $3F) * 2` (`reg 1`), `bank_count ∈ {2,4,8,16,32}`
//!      and optional 8 KiB SRAM enable (`reg 2`), and `swapped = bit 4` (`reg 3`).
//!      Type 2 additionally enables rumble via `$5001` bit 7 and drives rumble
//!      from `$4000–$5FFF` (`bit 3` when swapped, `bit 1` otherwise)
//!      (`single-source (mGBA)` \[4] `unlicensed.c:103-235`).
//!    - **NT New:** MBC5-compatible until a write to `$1400–$14FF` sets
//!      `split_mode = true`, after which `$2000–$23FF` and `$2400–$27FF` switch
//!      independent 8 KiB ROM half-banks at `$4000–$5FFF` and `$6000–$7FFF`
//!      (values `< 2` clamped to `2`) (`single-source (mGBA)` \[4]
//!      `unlicensed.c:237-258`).
//!
//! 7. **Sintax.**
//!    - MBC5-derived board with two protection layers (`single-source (mGBA)`
//!      \[4] `unlicensed.c:510-601`):
//!      - `(addr & $F0F0) == $5010`: sets 4-bit bank-reorder `mode` (resets to
//!        `$0F` = identity; known modes `$0, $1, $5, $7, $9, $B, $D, $F`; even
//!        modes `$2, $4, $6, $8, $A, $C, $E` and `$3` unknown, U-2063) and
//!        re-applies the current bank selection.
//!      - `$7000–$7FFF`: `(addr & $00F0) >> 4` in `2..=5` loads four 8-bit XOR
//!        keys `xor[0..3]`. Every byte read from `$4000–$7FFF` is `XORed` with
//!        `xor[unreordered_bank_no & 3]`.
//!      - `$2000–$2FFF`: saves `bank_no`, reorders its bits via `mode`, updates
//!        active XOR key, and forwards to MBC5.
//!
//! 8. **Explicitly out-of-scope unlicensed boards (rationale).**
//!    - **Rocket (`ROCK`), GGB81, PKJD, VF001, Liebao, Yong, Chong, `SLMulti`,
//!      Lasama, SM3SP, GBCK003, `NewGBCHK`:** Excluded from M-GB implementation
//!      because their hardware schematics/protection tables are incomplete or
//!      unverified (even mGBA leaves `ROCK`, `LBMC`, `LIBA`, `VF01`, `SKL8`
//!      unimplemented as `AUTODETECT` \[4] `mbc.c:124-138`).
//!    - **EMS and Bung flashcart multicarts:** Excluded from M-GB because Pan
//!      Docs explicitly marks EMS unverified on authentic hardware \[2]
//!      (`othermbc.md:14-18`) and neither is a retail Game Boy cartridge board.
//!    - **TPP1:** Modern community homebrew specification supported by `SameBoy`
//!      (`Core/mbc.c:134-138,159-164`); deferred to Tier 3 / future homebrew
//!      scope rather than mixed into historical unlicensed boards.
//!
//!    Attempting to load an image resolved to an out-of-scope board returns a
//!    clear `UnsupportedMapper` diagnostic in `top_cart::gb` rather than
//!    silently running under the wrong mapper.
//!
//! # Known unknowns
//!
//! - `U-2063` — Unconfirmed BBD/Sintax bit-reorder modes, Rocket and other out-of-scope bootleg PCBs, and Sachen MMC2 exact lock-transition counts on CGB/AGB.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:134-164` (TPP1 homebrew; confirms commercial unlicensed mappers absent).
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/othermbc.md:1-113`.
//! 3. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:190-444,812-860,1080-1165` (Sachen MMC1).
//! 4. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:109-242,438-510`, `src/gb/mbc/mbc.c:564-576`, `src/gb/mbc/unlicensed.c:1-601`.
//! 5. MAME 0.289 software lists (`gameboy.xml`, `gbcolor.xml`, CC0-1.0), unlicensed board entries.

use top_state::Pod;

use super::{MapperKind as M, mbc5};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    bank: u8,
    #[id(2)]
    base: u8,
    #[id(3)]
    mask: u8,
    #[id(4)]
    locked: bool,
    #[id(5)]
    logo_stage: u8,
    #[id(6)]
    logo_reads: u8,
    #[id(7)]
    data_mode: u8,
    #[id(8)]
    bank_mode: u8,
    #[id(9)]
    split: Option<[u16; 2]>,
    #[id(10)]
    xor: [u8; 4],
    #[id(11)]
    rumble_enabled: bool,
    #[id(12)]
    swapped: bool,
}

impl Registers {
    #[must_use]
    pub fn cold(mapper: M) -> Self {
        Self {
            bank: u8::from(matches!(
                mapper,
                M::SachenMmc1 | M::SachenMmc2 | M::NtOld1 | M::NtOld2 | M::Sintax
            )),
            logo_stage: match mapper {
                M::SachenMmc1 => 1,
                M::SachenMmc2 => 2,
                _ => 0,
            },
            data_mode: if mapper == M::Hitek { 7 } else { 0 },
            bank_mode: match mapper {
                M::Hitek => 7,
                M::Sintax => 15,
                _ => 0,
            },
            split: None,
            xor: [0; 4],
            rumble_enabled: false,
            swapped: false,
            ..Self::ZERO
        }
    }

    const ZERO: Self = Self {
        bank: 0,
        base: 0,
        mask: 0,
        locked: false,
        logo_stage: 0,
        logo_reads: 0,
        data_mode: 0,
        bank_mode: 0,
        split: None,
        xor: [0; 4],
        rumble_enabled: false,
        swapped: false,
    };

    #[must_use]
    pub fn valid(self, mapper: M) -> bool {
        let cold = Self::cold(mapper);
        match mapper {
            M::WisdomTree => {
                self == Self {
                    bank: self.bank,
                    ..cold
                }
            }
            M::M161 => {
                self.bank < 8
                    && (self.locked || self.bank == 0)
                    && self
                        == Self {
                            bank: self.bank,
                            locked: self.locked,
                            ..cold
                        }
            }
            M::SachenMmc1 | M::SachenMmc2 => self.valid_sachen(cold),
            M::Bbd | M::Hitek => {
                self.bank_mode < 8
                    && self.data_mode < 8
                    && self
                        == Self {
                            data_mode: self.data_mode,
                            bank_mode: self.bank_mode,
                            ..cold
                        }
            }
            M::NtOld1 | M::NtOld2 => {
                self.base < 128
                    && self.base & 1 == 0
                    && self.bank != 0
                    && (mapper == M::NtOld2 || (self.bank < 32 && !self.rumble_enabled))
                    && self
                        == Self {
                            bank: self.bank,
                            base: self.base,
                            swapped: self.swapped,
                            rumble_enabled: self.rumble_enabled,
                            ..cold
                        }
            }
            M::NtNew => {
                self.split
                    .is_none_or(|banks| banks.iter().all(|&b| (2..1024).contains(&b)))
                    && self
                        == Self {
                            split: self.split,
                            ..cold
                        }
            }
            M::Sintax => {
                self.bank_mode < 16
                    && self
                        == Self {
                            bank: self.bank,
                            bank_mode: self.bank_mode,
                            xor: self.xor,
                            ..cold
                        }
            }
            _ => self == cold,
        }
    }

    fn valid_sachen(self, cold: Self) -> bool {
        self.bank != 0
            && self.logo_stage <= cold.logo_stage
            && self.logo_reads < 49
            && (self.logo_stage != 0 || self.logo_reads == 0)
            && self
                == Self {
                    bank: self.bank,
                    base: self.base,
                    mask: self.mask,
                    logo_stage: self.logo_stage,
                    logo_reads: self.logo_reads,
                    ..cold
                }
    }

    pub fn observe(&mut self, addr: u16, read: bool) {
        if self.logo_stage == 2 && addr >= 0xc000 {
            self.logo_stage = 1;
            self.logo_reads = 0;
        } else if self.logo_stage != 0 && read && addr & 0x8700 == 0x0100 {
            self.logo_reads += 1;
            if self.logo_reads == 49 {
                self.logo_stage -= 1;
                self.logo_reads = 0;
            }
        }
    }

    #[must_use]
    pub fn rom_bank(self, mapper: M, upper: bool, mbc5: mbc5::Registers) -> u16 {
        match mapper {
            M::WisdomTree | M::M161 => u16::from(self.bank) * 2 + u16::from(upper),
            M::SachenMmc1 | M::SachenMmc2 => {
                let base = self.base & self.mask;
                u16::from(if upper {
                    base | (self.bank & !self.mask)
                } else {
                    base
                })
            }
            M::NtOld1 | M::NtOld2 => {
                u16::from(self.base) + if upper { u16::from(self.bank) } else { 0 }
            }
            _ if upper => mbc5.rom_bank,
            _ => 0,
        }
    }

    #[must_use]
    pub fn rom_offset(self, mapper: M, addr: u16, bank: usize, rom_banks: usize) -> usize {
        if let Some(banks) = self.split.filter(|_| addr >= 0x4000) {
            let bank = usize::from(banks[usize::from(addr >= 0x6000)]) & (rom_banks * 2 - 1);
            return bank * 0x2000 + usize::from(addr & 0x1fff);
        }
        let offset = if matches!(mapper, M::SachenMmc1 | M::SachenMmc2) && addr & 0xff00 == 0x0100 {
            let addr = if self.logo_stage != 0 {
                addr | 0x80
            } else {
                addr
            };
            (addr & !0x53)
                | ((addr >> 6) & 1)
                | ((addr >> 3) & 2)
                | ((addr << 3) & 0x10)
                | ((addr << 6) & 0x40)
        } else {
            addr & 0x3fff
        };
        bank * 0x4000 + usize::from(offset)
    }

    #[must_use]
    pub fn read(self, mapper: M, addr: u16, value: u8) -> u8 {
        if mapper == M::Sintax && addr >= 0x4000 {
            value ^ self.xor[usize::from(self.bank & 3)]
        } else {
            // U-2063: BBD/Hitek data permutations are absent from the implementation spec.
            value
        }
    }

    pub fn write(&mut self, mbc5: &mut mbc5::Registers, mapper: M, addr: u16, value: u8) {
        if addr > 0x7fff {
            return;
        }
        match mapper {
            M::WisdomTree => self.bank = addr.to_le_bytes()[0],
            M::M161 if !self.locked => {
                self.bank = value & 7;
                self.locked = true;
            }
            M::SachenMmc1 | M::SachenMmc2 => match addr {
                0..=0x1fff if self.bank & 0x30 == 0x30 => self.base = value,
                0x2000..=0x3fff => self.bank = value.max(1),
                0x4000..=0x5fff if self.bank & 0x30 == 0x30 => self.mask = value,
                _ => {}
            },
            M::LiCheng if !(0x2101..0x3000).contains(&addr) => mbc5.write(addr, value, false),
            M::Bbd | M::Hitek => self.write_bbd(mbc5, mapper, addr, value),
            M::NtOld1 | M::NtOld2 => self.write_nt_old(mbc5, mapper, addr, value),
            M::NtNew => self.write_nt_new(mbc5, addr, value),
            M::Sintax => self.write_sintax(mbc5, addr, value),
            _ => {}
        }
    }

    fn write_bbd(&mut self, mbc5: &mut mbc5::Registers, mapper: M, addr: u16, value: u8) {
        // Hitek ignores writes to $0300; check before masking with 0xf0ff (which clears bits 11..8).
        if mapper == M::Hitek && addr == 0x0300 {
            return;
        }
        match addr & 0xf0ff {
            0x2001 => self.data_mode = value & 7,
            0x2080 => self.bank_mode = value & 7,
            0x2000 => mbc5.write(0x2000, value, false), // U-2063: missing bank permutations.
            _ => mbc5.write(addr, value, false),
        }
    }

    fn write_nt_old(&mut self, mbc5: &mut mbc5::Registers, mapper: M, addr: u16, value: u8) {
        match addr {
            0..=0x1fff => mbc5.ram_enable = value & 15 == 10,
            0x2000..=0x3fff => {
                self.bank = (value & if mapper == M::NtOld1 { 31 } else { 255 }).max(1);
            }
            0x5000..=0x5003 => match addr & 3 {
                1 => {
                    self.base = (value & 63) * 2;
                    self.rumble_enabled = mapper == M::NtOld2 && value & 0x80 != 0;
                    if !self.rumble_enabled {
                        mbc5.set_rumble(false);
                    }
                }
                // U-2063: register 2 decoding and swapped bank permutation are unspecified.
                3 => self.swapped = value & 16 != 0,
                _ => {}
            },
            0x4000..=0x5fff if mapper == M::NtOld2 => {
                let bit = if self.swapped { 8 } else { 2 };
                mbc5.set_rumble(self.rumble_enabled && value & bit != 0);
            }
            _ => {}
        }
    }

    fn write_nt_new(&mut self, mbc5: &mut mbc5::Registers, addr: u16, value: u8) {
        match addr {
            0x1400..=0x14ff => {
                let bank = (mbc5.rom_bank * 2).max(2);
                let _ = self.split.get_or_insert([bank, bank + 1]);
            }
            0x2000..=0x27ff if self.split.is_some() => {
                if let Some(banks) = &mut self.split {
                    banks[usize::from(addr >= 0x2400)] = u16::from(value.max(2));
                }
            }
            0x2800..=0x3fff if self.split.is_some() => {}
            _ => mbc5.write(addr, value, false),
        }
    }

    fn write_sintax(&mut self, mbc5: &mut mbc5::Registers, addr: u16, value: u8) {
        match addr {
            0x5000..=0x5fff if addr & 0xf0f0 == 0x5010 => {
                self.bank_mode = value & 15;
                mbc5.write(0x2000, self.bank, false); // U-2063: only identity is specified.
            }
            0x7000..=0x7fff => {
                if let Some(key) = self
                    .xor
                    .get_mut(usize::from((addr >> 4) & 15).wrapping_sub(2))
                {
                    *key = value;
                }
            }
            0x2000..=0x2fff => {
                self.bank = value;
                mbc5.write(addr, value, false);
            }
            _ => mbc5.write(addr, value, false),
        }
    }
}
