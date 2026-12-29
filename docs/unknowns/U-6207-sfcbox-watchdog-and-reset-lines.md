---
system: arcade
component: "Super Famicom Box watchdog and resets"
question: "What timeout and reset target does the HD64180 watchdog ($81.W.6) have, and how do front-panel RESET, keyswitch and GAME/TV relay behave?"
impact: medium
impact_note: "ATROM boot glitches depend on KROM issuing SNES /RESET; wrong watchdog timeout resets the supervisor during memory tests."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6207 — Super Famicom Box watchdog and resets

## Question

What is the exact timeout and action of the `HD64180` watchdog reloaded by
`$81.W.6`, what hardware circuits respond to the 6-position keyswitch
(`$80.R[5:0]`), front-panel `RESET` (`$80.R.7`) and `GAME/TV` (`$80.R.6`)
buttons (including the `OMRON G5V-2-5VDC` relay), and how do `ATROM` boot
glitches recover via `KROM`-issued SNES `/RESET`?

## Why it matters

`fullsnes.htm` documents that bugged `ATROM` routines overwrite lower WRAM,
enabled SRAM and I/O ports with runaway `BRK` execution during boot until
`KROM` asserts SNES `/RESET`. Stopping emulation or failing to reset cleanly
breaks boot.

## What the references say

- `single-source` (MAME `sfcbox.cpp:311–321`): maps keyswitch, `TV/GAME` and
  `RESET` as active-low buttons on `$80.R` with `TODO: verify these`; no
  watchdog timer or relay is modeled.
- `single-source` (`fullsnes.htm:24055–24070,24197–24206,24242,24363,24998,
  25069–25082`): describes `$81.W.6` watchdog reload during memory tests and
  waits, documents the 6 key positions (`9,0,1,2,3,4`), front-panel `RESET`
  soft-returning to boot menu, `OMRON G5V-2-5VDC` relay, and `ATROM` runaway
  `BRK` crashes recovered by `KROM` `/RESET`.

## How it could be settled

Measure the watchdog period on `MAIN 0871-100A` by withholding `$81.W.6`
toggles, capture the `GAME/TV` relay switching, and verify `ATROM` boot
recovery with unmodified `KROM` and `ATROM-4S-0`.

## Current implementation choice

No SFC Box driver yet. Keep `5A22` running through `BRK` storms without
halting the host, honor `$81.W.0` as the SNES `/RESET` line, and log
`$81.W.6` watchdog reload edges until the exact timeout is measured.
