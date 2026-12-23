---
system: n64
component: RDP texture memory
question: "How do the load commands behave at their edges: wrap-around of texture memory, odd widths, and loads whose format differs from the tile's?"
impact: medium
impact_note: "textures of a few titles; the GPU reference renderer lists these as gaps"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5136 — RDP texture-load edge cases

## What is known

The exact GPU renderer named in the research note documents texture-load edge cases as one of its known gaps, so even the best public implementation does not claim them.

## Current code path

`top-rdp` has tile descriptors and texture memory and no load implementation.

## How to settle

Ticket R-SPEC-RDP-PIPE writes the documented rules; plan ticket RDP-25 compares with the software reference renderer on the conformance set.
