---
system: dc
component: "PowerVR2 renderer"
question: "What does an exclusion volume do to the area flag, and does the sorted translucent pass change the depth buffer?"
impact: low
impact_note: "scenes with exclusion volumes, and tiles that are drawn in more than one pass"
filed_from: "[punch-through, translucent and volume lists](../../crates/top-pvr2/src/passes.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5240 — PowerVR2: exclusion volumes and depth after translucent polygons

## Question

Is the area flag of a pixel combined with "inside this exclusion volume" or with "outside this exclusion volume"? After a translucent list in auto-sort mode, does the depth buffer hold the depth of the opaque polygons or that of the nearest translucent fragment?

## Why it matters

The first decides which part of a spotlight or shadow an exclusion volume removes. The second matters only when a later entry of the region array keeps the depth of the tile.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §3.4.5.1 (official): the text says that an exclusion volume makes the surface inside it area 0. The formula says that the new flag is the current flag AND the result of the volume, which is 1 inside. The two contradict each other.
- [R-03](../research/dc/pvr2.md#which-fragments-contribute) traces `refsw-offline` (`single-source`). It uses AND for exclusion but retains parity after inclusion. Its last empty translucent pass leaves the working depth at the largest finite float. Neither behaviour settles what the chip retains.

## How it could be settled

A test program with an inclusion volume and an exclusion volume that overlap in part, and one with a tile in two entries.

## Current implementation choice

`passes.rs` follows the formula and leaves the depth of the opaque and punch-through polygons.
