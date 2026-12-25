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

The N64brew wiki page *Reality Display Processor/Commands* (read 2026-12-24,
community documentation) states the layout of the rows, the row counter of
`LoadBlock`, its limit of 2048 texels, and that a load past the end of texture
memory continues at the start.

## Current code path

`crates/top-rdp/src/load.rs` follows those rules. For the rest it does what the
software reference renderer does, which no console result confirms:

- the image command gives the texel size in main memory and the tile the place
  in texture memory. When the two differ, reads overlap or leave gaps;
- a palette load from an image that is not 16-bit is not modelled after it;
- `LoadBlock` adds the line of the tile for each row that it counts;
- the last word of a row is written whole, with the bytes that follow in main
  memory;
- a rectangle with its right side before its left side loads nothing;
- the split formats wrap inside each half of texture memory.

## How to settle

Ticket R-SPEC-RDP-PIPE writes the documented rules; plan ticket RDP-25 compares with the software reference renderer on the conformance set.
