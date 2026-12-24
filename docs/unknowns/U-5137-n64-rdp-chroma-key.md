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

The mode word has a key enable bit and two commands set key centre, scale and width. The exact GPU renderer named in the research note lists chroma keying as not covered. The software reference renderer computes it, and rule 7 of `combine.rs` in `top-rdp` describes the result.

## Current code path

`combine.rs` in `top-rdp` follows the software reference renderer: the key alpha from the widths, the A input as colour, and the rounding of an exact half to the lower side.

## How to settle

A test on the console over a range of centres, scales and widths, compared with that rule.
