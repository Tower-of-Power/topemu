<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1050 — CLIO watchdog RC timing, SOFTRES register retention, ADBIO readback, and Anvil extensions

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §5, register map), S-CLIO-DSPP #442, M-3DO epic #422

## Question

Which CLIO registers survive `SOFTRES` / `DIPIR` reset versus hard `PON`/`ROD` reset, what are the board-specific watchdog RC timeout constants and `ADBIO` pad readback behaviours when direction bits are 0 vs 1, and what do Anvil's `0x0010..=0x0024` extensions (`ClioDigVidEnc`, `ClioSbusState`, `0xF400_0000` to `AUDIN`, `0xE001_1F1F` to `AUDOUT`) control?

## Why it matters

Boot ROMs inspect `CSTATBITS` and `DIPIR1`/`DIPIR2` across soft/DIPIR resets, probe `ADBIO` for NTSC/PAL and ROM2 switching, and Anvil-era FZ-10/GoldStar/Sanyo ROMs execute distinct init sequences when `CLIOREV == 0x0400_0000`.

## What the references say

The 1993 Opera Hardware Specification (§6.1, §6.3 pp. 110–115, `official`) details the vertical-clocked watchdog counter (0..10, capacitor check at 8, ROD at 10, 0.25–3 s normal or 25–200 ms forced via `ADBIO` bit 3) and leaves `SOFTRES` / `DIP` watchdog interaction and per-register retention partially marked `[TODO]`. `Opera Hardware Addresses` (pp. 23, 26, `official`) specifies `CSTATBITS` W0C bits and `ADBIO` live-pad reads with 22 kOhm pulldowns. 3dodev.com `memory_mappings` notes FZ-10 ROM writes `0x2000` to `0x0010`, `0xF400_0000` twice to `0x0020`, and `0x6001_1F1F` then `0xE001_1F1F` to `0x0024` when `CLIOREV == 0x0400_0000`. Neither Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:680-733`) nor MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:259-325,442-462`) implements the watchdog RC state machine or Anvil's `0x0010..0x0017` registers.

## How it could be settled

Run a reset-sentinel probe across `PON`, `SOFTRES`, `SOFTRES|CLRDIP`, and forced `ROD` on Green (FZ-1) and Anvil (FZ-10) consoles, dumping CLIO registers immediately after ROM handoff; measure `WDOG` pin charge time to `ROD` with and without `ADBIO` bit 3 asserted; test Anvil `0x0010..0x0024` write/readback behaviour.

## Current implementation choice

Target Green CLIO (`0x0202_0000`) as the default retail baseline: preserve timers, interrupt enables, `ADBIO`, and shifted `DIPIR` latches across `SOFTRES` (clearing `DSPPGW` and shifting `DIPIR` on `CLRDIP`), model the vertical-clocked 0..10 watchdog state machine with a nominal capacitor time constant, and accept Anvil register writes without faulting.
