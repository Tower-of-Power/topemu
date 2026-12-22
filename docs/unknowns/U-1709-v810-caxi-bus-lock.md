---
system: pcfx
component: "CAXI bus lock and mixed widths"
question: "When can another bus master observe or acquire the bus around a CAXI, and how are clocks allocated when read and write widths differ?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1709 — CAXI bus lock and mixed widths

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

When can another bus master observe or acquire the bus around a CAXI, and how are clocks allocated when read and write widths differ?

## Why it matters

A compare failure still writes, and the board can observe the access and hold ordering.

## What the references say

NEC Hardware §3.3 and Architecture §5.3 specify a lock with a write even on failure (official). Mednafen uses callbacks after 26 clocks without a lock signal (single-source). FE_game hwtest4 page 3 timing isolates a shorter main-RAM path only approximately (hw-measured loop).

## How it could be settled

Trace read, write, BLOCK and hold grant during success/failure on a physical V810 board. Repeat on RAM and a split bus.

## Current implementation choice

Keep read and write interlocked and always issue the write. Use §4's reference 26-clock core cost plus board waits.
