---
system: snes
component: "Satellaview alternate pack types and wiring"
question: "Which alternate flash or RAM pack profiles existed, which are retail, and how do bus width and identification distinguish them from Type 1 flash and fixed ROM?"
impact: medium
impact_note: "A misclassified read-only or volatile expansion changes identification and persistence behavior and can prevent a compatible slotted game recognizing it."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3052 — Satellaview alternate pack types and wiring

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

Which alternate flash or RAM pack profiles existed, which are retail, and how do bus width and identification distinguish them from Type 1 flash and fixed ROM?

## Why it matters

A misclassified read-only or volatile expansion changes identification and persistence behavior and can prevent a compatible slotted game recognizing it.

## What the references say

Mesen2 [2] exposes a Type 1 flash comparison. ares [3] distinguishes read-only and rewritable media. MAME [5] distinguishes reported model families, and hardware accounts [6][7][13] discuss alternate types, mask-ROM wiring and different bus widths. A verified RAM-pack profile and comprehensive alternate-type matrix are missing.

## How it could be settled

Record PCB and package markings and measure pin behavior for provenance-verified specimens. Compare identity and write responses on the correct host cartridge.

## Current implementation choice

Resolve explicit Type 1 flash, mask-ROM and empty roles per note 1. Treat other technologies as unverified profiles.
