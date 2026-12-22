---
system: snes
component: "SPC7110 Data ROM / banking"
question: "What do disabled-SRAM reads (`$4830.7 = 0`) return, how do `$10–$3F/$90–$BF:$8000–$FFFF` and `$4834` out-of-range reads decode, and does `$4810` require an activation write?"
impact: medium
impact_note: "Far East of Eden Zero self-test and Data ROM verification depend on banking and SRAM gating"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3038 — SPC7110 direct Data ROM activation, SRAM enable gate, upper-half bank mirrors, and `$4834` decode

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

What does reading `$00–$3F/$80–$BF:$6000–$7FFF` return on real SPC7110 silicon when `$4830.7 == 0` (`$00` vs open bus), how do `$10–$3F/$90–$BF:$8000–$FFFF` map across retail boards, does `$4810` require an activation write sequence, and how does `$4834` mask or mirror out-of-range Data ROM addresses?

## Why it matters

*Far East of Eden Zero*'s startup self-test and Data ROM verification routines check banking, out-of-bounds Data ROM reads, and SRAM visibility, and Mesen2 diverges materially from ares/bsnes/MAME on several of these points.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SPC7110/Spc7110.cpp:34-48,260,362-395`, pin `20ba206`) stores `$4830 & $87` without gating SRAM reads/writes, maps `$00–$3F/$80–$BF:$8000–$FFFF` to Program ROM rather than Data ROM banks `$4831–$4833`, clips Data ROM reads at `min(1 MiB << ($4834 & 3), real_size)` returning `$00` beyond that bound, and implements the simple prefetch-buffer model for `$4810–$481A`.
- ares (`ares/sfc/coprocessor/spc7110/spc7110.cpp:240-295`, `data.cpp:1-58`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/spc7110/`, pin `8e80d2f`) gate SRAM on `$4830.7 == 1` (returning `$00` when disabled), map `$10–$3F/$90–$BF:$8000–$FFFF` to the upper 32 KiB halves of Data ROM banks `$4831–$4833` (or upper PROM when `$4834.2 == 1`), mask Data ROM addresses by `(1 MiB << ($4834 & 3)) - 1` while returning `$00` when `($4834 & 3) != 3 && (addr & $400000) != 0` and mirroring to physical Data ROM size, and agree with Mesen2 on `$4810–$481A`.
- MAME 0.289 (`src/devices/bus/snes/spc7110.cpp:1118-1370`, tag `mame0289`) and older Fullsnes notes (`fullsnes.txt:10924-10970`) gate `$4810`/`$481A` on writes to `$4811–$4813`, require both `$4814` and `$4815` writes for auto-add, use 8-bit sign-extension for `$4818[6:5] == 01`, and return Data ROM bytes on `$481A`.

## How it could be settled

Run a memory-map and Data ROM port probe on `SHVC-LDH3C-01` and `SHVC-BDH3B-01` boards testing SRAM reads with `$4830.7 = 0` after priming open bus, reading `$10:8000` with varying `$4831`, reading beyond physical Data ROM with every `$4834[2:0]` value, and testing `$4810`/`$481A` immediately after power-on before writing `$4811–$4813`.

## Current implementation choice

Adopt the Mesen2/ares/bsnes consensus prefetch-buffer model for `$4810–$481A` (`consensus`), gate SRAM reads/writes on `$4830.7 == 1` returning `$00` when disabled (`consensus` ares/bsnes/Fullsnes hardware `/CE` gate), expose Data ROM upper halves in `$10–$3F/$90–$BF:$8000–$FFFF` per hardware MCU decode (`ares`/`bsnes`), and return `$00` for Data ROM reads beyond `min(1 MiB << ($4834 & 3), real_size)` (`single-source (Mesen2)`).
