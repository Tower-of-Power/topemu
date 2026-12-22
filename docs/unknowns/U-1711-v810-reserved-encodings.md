---
system: pcfx
component: "Ignored operand bits and illegal instruction fetch length"
question: "Do PC-FX silicon revisions ignore every unused field in the same way, and do reserved primary holes consume an extension bus read before trapping?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1711 — Ignored operand bits and illegal instruction fetch length

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Do PC-FX silicon revisions ignore every unused field in the same way, and do reserved primary holes consume an extension bus read before trapping?

## Why it matters

Fetch length and saved PC affect debugger step, illegal traps and cache-visible side effects.

## What the references say

NEC defines assigned formats and marks fields RFU or unassigned (official). Mednafen ignores format padding and treats 0x32/0x36 as short illegal holes, with a fetched extension for illegal FPP (single-source). No named console measurement was found for the full invalid-encoding sweep.

## How it could be settled

Sweep unassigned primary and extension encodings with a trap handler, and use a sub-block boundary to detect an extension fetch through cache dump.

## Current implementation choice

Use §1's total decode, mask or ignore the defined fields, and use the reference illegal lengths and current-PC save.
