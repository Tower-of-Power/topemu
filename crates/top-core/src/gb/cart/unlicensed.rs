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
//! SameBoy and ares do not implement unlicensed commercial mappers (SameBoy
//! implements only the modern homebrew `TPP1` specification), Gambatte
//! implements only Sachen MMC1, and mGBA implements the widest clean-room
//! catalog of documented unlicensed boards \[1]\[3]\[4]. TopEmu explicitly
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
//!      headers and init stubs); TopEmu initializes deterministically to 32 KiB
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
//!        keys `xor[0..3]`. Every byte read from `$4000–$7FFF` is XORed with
//!        `xor[unreordered_bank_no & 3]`.
//!      - `$2000–$2FFF`: saves `bank_no`, reorders its bits via `mode`, updates
//!        active XOR key, and forwards to MBC5.
//!
//! 8. **Explicitly out-of-scope unlicensed boards (rationale).**
//!    - **Rocket (`ROCK`), GGB81, PKJD, VF001, Liebao, Yong, Chong, SLMulti,
//!      Lasama, SM3SP, GBCK003, NewGBCHK:** Excluded from M-GB implementation
//!      because their hardware schematics/protection tables are incomplete or
//!      unverified (even mGBA leaves `ROCK`, `LBMC`, `LIBA`, `VF01`, `SKL8`
//!      unimplemented as `AUTODETECT` \[4] `mbc.c:124-138`).
//!    - **EMS and Bung flashcart multicarts:** Excluded from M-GB because Pan
//!      Docs explicitly marks EMS unverified on authentic hardware \[2]
//!      (`othermbc.md:14-18`) and neither is a retail Game Boy cartridge board.
//!    - **TPP1:** Modern community homebrew specification supported by SameBoy
//!      (`Core/mbc.c:134-138,159-164`); deferred to Tier 3 / future homebrew
//!      scope rather than mixed into historical unlicensed boards.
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
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/othermbc.md:1-113`.
//! 3. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:190-444,812-860,1080-1165` (Sachen MMC1).
//! 4. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:109-242,438-510`, `src/gb/mbc/mbc.c:564-576`, `src/gb/mbc/unlicensed.c:1-601`.
//! 5. MAME 0.289 software lists (`gameboy.xml`, `gbcolor.xml`, CC0-1.0), unlicensed board entries.
