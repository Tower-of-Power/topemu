---
system: dc
component: "PowerVR2 renderer"
question: "By which equations does the chip choose the mip-map level and compute the brightness of a bump map?"
impact: medium
impact_note: "mip-mapped, trilinear and bump-mapped polygons"
filed_from: "[texture reads](../../crates/top-pvr2/src/texture.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5239 — PowerVR2: mip-map level and bump map equations

## Question

The two equations for the value D that selects a mip-map level (the "Dcalc Ctrl" bit chooses one), how D is rounded and used as the trilinear weight, and the equation that gives the brightness of a bump map texel from `K1`, `K2`, `K3`, `Q`, `S` and `R`, with its rounding.

## Why it matters

Without the level, mip-mapped surfaces far away flicker, and a two-pass trilinear polygon shows only its first pass. Without the brightness, bump-mapped surfaces are flat.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §3.4.7.1 and §3.4.7.3.1: give both sets of equations, but as pictures that the text copy used here does not contain (official). The level adjustment multiplies D; D of 1 means the full resolution and 2 half of it (§3.7.9.2).
- [R-03](../research/dc/pvr2.md#texture-levels-and-filtering) pins the evidence (`single-source` each). `refsw-offline` always uses the largest level and has neither trilinear filtering nor bump maps. Flycast's GL path can delegate selection to the host and weights the passes from the adjustment field. Neither settles the hardware equations.

## How it could be settled

Read the equations from a copy of the document with its pictures. The rounding needs a test program that draws a gradient of levels and reads it back.

## Current implementation choice

The largest level, bilinear colour in trilinear pass A and nothing in pass B, and a brightness of 255.
