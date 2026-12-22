---
system: a2600
component: cartridge
question: "Which real bus cycles arm WD, and at which boundary does what mapping take effect?"
impact: high
impact_note: "A wait boundary error can execute a byte from the wrong bank in Pink Panther."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1442 — Wickstead Design pending switch

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which real bus cycles arm WD, and at which boundary does what mapping take effect?

## Why it matters

A wait boundary error can execute a byte from the wrong bank in Pink Panther.

## What the references say

Stella d3b63f6 queues a read and applies after more than three cycles on its read path (src/emucore/CartWD.cxx:68–114 and CartWD.hxx:173–190). Gopher2600 ad4c8d5 snoops 003x in its passive access path and disagrees on layout 0 (hardware/memory/cartridge/mapper_wickstead_design.go:130–180,300–322). Hardware confidence is low.

## How it could be settled

Trace the original board or reconstruction with normal and dummy reads and writes at 003x and ROM data reads spaced one cycle apart.

## Current implementation choice

Use Stella timings and layout, with separate WDSW dump normalization.
