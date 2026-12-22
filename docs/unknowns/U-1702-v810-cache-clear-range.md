---
system: pcfx
component: "ICC bounds and cache contents"
question: "Does CEN wrap for all values, how are large CEC values reduced, and which invalidated tag/data bits are preserved for ICD?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1702 — ICC bounds and cache contents

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Does CEN wrap for all values, how are large CEC values reduced, and which invalidated tag/data bits are preserved for ICD?

## Why it matters

Software can inspect partially cleared entries and observe stale code in neighboring entries.

## What the references say

NEC §2.2.7 truncates at 128 (official). Mednafen also truncates and zeroes storage (single-source). FE_game hwtest4 page 2 C5 observed entry 0 invalidated by CEN=126 and CEC=4 (hw-measured).

## How it could be settled

Seed every cache slot and dump after clearing with starts 125–129 and counts 0, 1, 4, 128 and 129. Repeat on another retail unit.

## Current implementation choice

Use wrap for valid starts, cap count at 128, ignore starts outside 0–127, and zero invalidated storage, as specified in §5.
