---
system: lynx
component: "Mikey bus arbitration"
question: "Which live CPU or Suzy phase can a display DMA or refresh request interrupt, and what are the exact grant delay, refresh cost and row-reopen phase?"
impact: high
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2208 — DMA and refresh grant phase

- System — `lynx`
- Impact — high
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

Which live CPU or Suzy phase can a display DMA or refresh request interrupt, and what are the exact grant delay, refresh cost and row-reopen phase?

## Why it matters

The placement of a burst changes timer-to-CPU latency, which RAM bytes a display fetch sees, and the first CPU access after the interruption.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` schedules 28 ticks per LCD burst and budgets four refresh ticks per 256 clocks outside active DMA, with the refresh counter reset at horizontal blank (`src/lcd_screen.h:99–101`, `src/lcd_screen_inline.h:147–177`, `src/mikey.cpp:831–838`, `src/mikey.h:285–286`, `src/mikey_inline.h:2033–2045`). It advances the CPU in instruction batches (`src/gearlynx_core_inline.h:31–53`). Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` schedules a 28-tick combined transfer but five standalone refresh ticks (`src/consts.rs:40–46`, `src/mikey/mod.rs:268–339`). [Handy Hardware Specification §4](https://www.monlynx.de/lynx/lynx4.html) describes CPU suspension and Suzy grant limits. The published Lynx II display and page-mode captures constrain burst timing and the reload of RAS/CAS.

## How it could be settled

Capture RAS, CAS, the CPU effect edge, and Suzy request/grant with phase sweeps for a CPU read and write, a fast operand fetch, and Suzy on an active line and in blanking. Compare the first CPU access after the burst.

## Current implementation choice

Use the Gearlynx stall budgets and coalescing schedule. Finish an already-granted transfer and choose display DMA before standalone refresh, with CPU or sleeping Suzy resuming after the bus is available. Invalidate the DRAM row on either competing access. Exact mid-grant preemption would need a new interface agreement.
