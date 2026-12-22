---
system: snes
component: "Super FX `RPIX`, `SBK` and `RAMBR`"
question: "Does `RPIX` set `SFR.S` from bit 7 or clear it, which opcodes latch `RAMADDR` for `SBK` (and with live or latched `RAMBR`), and does `RAMBR` affect `SCBR`?"
impact: low
impact_note: "8bpp `RPIX`, `SBK` after `STW`, and 128 KiB bitmap layouts."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3023 — Super FX RPIX sign flag, SBK latch scope and RAMBR with SCBR

- System — `snes`
- Impact — low
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

Does `RPIX` set `SFR.S` from bit 7 of the 8-bit pixel index or always clear `SFR.S`, which RAM opcodes update the `RAMADDR` latch used by `SBK` (and does `SBK` use live `RAMBR` or a latched bank), and does `RAMBR` affect `SCBR` bitmap addressing?

## Why it matters

Edge-case 8bpp pixel readbacks (`index >= $80`), stack-push patterns interleaved between `LM` and `SBK`, and 128 KiB Game Pak RAM framebuffers depend on these three details.

## What the references say

Mesen2 (`Gsu.Instructions.cpp:581,148,158,456,464,477,486,623`), ares (`instructions.cpp:133,82,119,312,317,410,416`, `core.cpp:62,88`), bsnes v115 and MAME 0.289 (`superfx.cpp:1022`) all test `RPIX` sign against bit 15 (`& 0x8000`, so `S` is always `0`), latch `RAMADDR` on `LDW`/`LDB`/`STW`/`STB`/`LM`/`LMS`/`SM`/`SMS` using live `RAMBR` for `SBK`, and compute `PLOT`/`RPIX` addresses strictly in bank `$70 + (SCBR << 10)` ignoring `RAMBR` (consensus across all four emulators). Fullsnes notes that `RPIX` sign bit behavior is uncertain, questions whether `STW` updates `RAMADDR` or if `SBK` saves the bank bit, and notes Nintendo Book II p. 258 claimed `RAMBR` affects screen base.

## How it could be settled

Run a GSU test ROM on real hardware that executes `RPIX` on pixel `$80` in 8bpp mode and reads `SFR`, executes `LM` -> `STW` -> `SBK` (and `RAMB` before `SBK`), and executes `PLOT`/`RPIX` with `RAMBR = 1` on a 128 KiB RAM test board.

## Current implementation choice

Follow four-emulator consensus: `RPIX` clears `SFR.S` (bit-15 test on zero-extended byte), all eight load/store opcodes update `RAMADDR`, `SBK` uses live `RAMBR`, and `SCBR` ignores `RAMBR` (`crates/top-core/src/snes/chips/superfx.rs`, §3 and §6).
