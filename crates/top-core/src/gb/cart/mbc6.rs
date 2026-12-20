// SPDX-License-Identifier: MPL-2.0
//! MBC6 — Nintendo split-bank memory bank controller with 8 Mbit NOR flash (`DMG-MBC6`, `MX29F008TC-14`).
//!
//! # Used in
//!
//! Exclusively in *Net de Get: Minigame @ 100* (Japan, PCB `DMG-A32-01`:
//! `U1 MBC6`, `U2 1 MiB Mask ROM`, `U3 Macronix MX29F008TC-14 8 Mbit Flash`,
//! `U4 W24257S-70LL 32 KiB SRAM`, `U5 MM1134`) \[2]\[4]\[5]. Cartridge type
//! code `$20`.
//!
//! # Overview
//!
//! MBC6 halves the conventional ROM and SRAM banking windows to provide two
//! independently switchable 8 KiB ROM/Flash banks (`$4000–$5FFF` Bank A and
//! `$6000–$7FFF` Bank B, 128 banks = 1 MiB each) and two independently
//! switchable 4 KiB SRAM banks (`$A000–$AFFF` RAM Bank A and `$B000–$BFFF`
//! RAM Bank B, 8 banks = 32 KiB total). Each 8 KiB window can independently
//! map either Mask ROM or the writable 1 MiB Macronix `MX29F008TC-14`
//! (Nintendo Power GB Memory-class) NOR flash chip, which stores downloaded
//! minigames alongside a 256-byte hidden region \[2]\[3]\[4].
//!
//! SameBoy does not implement MBC6 (`Core/mbc.c:1-40` leaves `$20` unmapped
//! as `GB_NO_MBC`), and mGBA/ares emulate banking without flash programming.
//! The flash command state machine therefore adopts Pan Docs / endrift /
//! `iceboy` hardware documentation as primary evidence \[2].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name        Bits  Reset  Function
//! $0000-$03FF   W    RAMG        7..0  $00    RAM enable: $0A enables SRAM, $00 (else) disables
//! $0400-$07FF   W    RAMB_A      2..0  $0     4 KiB SRAM bank for $A000-$AFFF (0..7)
//! $0800-$0BFF   W    RAMB_B      2..0  $0     4 KiB SRAM bank for $B000-$BFFF (0..7)
//! $0C00-$0FFF   W    FLASH_EN    0     $0     Flash /CE gate: 1 = flash enabled, 0 = disabled
//! $1000-$1FFF*  W    FLASH_WP    0     $0     Flash /WP pin: 1 = allow erase/program of sector 0 & hidden region
//! $2000-$27FF   W    BANK_A      6..0  $02    8 KiB ROM or Flash bank number for $4000-$5FFF (0..127)
//! $2800-$2FFF   W    SEL_A       3     $0     Bank A medium: $00 = ROM, $08 (bit 3 = 1) = Flash
//! $3000-$37FF   W    BANK_B      6..0  $03    8 KiB ROM or Flash bank number for $6000-$7FFF (0..127)
//! $3800-$3FFF   W    SEL_B       3     $0     Bank B medium: $00 = ROM, $08 (bit 3 = 1) = Flash
//! $4000-$5FFF   R/W  WIN_A       7..0  -      ROM bank A (R) or Flash bank A (R/W when FLASH_EN=1 & SEL_A=1)
//! $6000-$7FFF   R/W  WIN_B       7..0  -      ROM bank B (R) or Flash bank B (R/W when FLASH_EN=1 & SEL_B=1)
//! $A000-$AFFF   R/W  SRAM_A      7..0  -      Selected 4 KiB SRAM bank A (open bus when RAMG=0)
//! $B000-$BFFF   R/W  SRAM_B      7..0  -      Selected 4 KiB SRAM bank B (open bus when RAMG=0)
//! ```
//!
//! `*` Pan Docs notes `$1000` for `FLASH_WP`; ares decodes `$1000–$1FFF` and
//! mGBA decodes `$1000–$13FF` (see U-2056).
//!
//! ## Macronix `MX29F008TC-14` flash command table
//!
//! Commands are written directly through Bank A (`X=4, Y=5`) or Bank B
//! (`X=6, Y=7`) while `FLASH_EN == 1` and the target window selects Flash.
//! Unlock addresses `$5555` and `$2AAA` map to Flash bank 2 (`2:Y555`) and
//! Flash bank 1 (`1:XAAA`) respectively \[2]:
//!
//! ```text
//! Cycle 1     Cycle 2     Cycle 3     Cycle 4     Cycle 5     Cycle 6       Operation
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$80  2:Y555=$AA  1:XAAA=$55  sec:????=$30  Erase 128 KiB sector -> $FF
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$80  2:Y555=$AA  1:XAAA=$55  2:Y555=$10    Erase chip (sectors 1..7 + sec 0 if unprot)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$04    Erase 256 B hidden region* -> $FF
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$90  -           -           -             JEDEC ID mode ($XXX0=$C2, $XXX1=$81)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$77  2:Y555=$AA  1:XAAA=$55  2:Y555=$77    Read 256 B hidden region
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$A0  [128 B page writes + commit != $F0]   Program 128 B aligned page
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$E0    Program hidden region* (128 B pages)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$40    Unprotect sector 0* (non-volatile)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$20    Protect sector 0* (non-volatile)
//! ?:????=$F0  -           -           -           -           -             Exit ID / hidden / status -> Read Array
//! ```
//!
//! `*` Requires `FLASH_WP == 1` (`/WP` high) in addition to `FLASH_EN == 1`.
//!
//! # Behaviour and quirks
//!
//! 1. **Split ROM/Flash and SRAM windows.**
//!    `$0000–$3FFF` is always fixed to the first 16 KiB of Mask ROM (8 KiB
//!    banks 0 and 1). Bank A (`$4000–$5FFF`) and Bank B (`$6000–$7FFF`) select
//!    independent 8 KiB banks from either ROM or Flash. RAM Bank A
//!    (`$A000–$AFFF`) and RAM Bank B (`$B000–$BFFF`) select independent 4 KiB
//!    banks from the 32 KiB SRAM (consensus \[2]\[3]\[4]).
//!    - *Divergence:* At reset, mGBA initializes ROM half-banks to `2` and `3`
//!      (mapping contiguous bytes `$4000–$7FFF`) \[3] (`src/gb/mbc.c:557-560`),
//!      whereas ares resets both region bank registers to `0` \[4]. TopEmu
//!      defaults Bank A = `2` and Bank B = `3` (matching contiguous bank 1 on
//!      power-on), and RAM Bank A = `0`, RAM Bank B = `0`.
//!
//! 2. **Flash chip enable (`FLASH_EN`) vs write protect (`FLASH_WP`).**
//!    - When `FLASH_EN == 0`, the flash `/CE` pin is inactive: reads from a
//!      window with `SEL == 1` return `$FF` (open bus) and writes are ignored
//!      (single-source (Pan Docs) \[2]).
//!    - `FLASH_WP` controls only the flash `/WP` pin, protecting **sector 0**
//!      (the first 128 KiB, banks `0..15`) and the **256-byte hidden region**.
//!      Sectors `1..7` remain erasable and programmable whenever `FLASH_EN == 1`,
//!      even with `FLASH_WP == 0` \[2].
//!    - Sector 0 has a second, **non-volatile** protection latch toggled via
//!      the Protect (`$20`) and Unprotect (`$40`) commands while `FLASH_WP == 1`.
//!      Both `FLASH_WP == 1` and non-volatile sector-0 unprotected are needed
//!      to modify sector 0 \[2].
//!
//! 3. **Page programming, sector erase and status polling.**
//!    - The 1 MiB flash comprises **eight 128 KiB sectors** (16 × 8 KiB banks
//!      each; sector `s` begins at 8 KiB bank `s * 16`). Sector erase (`$30`)
//!      erases the sector containing the cycle-6 write address to `$FF`. Chip
//!      erase (`$10`) erases sectors `1..7`, erases sector 0 only if
//!      unprotected by both `FLASH_WP` and the non-volatile latch, and **never**
//!      erases the 256-byte hidden region \[2].
//!    - Programming (`$A0` or hidden `$E0`) buffers up to 128 bytes aligned
//!      within a 128-byte page (`addr & !0x7F`), then commits on a final write
//!      (any value except `$F0`) to the last address. NOR flash writes can only
//!      clear `1 -> 0` (`flash[a] &= byte`); restoring `0 -> 1` requires sector
//!      erase \[2].
//!    - After erase, program, or (un-)protect commands, reading flash returns
//!      a status byte until `$F0` exits to read-array mode: bit 7 (`$80`) =
//!      ready/done, bit 4 (`$10`) = timeout, bit 1 (`$02`) = sector 0
//!      protected \[2]. Exact hardware busy-cycle latencies and Sharp vs
//!      Macronix status differences are tracked in U-2056.
//!
//! 4. **Durable representation (cross-reference to `top_cart::gb`).**
//!    MBC6 has two distinct non-volatile arrays plus metadata:
//!    - 32 KiB battery-backed SRAM (`W24257S-70LL`),
//!    - 1 MiB NOR flash (`MX29F008TC-14`, initialized to `$FF` when blank),
//!    - 256-byte hidden flash region (initialized to `$FF` when blank),
//!    - 1-bit non-volatile sector-0 protection flag (default `false`).
//!    `top_cart::gb` specifies the versioned durable container and import/export
//!    interoperability with mGBA's concatenated `32 KiB SRAM + 1 MiB Flash`
//!    and ares's split `.ram` + `.flash` files.
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads.
//! - `U-2056` — MBC6 flash program/erase durations, `$1000` `/WP` decode width, and status toggle bits.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:1-40` (confirms MBC6 is unsupported in SameBoy).
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC6.md:1-178` (citing endrift GBDev thread #544 and `iceboy` NP GB Memory documentation).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:66-108,244-272,394-403,556-561`, `src/gb/mbc/mbc.c:252-337`.
//! 4. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc6.cpp:1-137`.
//! 5. MAME 0.289 software list (`gbcolor.xml`, CC0-1.0), `netdeget` (`DMG-A32-01` PCB inventory).
