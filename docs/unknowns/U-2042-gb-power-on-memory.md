---
system: gb
component: "Cold and warm memory contents"
question: "What are the per-region cold-power distributions, warm-reset retention rules and fresh SRAM states for each hardware profile?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2042 — Cold and warm memory contents

- System — `gb`
- Impact — medium
- Source keys and contract — R-SYS #761, M-GB #742

## Question

What are the per-region cold-power distributions, warm-reset retention rules and fresh SRAM states for each hardware profile?

## Why it matters

Deterministic startup and save handling need clear boundaries between seeded power-on contents, boot writes and loaded durable bytes.

## What the references say

[R-SYS board](../../crates/top-core/src/gb/board.rs) note 6 cites SameBoy’s per-model reset RAM patterns (single-source (SameBoy)) and Pan Docs’ account of changing conditions and rapid power-cycle retention (single-source). SameBoy uses $FF for fresh cart RAM. Gambatte uses a fixed CGB WRAM initialization patterned from a snapshot, which cannot establish variability.

## How it could be settled

Use repeated cold start and warm reset trials across several units of each revision. Compare per-bit frequency and address correlations before boot writes where observable. Test battery-backed and volatile cartridge RAM separately. Keep raw samples outside git.

## Current implementation choice

Use the board header’s deterministic seed distributions and the fresh mapper allocation default. Preserve all loaded durable bytes. Keep the remaining distribution and warm-reset choices provisional.
