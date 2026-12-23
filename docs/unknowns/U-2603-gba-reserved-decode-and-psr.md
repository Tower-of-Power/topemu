---
system: gba
component: "ISA edges"
question: "Which reserved encodings alias valid instructions on AGB, and which invalid modes, PC operands and MSR-to-T cases retain their reference behaviour?"
impact: low
impact_note: "Synthetic tests can distinguish UND, internal waits, and unintended PC or bank changes."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2603 — Reserved decode, PC and PSR

- System — `gba`
- Impact — low
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

Which reserved encodings alias valid instructions on AGB, and which invalid modes, PC operands and MSR-to-T cases retain their reference behaviour?

## Why it matters

Synthetic tests can distinguish UND, internal waits, and unintended PC or bank changes.

## What the references say

G8 defines architectural UND and separately marks unpredictable forms. G1 implements coarse ARM decode, an inert Thumb fallback, and an invalid-mode bank. G2 has different Thumb condition 0xE decode and aligns PC on refill.

## How it could be settled

Use a synthetic handler that logs UND and returns, sweep the disputed bit patterns, and record subsequent PC, bank and fetch behaviour.

## Current implementation choice

The shared core retains its current policy. The GBA target uses the pinned G1 defaults in GBA-1 and GBA-6. Thumb BX with bit 7 set (0x4780-0x47FF) branches like BX, as the `SingleStepTests` vectors and all references but mGBA do. No hardware result confirms it.
