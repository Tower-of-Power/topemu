---
system: snes
component: "BS-X Type 1 flash command decode and timing"
question: "Which byte addresses accept commands, how do sector erase and vendor or chip ID work outside the basic case, and what status and data are visible until each operation completes?"
impact: high
impact_note: "Stock pack writers and applications that poll status need the correct address, transfer mode and timing."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3047 — BS-X Type 1 flash command decode and timing

- System — snes
- Impact — high
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

Which byte addresses accept commands, how do sector erase and vendor or chip ID work outside the basic case, and what status and data are visible until each operation completes?

## Why it matters

Stock pack writers and applications that poll status need the correct address, transfer mode and timing.

## What the references say

Mesen2 [2] recognizes commands at pack offset zero, erases immediately and returns one-shot compatible status. ares and bsnes [3][4] implement addressed block erase, chip ID mode and timed busy behavior. MAME [5] has partial memory-pack support. Exact hardware timing and nontrivial interleavings remain unknown.

## How it could be settled

Use a sacrificial Type 1 test pack with synthetic contents. Capture status readback and completion edges while varying addresses, sequence interruption and command type.

## Current implementation choice

Stage 2 uses the reference-compatible subset in note 5. Treat other command sequences and timing as unverified.
