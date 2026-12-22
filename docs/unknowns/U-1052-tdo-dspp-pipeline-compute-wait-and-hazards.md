---
system: tdo
component: "DSPP pipeline timing"
question: "Do Green/Anvil DSPP cores keep the exact `WO 94/16383` Red 3-FSM `COMPUTE_WAIT` (1/2/3 ticks), indirection, and `MOVE`/write-back stalls?"
impact: high
impact_note: "audio frame headroom (`DSPPCNT`) and overrun boundaries"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1052 — DSPP pipeline COMPUTE_WAIT stalls, MOVE/write-back hazards, and Green/Anvil silicon fixes

- System — `tdo`
- Impact — high
- Source keys and contract — DSPP specification (`crates/top-dspp/src/lib.rs` §2), S-CLIO-DSPP #442, M-3DO epic #422

## Question

Do retail Green, Preen, and Anvil DSPP cores retain the exact `WO 94/16383` Red-revision 3-FSM (`N_FETCHER`/`OPERAND_LOADER`/`CRUNCHER`) cycle counts (`COMPUTE_WAIT` 1/2/3 ticks, 1-tick indirection stalls, multi-register stalls, and `MOVE`/write-back delay), or were any `COMPUTE_WAIT` timings or pipeline hazards revised after Red silicon?

## Why it matters

Portfolio's Audio Folio instruments meter DSPP tick consumption via `DSPPCNT` (`0x0EF`) and schedule polyphony within the ~566–568 `X25M`-tick frame budget. Wrong per-instruction cycle costs cause premature overruns or mis-reported headroom.

## What the references say

Patent `WO 94/16383` (Appendices I–III pp. 49–71, `official`) publishes the Red-revision 3-FSM state machines with `COMPUTE_WAIT` of 1 tick (40 ns, pure transfer), 2 ticks (80 ns, multiply+transfer or non-transfer ALU), and 3 ticks (120 ns, multiply+non-transfer ALU), plus explicit Red-revision workarounds for "BLUE bug #1/#2/#3" (0-operand arithmetic after indirect/long arithmetic or PC modifier). Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_dsp.c:1007-1435`, `single-source (Opera)`) executes the entire DSPP program in zero cycles once per 44.1 kHz sample and subtracts a fixed 568 from `DSPPCNT`. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/dspp/dspp.cpp:544-860`, `single-source (MAME)`) charges 1 tick per fetched opcode/operand word with no `COMPUTE_WAIT` or `BUF1`/`BUF2` overlap.

## How it could be settled

Run a DSPP benchmark fixture on Green (FZ-1) and Anvil (FZ-10) consoles that loads `DSPPRLD = 0x4000`, executes isolated sequences of pure-transfer, ALU, multiply, multiply-accumulate, indirect, 2/3-register, `MOVE`-adjacent, and `BFM` instructions, and records `0x0EF` (`DSPPCNT`) deltas into EO quick-out latches `0x300..=0x30F`.

## Current implementation choice

Implement the Red-revision 3-FSM cycle model from `WO 94/16383` Appendices I–III (`1/2/3`-tick `COMPUTE_WAIT`, double-buffered operand overlap, indirection and multi-register stalls, `JUST_BRANCHED` delay slot) per M-3DO decision D1.
