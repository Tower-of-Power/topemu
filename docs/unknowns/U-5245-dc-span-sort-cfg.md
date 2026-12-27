---
system: dc
component: "PowerVR2 renderer"
question: "Which bit fields of SPAN_SORT_CFG (CORE 0x030) alter ISP/TSP span sorting or pixel output, and how?"
impact: low
impact_note: "sorting behaviour when software writes non-zero values to SPAN_SORT_CFG"
filed_from: "[PowerVR2 rounding and sorting note](../research/dc/pvr2-rounding-and-sorting.md) (epic #2829)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5245 — PowerVR2: `SPAN_SORT_CFG` bit fields and sorting effect

## Question

CORE register `SPAN_SORT_CFG` (`0x005F_8030`, reset value `0`) is mapped as
read-write in `top-holly`, but its bit fields and whether any setting alters
the visible sorting or shading output of the ISP/TSP pipeline have not been
verified against Sega's *System Architecture* or measured on console hardware.

## Why it matters

If a bit in `SPAN_SORT_CFG` changes span-sorting order, disables cache bypass,
or modifies equal-depth tie breaking on silicon, software that programs a
non-zero value could observe different output from a renderer that ignores the
register.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §8.4.2: lists `SPAN_SORT_CFG`
  at CORE offset `0x030` with reset value `0` (`official`, verified in
  `crates/top-holly/src/core_regs.rs`). The detailed field semantics were not
  extracted into `top-pvr2` in the initial pass.
- `top-holly` / `top-pvr2`: stores writes to `SPAN_SORT_CFG` in `CoreRegs`
  without passing the register into `top_pvr2::scene::Registers`.

## How it could be settled

Extract the documented field definitions from Sega's *System Architecture*
§8.4.2 and run a console render-to-texture test toggling each documented bit on
a scene with overlapping opaque and translucent polygons.

## Current implementation choice

`CoreRegs` retains written values of `SPAN_SORT_CFG` (reset `0`), and
`top-pvr2` does not consult it during rendering.
