---
system: n64
component: RDP colour combiner
question: "What exactly does the chroma-key path of the colour combiner compute?"
impact: low
impact_note: "few titles enable it; the GPU reference renderer lists it as a gap"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5137 — RDP chroma key

## What is known

The mode word has a key enable bit and two commands set key centre, scale and width. The exact GPU renderer named in the research note lists chroma keying as not covered.

## Current code path

`top-rdp` latches the two key command words and does nothing with them.

## How to settle

Ticket R-SPEC-RDP-PIPE; the software reference renderer is the contract until a hardware test exists.
