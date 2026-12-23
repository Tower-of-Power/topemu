---
system: dc
component: "Holly textures"
question: "At which byte offset does each mip-map level start for 16-bit, palette and VQ textures, and how is texel format code 7 decoded?"
impact: medium
impact_note: "every mip-mapped texture"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5222 — Mip-map level offsets and format code 7

## Question

The exact byte offset of each mip-map level, from 1 by 1 to 1024 by 1024, for 16-bit texels, 8-bit and 4-bit palette texels and VQ index data, including the padding before the smallest level. Also: what the chip does with the reserved texel format code 7.

## Why it matters

Every mip-mapped texture depends on the offsets. A one-level error shows a smaller level's content stretched over the polygon.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, texture section: gives an offset table per format (official). Not transcribed in this pass.
- Recollection of that table for 16-bit texels (confidence medium, must be verified): the 1 by 1 level at byte 6, and a level of side `s` (2 or more) at byte `8 + 2 * (s * s - 4) / 3`.
- Public notes describe code 7 as behaving like ARGB 1555 (single-source, confidence low).

## How it could be settled

Transcribe the documented table; confirm with a test program that draws each level of a texture whose levels have distinct colours.

## Current implementation choice

No offset function exists yet in `texture.rs`. `PixelFormat::Reserved` has no texel size.
