---
system: snes
component: "BS-X Rev 0 stock identity"
question: "What are the verified BS-X Rev 0 digests and which board or startup differences matter for offline operation?"
impact: low
impact_note: "An unverified revision could bind the wrong firmware to a deterministic session and give misleading compatibility or state results."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3054 — BS-X Rev 0 stock identity

- System — snes
- Impact — low
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

What are the verified BS-X Rev 0 digests and which board or startup differences matter for offline operation?

## Why it matters

An unverified revision could bind the wrong firmware to a deterministic session and give misleading compatibility or state results.

## What the references say

The project firmware inventory [1] and inspected MAME entry [5] identify stock Rev 1. Mesen2 [2] lists Rev 1 and distinct modified images. The project has no verified Rev 0 digest or comparison record.

## How it could be settled

Obtain inventory metadata from independently identified stock specimens through the project's authorized firmware workflow. Compare board identity and guest-visible startup without committing images.

## Current implementation choice

Admit Rev 1 under its stock role. Keep Rev 0 unverified and keep modified images distinct as specified in notes 1 and 12.
