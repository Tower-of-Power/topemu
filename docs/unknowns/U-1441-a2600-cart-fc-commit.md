---
system: a2600
component: cartridge
question: "Does $1FFC commit on both CPU directions on the underlying FC hardware image, and how should invalid high-bank data decode?"
impact: high
impact_note: "Amiga prototypes and menu code can use different instruction forms at the vector hotspot."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1441 — FC target bank commit

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Does $1FFC commit on both CPU directions on the underlying FC hardware image, and how should invalid high-bank data decode?

## Why it matters

Amiga prototypes and menu code can use different instruction forms at the vector hotspot.

## What the references say

Stella d3b63f6 scans for an example write sequence yet the actual write handler masks A12 before calling a selector that requires A12 (src/emucore/CartDetector.cxx:613–622, CartFC.cxx:37–77). No matching physical trace was available. High confidence for the pinned implementation, low for hardware.

## How it could be settled

Trace both directions with selected bank values 0–7, then test the out-of-range W $1FF9 fallback with an Amiga board or donor design documentation.

## Current implementation choice

Use the pinned Stella read commit and documented staging behavior.
