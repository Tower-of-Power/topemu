// SPDX-License-Identifier: MPL-2.0
//! MBC3 and MBC30 — Nintendo memory bank controller with optional 32.768 kHz real-time clock (`MBC3`, `MBC3A`, `MBC3B`, `MBC30`).
//!
//! # Used in
//!
//! Late DMG and GBC cartridges up to 2 MiB ROM / 32 KiB RAM, with or without
//! an external 32.768 kHz quartz crystal for real-time clock (RTC) tracking
//! (e.g. *Pokémon Gold/Silver/Crystal*, *Harvest Moon GB/2/3*, *Wario Land II*),
//! plus the **MBC30** expanded silicon used commercially in Japanese
//! *Pocket Monsters: Crystal Version* (`DMG-MHEU-01`, 2 MiB ROM + 64 KiB
//! accessible RAM + RTC) and homebrew/test ROMs up to 4 MiB ROM (`mbc3-tester`)
//! \[1]\[2]\[3]\[7]\[8].
//!
//! **Distinct board variants:**
//! - **MBC3 without RTC:** `$11` (MBC3), `$12` (MBC3+RAM), `$13` (MBC3+RAM+BATTERY).
//! - **MBC3 with RTC:** `$0F` (MBC3+TIMER+BATTERY), `$10` (MBC3+TIMER+RAM+BATTERY).
//! - **MBC30 (with or without RTC):** same `$0F–$13` header codes whenever ROM
//!   exceeds 2 MiB (> 128 banks) or SRAM exceeds 32 KiB (> 4 banks, `$0149 = $05`),
//!   or selected by the fact table \[1]\[2]\[3].
//!
//! # Overview
//!
//! MBC3 replaces MBC1's split 5+2-bit ROM bank scheme with a contiguous 7-bit
//! ROM bank register (8-bit on MBC30), eliminating the `$20/$40/$60` bank
//! holes. Only bank `0` translates to bank `1`. External SRAM is switched via
//! `$4000–$5FFF` (4 × 8 KiB = 32 KiB on MBC3; 8 × 8 KiB = 64 KiB on MBC30).
//! On RTC-equipped variants, the same register maps five 8-bit RTC shadow
//! registers (`$08–$0C`) into `$A000–$BFFF`, backed by an independent
//! 32.768 kHz crystal oscillator (15-bit sub-second divider) and a CR2025 coin
//! cell \[2]\[3]\[7].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name     Bits   Reset  Function
//! $0000-$1FFF   W    RAMG     3..0   $0     RAM & RTC gate: (val & $0F) == $0A enables, else disables
//! $2000-$3FFF   W    ROMB     6..0*  $0**   ROM bank for $4000-$7FFF (*7..0 on MBC30; **0 -> 1)
//! $4000-$5FFF   W    RAMB/RTC 3..0   $0     $00-$03 ($00-$07 MBC30) = RAM bank; $08-$0C = RTC reg (RTC variant only)
//! $6000-$7FFF   W    LATCH    7..0   $00    Write $00 then $01 to latch live RTC counters (RTC variant only)
//! $A000-$BFFF   R/W  RAM/RTC  7..0   -      Selected 8 KiB SRAM bank, or latched (R) / live (W) RTC register
//! ```
//!
//! ## RTC registers (`$4000–$5FFF` = `$08–$0C`, RTC variants only)
//!
//! ```text
//! Select  Name    Valid mask  Normal range   Bit fields (unused bits read 0)
//! $08     RTC S   $3F (5..0)  0..59 ($00-$3B) Seconds; writing resets sub-second divider to 0
//! $09     RTC M   $3F (5..0)  0..59 ($00-$3B) Minutes; writing preserves sub-second divider
//! $0A     RTC H   $1F (4..0)  0..23 ($00-$17) Hours; writing preserves sub-second divider
//! $0B     RTC DL  $FF (7..0)  0..255         Day counter bits 7..0; writing preserves sub-second divider
//! $0C     RTC DH  $C1         0..1 (bit 0)   Bit 0: Day bit 8 (total 0..511)
//!                                            Bit 6: HALT (0 = running, 1 = stopped/frozen)
//!                                            Bit 7: Day carry/overflow (1 = wrapped past 511; sticky)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **MBC3 without RTC vs MBC3 with RTC are distinct hardware variants.**
//!    Boards without a 32.768 kHz crystal (`$11`, `$12`, `$13`, PCB prefix
//!    `DMG-L*`) must NOT expose an active RTC or emit an RTC save footer:
//!    - On **MBC3 without RTC**, writes to `$6000–$7FFF` are no-ops, and
//!      `$4000–$5FFF` selects only SRAM banks (masked to 2 bits `0..3` on
//!      MBC3, 3 bits `0..7` on MBC30; SameBoy `Core/memory.c:419,447-452`).
//!      Whether physical non-RTC MBC3 chips map `$08–$0C` to open bus or wrap
//!      to SRAM bank `0..3` is tracked in U-2053.
//!    - On **MBC3 with RTC** (`$0F`, `$10`, PCB prefix `DMG-K*`/`DMG-M*`),
//!      `$4000–$5FFF` values `$00–$03` (MBC3) or `$00–$07` (MBC30) map SRAM,
//!      `$08–$0C` map the five RTC registers, and invalid selections (`$04–$07`
//!      on MBC3 with RTC; `$0D–$0F` on all RTC variants) return open bus /
//!      `$FF` and ignore writes \[1] (`Core/memory.c:429-430,448-450`).
//!    - Both SRAM and RTC reads/writes at `$A000–$BFFF` are gated by `RAMG`
//!      (`(val & $0F) == $0A`); disabling `RAMG` makes RTC reads return open
//!      bus and ignores RTC writes (consensus \[1]\[2]\[4]\[5]\[6]).
//!
//! 2. **Latching sequence (`$00 -> $01`).**
//!    Writing `$00` followed by `$01` to `$6000–$7FFF` snapshots the live RTC
//!    registers (`S`, `M`, `H`, `DL`, `DH`) into the latched read shadow
//!    registers (consensus \[2]\[4]\[5]\[6]). The latched copy stays frozen
//!    until the next `$00 -> $01` transition, allowing multi-byte atomic reads
//!    while the live clock continues ticking.
//!    - *Divergence:* SameBoy (`Core/memory.c:854-857`) copies `rtc_real` to
//!      `rtc_latched` unconditionally on *any* write to `$6000–$7FFF` \[1].
//!      TopEmu enforces the hardware `$00 -> $01` edge (last written latch
//!      byte `== $00` and new byte `== $01`, storing `last_latch = value`)
//!      so games and tests checking latch gating work accurately; whether
//!      intermediate values other than `$00`/`$01` disarm the latch on MBC3A
//!      vs MBC3B is tracked in U-2053.
//!
//! 3. **Live vs latched registers and unused read bits.**
//!    - Reads from `$A000–$BFFF` when `$08–$0C` is selected always return the
//!      **latched** register masked to its hardware bit width (`S & $3F`,
//!      `M & $3F`, `H & $1F`, `DL & $FF`, `DH & $C1`); unimplemented bits
//!      always read `0` (hw-claimed by `rtc3test` Range/Valid bits \[7],
//!      consensus \[1]\[6]).
//!    - Writes to `$A000–$BFFF` when `$08–$0C` is selected write directly to
//!      the **live** register (masked to its hardware bit width) and do **not**
//!      overwrite the latched copy until the next latch (consensus \[1]\[6]).
//!      *Divergence:* mGBA (`src/gb/mbc/mbc.c:171-208`) stores only a single
//!      `rtcRegs` array, conflating live and latched state \[5].
//!
//! 4. **Sub-second fractional phase (32,768 Hz divider).**
//!    The RTC maintains a sub-second phase counter (`0..32767` at 32.768 kHz,
//!    or equivalently `0..16_777_215` in the 2^24 Hz core time base, advancing
//!    by 16,777,216 ticks per second independent of CGB double speed):
//!    - **Writing `RTC S` (`$08`) resets the sub-second phase to `0`** so the
//!      next 1-second tick occurs exactly 1,000 ms later (hw-claimed by
//!      `rtc3test` `RTCS/500` and `RTCS/900` \[7]; SameBoy `Core/memory.c:1278-1280`
//!      \[1]).
//!    - **Writing `RTC M`, `H`, `DL`, or `DH` preserves the sub-second phase**
//!      unchanged (hw-claimed by `rtc3test` `RTCM/50`, `RTCM/600`, `RTCH/200`,
//!      `RTCDL/800`, `RTCDH/300` \[7]; SameBoy \[1]).
//!    - **Setting `HALT` (`DH` bit 6 = 1) freezes the sub-second phase**
//!      without clearing it; clearing `HALT` resumes counting from the exact
//!      remaining sub-second fraction (hw-claimed by `rtc3test` `RTC off/400`
//!      \[7]; SameBoy `Core/timing.c:493-496` \[1]).
//!
//! 5. **Writes while running and 4 µs access delay.**
//!    Although Pan Docs advises halting the RTC before writing, hardware
//!    accepts writes to live registers while `HALT == 0` (`rtc3test` Register
//!    writes \[7]). A concurrent second tick during an unhalted write sequence
//!    may naturally advance `S` by +1. Real MBC3 silicon also recommends 4 µs
//!    (4 normal-speed M-cycles) between consecutive RTC register accesses due
//!    to the 32.768 kHz clock domain crossing; TopEmu applies writes
//!    immediately in the core clock domain and tracks physical sub-4 µs
//!    back-to-back failure behavior in U-2054.
//!
//! 6. **Rollovers, day carry, 512-day wrap and invalid register values.**
//!    Each 1-second tick when `HALT == 0` advances the live counters with exact
//!    binary counter width semantics (hw-claimed by `rtc3test` Basic & Range
//!    tests \[7]):
//!    - **`S` (6-bit, `0..63`):** `S = (S + 1) & 0x3F`. If `S` transitioned
//!      from `59 -> 60`, set `S = 0` and carry into `M`. Values `60..62`
//!      increment normally (`60 -> 61 -> 62 -> 63`), and **`63 -> 0` wraps
//!      without carrying into `M`!**
//!    - **`M` (6-bit, `0..63`):** On carry from `S`, `M = (M + 1) & 0x3F`. If
//!      `M` transitioned from `59 -> 60`, set `M = 0` and carry into `H`.
//!      Values `60..62` increment normally, and **`63 -> 0` wraps without
//!      carrying into `H`!**
//!    - **`H` (5-bit, `0..31`):** On carry from `M`, `H = (H + 1) & 0x1F`. If
//!      `H` transitioned from `23 -> 24`, set `H = 0` and carry into `D`.
//!      Values `24..30` increment normally, and **`31 -> 0` wraps without
//!      carrying into `D`!**
//!    - **`D` (9-bit, `0..511` = `((DH & 1) << 8) | DL`):** On carry from `H`,
//!      `D` increments: `255 -> 256` sets `DH.0`; `511 -> 0` wraps `D` to `0`
//!      and sets **`DH.7` (Day Counter Carry)**. `DH.7` is **sticky**: once
//!      set, further ticks and wraps leave it `1` until software explicitly
//!      writes `DH` with bit 7 cleared (consensus \[1]\[2]\[6]\[7]).
//!    - *Divergence:* SameBoy (`Core/timing.c:454-475`) increments unmasked
//!      `uint8_t` fields and compares `!= 60` / `!= 24`, so out-of-range
//!      `S = 63` becomes `64` (masked to `0` only on read) rather than
//!      wrapping at 6-bit width \[1]; Gambatte and mGBA compute registers from
//!      Unix timestamps and cannot hold out-of-range values `60..63` or
//!      `24..31` \[4]\[5]. TopEmu implements exact 6/6/5/9-bit hardware wrap
//!      matching `rtc3test` \[7].
//!
//! 7. **MBC30 (4 MiB ROM / 64 KiB RAM).**
//!    MBC30 widens `ROMB` from 7 bits (`$01–$7F`) to 8 bits (`$01–$FF`, still
//!    translating `$00 -> $01`, up to 256 × 16 KiB = 4 MiB) and widens SRAM
//!    selection from 2 bits (`$00–$03`, 32 KiB) to 3 bits (`$00–$07`, 64 KiB)
//!    (consensus \[1]\[2]\[3]\[6]). Notably, Japanese *Pokémon Crystal*
//!    (`DMG-MHEU-01`) pairs a 2 MiB ROM with a 1 Mbit SRAM chip whose top
//!    address pin is unused (64 KiB accessible, `$0149 = $05`), whereas
//!    `mbc3-tester` uses a 4 MiB ROM with 0 RAM; therefore MBC30 must activate
//!    when **either** `rom_size > 2 MiB` **or** `ram_size > 32 KiB` \[1]\[6].
//!
//! 8. **Save format boundary.**
//!    The 44-byte and 48-byte RTC footers are strictly MBC3/MBC30
//!    interoperability formats owned by `top_cart::gb`. Inside `top-core`,
//!    offline time advancement is invoked deterministically via an explicit
//!    elapsed-seconds delta supplied by the host at load time.
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads.
//! - `U-2053` — MBC3 latch disarming on non-`$00`/`$01` writes and non-RTC `$08–$0C` decode.
//! - `U-2054` — MBC3 RTC 4 µs inter-access timing window and silicon-revision rollover details.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:87-96,248-253`, `Core/memory.c:419-453,842-858,1271-1299`,
//!    `Core/timing.c:415-505`.
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC3.md:1-103`.
//! 3. Joonas Javanainen (Gekkio), [gb-ctr at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/mbc3.typ:1-5`, `chapter/cartridges/mbc30.typ:1-9`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:477-532`, `libgambatte/src/mem/rtc.cpp:1-170`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc/mbc.c:14-56,168-208`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc3.cpp:1-224`, `mia/medium/game-boy.cpp:277`.
//! 7. `aaaaaa123456789`, `rtc3test` (`80ae792bf1`, bundled in `c-sp/gameboy-test-roms v7.0`),
//!    `rtc3test/tests.md:1-99`, `corpus/testroms/gb.sha1` (`b2a27743...`).
//! 8. Eric Kirschenmann / HyperHacker, `MBC3-Tester-gb` (`40065adab0`, bundled in `v7.0`),
//!    `corpus/testroms/gb.sha1` (`81e90191...`).
