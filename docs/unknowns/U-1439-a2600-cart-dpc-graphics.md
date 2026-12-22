---
system: a2600
component: cartridge
question: "Which read transforms and draw-line arithmetic are implemented on production DPC parts, and in what order do their latches update?"
impact: medium
impact_note: "A homebrew may access registers unused by Pitfall II."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1439 — DPC auxiliary graphics operations

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which read transforms and draw-line arithmetic are implemented on production DPC parts, and in what order do their latches update?

## Why it matters

A homebrew may access registers unused by Pitfall II.

## What the references say

Stella d3b63f6 leaves several read groups at zero (src/emucore/CartDPC.cxx:211–235). Gopher2600 ad4c8d5 and MAME c94e98d model display transforms (hardware/memory/cartridge/mapper_dpc.go:189–238 and src/devices/bus/vcs/dpc.cpp:116–174). Crane patent US4644495 describes the design. Confidence is medium for mappings of unused operations to shipped silicon.

## How it could be settled

Run a DPC-board fixture that varies all threshold, transform and draw-line inputs and logs the read values and subsequent counter states.

## Current implementation choice

Use Stella register semantics for the simple DPC profile.
