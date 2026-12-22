---
system: neogeo
component: "Coin pulse width, counters and lockouts"
question: "How long must a coin input stay active for each BIOS to count it, what state do the coin lockouts and counters take at power-on and reset, and which coin inputs..."
impact: low
impact_note: coin acceptance timing and cabinet outputs
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2451 — Coin pulse width, counters and lockouts

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirks 4–6, issue #845, M-NG plan

## Question

How long must a coin input stay active for each BIOS to count it, what state do the coin lockouts and counters take at power-on and reset, and which coin inputs does each lockout block on four-coin boards?

## Why it matters

The frontend generates coin pulses; too short a pulse loses credits and a wrong lockout state refuses coins after reset.

## What the references say

- MAME engages both lockouts on every reset and drives counters and lockouts from address bits only (`mame@7713cf71:src/mame/snk/neogeo.cpp:963-969,1673-1680`).
- Geolith ignores the counter and lockout writes; its register names match MAME's assignment (`Geolith@b165a0df:src/geo_m68k.c:1032-1043`). FBNeo ignores them too and its comments swap counters and lockouts (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2174-2213`).
- No reference states a pulse width. The wiki's backup RAM map keeps the previous and current coin byte for edge detection (single-source).

## How it could be settled

Trace the BIOS coin routine (oracle) to find its sampling instant and debounce; on hardware, measure the counter and lockout lines after power-on and after a watchdog reset.

## Current implementation choice

Coins are levels in the core; the frontend coin action holds the line active for two fields. Lockouts engaged at reset (MAME); counters off. Lockout state is an output only.

Implemented (I-NG-MVS1, #881): counter coils count off-to-on pulses (a wrapping `u32` per counter), lockouts engage at power-on and at every reset on boards that fit them (`Fit`), an unfitted board ignores lockout writes, and the outputs are decoded from odd-byte writes at `380061..380067` and `3800E1..3800E7` only. Coins 3 and 4 read 1 on a board that does not wire them.
