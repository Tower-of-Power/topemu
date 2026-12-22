---
system: jaguar
component: "Address masks, depth offsets and step edges"
question: "How do A2 masking, high Z offsets, final outer steps and DDA signs affect address and pointer readback?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2843 — Address masks, depth offsets and step edges

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

How do A2 masking, high Z offsets, final outer steps and DDA signs affect address and pointer readback?

## How it could be settled

Sweep A2 wrap, Z offsets 0–7, UPDA1F/UPDA1 combinations and A1 DDA Y sign. Capture the transferred addresses and pointer readback.

## Current implementation choice

Use note 4 and note 5 address and writeback rules.
