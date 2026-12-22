---
system: tdo
component: "CLIO timers"
question: "What does timer control bit 3 (`FLABLODE`) do, does cascade carry cross disabled slots or seed timer 0, and what are `SLACK`'s exact width (10 vs 11 bits) and power-on default?"
impact: medium
impact_note: kernel tick and microsecond timer accuracy
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1045 — CLIO timer FLABLODE flag, cascade carry, and SLACK width/default

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §2), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What does bit 3 (`FLABLODE`) of each 4-bit timer control nibble (`0x0200..=0x020C`) do on real silicon, does cascade carry propagate across a disabled intermediate timer or seed timer 0, and what are the exact writable width (10-bit vs 11-bit) and power-on default of `SLACK` (`0x0220`)?

## Why it matters

Portfolio's kernel tick and microsecond timers rely on cascaded CLIO timers (`Timer14` -> `Timer15`) and `SLACK = 336` (`0x150`). Any title or homebrew that sets `FLABLODE`, cascades across disabled slots, or writes `SLACK >= 0x400` will observe divergent timer periods.

## What the references say

The 1993 Opera Hardware Addresses spec (p. 27–28, `official`) names bit 3 `Flablode Enable` without defining its action, specifies 10 LSBs for `SLACK` (`0x3FF`) with "no change" on reset, and describes a 4-tick-per-slot scan across 16 timers (`Opera Hardware Specification` §3.12 p. 72). Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:55,790,1032-1064,1084`, `opera_clock.c:10-31,329-348`, `single-source (Opera)`) ignores `FLABLODE`, masks `SLACK` to `0x3FF`, initializes `SLACK = 64`, steps one slot per 4 `X25M` ticks, and clears `TIMER_CARRY` at timer 0 and on any disabled timer. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:146,544,866-912`, `single-source (MAME)`) ignores `FLABLODE`, masks `SLACK` to `0x7FF`, initializes `SLACK = 336`, batches all 16 timers every `64 + SLACK` ticks, seeds `carry_val = 1` before timer 0, and preserves carry across disabled timers.

## How it could be settled

Run a self-measuring 3DO test binary on Green and Anvil hardware that: (1) writes `0xFFFF_FFFF` to `0x0220` and reads back the active bit mask; (2) reads `0x0220` immediately after cold `PON` before Portfolio configures it; (3) toggles `FLABLODE` with every combination of `DECREMENT`/`RELOAD`/`CASCADE` and logs timer values and interrupts; (4) enables `CASCADE` on timer 0 and on timer `N+2` with timer `N+1` disabled while timer `N` underflows.

## Current implementation choice

Follow the official 10-bit `SLACK` mask (`0x3FF`) and 4-tick-per-slot scan with Opera's clear-on-0 and clear-on-disabled cascade carry semantics, treating `FLABLODE` as latched with no observable side effect until hardware measurement settles it.
