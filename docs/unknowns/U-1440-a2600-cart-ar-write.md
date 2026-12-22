---
system: a2600
component: cartridge
question: "What drives the latch and delayed write, which window supplies the control read, and when does the tape comparator drive data?"
impact: high
impact_note: "An off-by-one write loses loaded data even when the real BIOS decodes a valid tape."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1440 — Supercharger address transitions and tape gating

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

How do D7–D5 alter the calibrated write pulse and how do repeated addresses affect the delay? Does a CPU write to `$1000–10FF` latch the hold byte? Does a `$1FF8` read return the old or the newly selected window? What does `$1FF9` return when upper RAM is selected or the BIOS is powerless?

## Why it matters

An off-by-one write loses loaded data even when the real BIOS decodes a valid tape.

## What the references say

MAME c94e98d latches the delay field but uses five address transitions. It latches the hold byte through its lower-window read handler and switches at `$1FF8` after sourcing the old window. The upper-window handler returns `$FF` with the BIOS selected and powered off. A separate tape handler intercepts `$1FF9` regardless of mapping or power (`src/devices/bus/vcs/scharger.cpp:95–218`).

Stella d3b63f6 runs the hold latch on reads and writes and switches before sourcing a `$1FF8` read (`src/emucore/CartAR.cxx:143–218,281–305`). At the pinned Gopher2600 revision ad4c8d5, both its CPU read and write paths can reach the same latch (`hardware/memory/cartridge/cartridge.go:174–181`, `hardware/memory/cartridge/supercharger/supercharger.go:223–230,259–276`).

The Cuttle Cart manual pp. 16, 19 and 21 describes the real BIOS's write-pulse calibration and the BIOS-mapped audio gate. Confidence is high for the emulator behavior and medium for the board timing and gating.

## How it could be settled

Capture RAM write enable, ROM select, comparator output and returned bus data. Vary D7–D5, repeat addresses and issue both reads and writes in the latch range. Put distinguishable bytes at `$1FF8` in the old and new windows. Read `$1FF9` with upper RAM selected and with the BIOS selected in each power state.

## Current implementation choice

Use the MAME five-transition baseline, the read-only hold latch and the old-window control read. Following the documented comparator gate, `$1FF9` returns the tape bit only when the BIOS is selected and powered. The other cases use the upper-window fallback, which is RAM data with upper RAM selected and `$FF` with the BIOS selected and powered off.
