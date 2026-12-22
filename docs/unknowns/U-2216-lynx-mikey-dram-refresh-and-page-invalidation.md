---
system: lynx
component: "Mikey DRAM refresh"
question: "What are the exact standalone DRAM refresh cadence, stall duration (4 vs 5 ticks), visible-line DMA coalescing, and CPU page-mode row invalidation rules?"
impact: medium
impact_note: "Tight timing loops and VBlank throughput (`page-mode.lnx`)"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2216 — DRAM refresh cadence, duration, DMA coalescing, and CPU page-mode invalidation

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What is the exact period, duration, and arbitration condition of Mikey's standalone DRAM refresh cycle during VBlank and when display DMA is disabled, how does refresh coalesce with active visible-line LCD DMA bursts, and how does an intervening refresh or LCD DMA burst invalidate the CPU's open DRAM page-mode row?

## Why it matters

Tight CPU timing loops (`page-mode.lnx`, `timers2.lnx`), Suzy sprite throughput under active display (`sprites4.lnx` Test 8), and long VBlank routines are affected by refresh cycle stealing and lost page-mode discounts.

## What the references say

Gearlynx (`29d44b80`: `src/mikey.h:283–284`, `src/mikey.cpp:835`, `src/mikey_inline.h:2041–2053`) resets `refresh_cycle_counter` at each Timer 0 HBlank, fires every `256` ticks (`16 µs`), and injects `4` bus ticks only when `DISPCTL.0 == 0` or during VBlank (assuming visible-line LCD DMA bursts coalesce refresh); Gearlynx does not clear `M6502::m_stream_open` when refresh or LCD DMA occurs (`lynx-page-mode.md:45–47,165` notes that physically the open DRAM row is lost and the next CPU fetch takes 5 ticks). Holani (`7871f5cc`: `src/consts.rs:44–45`, `src/mikey/mod.rs:235–240,295–298`) runs a `256`-tick refresh timer when video DMA is inactive, waits for `M6502_SYNC` to be asserted before requesting the bus, and stalls for `5` ticks. Felix (`f5a9cda3`: `libFelix/Core.cpp:207–210`) does not model standalone DRAM refresh stalls outside LCD DMA bursts. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp`) omits DRAM refresh completely.

## How it could be settled

A 100 MHz logic-analyzer capture of `RAS`, `CAS`, and CPU fetches during both VBlank (`DISPCTL.0 = 1`) and display-disabled (`DISPCTL.0 = 0`) intervals on Lynx I and Lynx II, measuring exact refresh spacing, pulse width in 16 MHz ticks, and post-refresh CPU fetch duration.

## Current implementation choice

Gearlynx's model: `256`-tick refresh period reset at Timer 0 borrow, injecting `4` bus ticks during VBlank or when `DISPCTL.0 == 0` and coalescing refresh into LCD DMA on visible lines, without dynamically clearing CPU `stream_open` (recorded here so the ADR can decide whether to align page-row invalidation once captured).
