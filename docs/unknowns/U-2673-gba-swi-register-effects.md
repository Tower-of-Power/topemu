---
system: gba
component: "GBA SWI scratch registers and arithmetic edges"
question: "Which scratch values survive each ARM and Thumb SWI, what reset register writes are observable, and how are extreme arithmetic or affine coefficients rounded?"
impact: medium
---
# U-2673 — GBA SWI scratch registers and arithmetic edges

## Question

Which scratch values survive each ARM and Thumb SWI, what reset register writes are observable, and how are extreme arithmetic or affine coefficients rounded?

## Why it matters

Applications may accidentally rely on scratch values, and corner vectors can expose arithmetic or reset drift.

## What the references say

GBATEK specifies public inputs and returns. The mGBA suite provides selected ARM register results for Div and ArcTan without covering all service calls or Thumb entry.

## How it could be settled

Use sentinel GPRs and I/O canaries around every call on real hardware. Cover negative affine products, degenerate count fields, and endpoint source addresses.

## Current implementation choice

Honor documented results and the suite vectors. Preserve unspecified scratch as an open-image choice.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
