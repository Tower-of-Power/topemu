---
system: n64
component: RDP rectangles
question: "Which shade and depth do the pixels of a rectangle have when the mode uses them?"
impact: low
impact_note: "only a rectangle whose mode takes shade or pixel depth shows it"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (R-SPEC-RDP-PIPE)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5141 — RDP shade and depth of rectangles

## What is known

The rectangle commands carry no shade and no depth. The N64brew wiki warns that the values may be ill defined. The software reference renderer uses zero.

## Current code path

`primitive.rs` in `top-rdp` uses zero for both.

## How to settle

A test on the console: a shaded triangle with depth, then a rectangle in a mode that shows its shade and stores its depth.
