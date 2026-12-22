---
system: pcfx
component: "CHCW activation and maintenance interrupt window"
question: "Which instruction fetch sees an ICE update, how long do ICC/ICD/ICR take per phase, and what IRQ pulses are retained during them?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1703 — CHCW activation and maintenance interrupt window

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Which instruction fetch sees an ICE update, how long do ICC/ICD/ICR take per phase, and what IRQ pulses are retained during them?

## Why it matters

Cache diagnostics observe both bus operation order and delayed IRQ delivery.

## What the references say

NEC §§2.2.7 and 7 describe next-instruction activation and interrupt hold (official). Mednafen switches at the next fetch and accounts for dump/restore per beat (single-source). FE_game page 12 reports timed maintenance loops on a console (hw-measured), without isolated activation and latch edges.

## How it could be settled

Place LDSR at both halfword alignments, rewrite the following instruction through data memory, and sweep a timer pulse through clear/dump/restore at different bus widths.

## Current implementation choice

Adopt §5's next-fetch, ordered-beat and held eligible IRQ rules. Use the reference per-beat durations pending measurement.
