---
system: snes
component: "SPC7110 DCU edges"
question: "How does SPC7110 handle mode `3`, `$4807 = 0` with stride enabled, `$4808`/`$58:xxxx`, and `$4800`/`$50` reads while `$480C.7 = 0`?"
impact: low
impact_note: synthetic directory tables and diagnostic probes
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3039 — SPC7110 DCU invalid mode 3, stride zero, `$4808`, and inactive `$4800` reads

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

On physical SPC7110 silicon, what happens when a directory entry specifies compression mode `3`, when `$480B.0 = 1` and `$4807 = 0`, what hardware function (if any) does `$4808` (mirrored across bank `$58`) perform, and what do reads of `$4800`/`$50:xxxx` return while `$480C.7 == 0`?

## Why it matters

Malformed or synthetic directory tables and diagnostic tests probing every DCU register can hit these edge states; emulators must not crash or hang on `$4807 = 0` or mode `3`.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SPC7110/Spc7110.cpp:99-115,400-445`, pin `20ba206`), ares (`ares/sfc/coprocessor/spc7110/spc7110.cpp:105-120`, `dcu.cpp:16-57`, pin `f14ca40`), and bsnes v115 (`bsnes/sfc/coprocessor/spc7110/`, pin `8e80d2f`) treat mode `3` as a no-op on `$4806` write (leaving `$480C.7` unchanged/clear), return `$00` from `$4800` when `$480C.7 == 0` while still decrementing `$4809–$480A`, return `$00` and ignore writes on `$4808`/`$58:xxxx`, and perform zero row advances per tile row when `$480B.0 == 1 && $4807 == 0` (`consensus`).
- Fullsnes (`fullsnes.txt:10895`) notes `$4808` as an unknown R/W option and reports no confirmed function for bank `$58`.

## How it could be settled

Test a custom Data ROM or bus-interposed directory table on an SPC7110 board with mode `3`, `$480B = $01` with `$4807 = $00`, writes/reads to `$4808` and `$58:0000`, and reads of `$4800` immediately after reset.

## Current implementation choice

Follow the Mesen2/ares/bsnes consensus: treat mode `3` as a no-op leaving `$480C.7 = 0`, return `$00` on `$4800`/`$50:xxxx` while `$480C.7 == 0` (still decrementing `$4809–$480A`), execute `seek = $4807` decodes per row when `$480B.0 == 1` (zero advances when `$4807 == 0`), and return `$00` / ignore writes on `$4808`/`$58:xxxx`.
