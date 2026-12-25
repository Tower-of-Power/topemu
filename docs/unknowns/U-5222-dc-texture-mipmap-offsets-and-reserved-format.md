---
system: dc
component: "Holly textures"
question: "At which byte offset does each mip-map level start for 16-bit, palette and VQ textures, and how is texel format code 7 decoded?"
impact: resolved
impact_note: "answered by the system architecture document"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5222 — Mip-map level offsets and format code 7

## Question

The exact byte offset of each mip-map level, from 1 by 1 to 1024 by 1024, for 16-bit texels, 8-bit and 4-bit palette texels and VQ index data, including the padding before the smallest level. Also: what the chip does with the reserved texel format code 7.

## Why it matters

Every mip-mapped texture depends on the offsets. A one-level error shows a smaller level's content stretched over the polygon.

## Answer

Sega, *Dreamcast / Dev.Box System Architecture* (official, confidence high):

- §3.6.2.4 has the table. In texels, the 1 by 1 level starts at 3 and a level of side `s` (2 or more) at `4 + (s * s - 4) / 3`, for every format. A compressed texture has one index for four 16-bit texels, so its offsets are a quarter of that, after the code book.
- §3.7.9.3: code 7 is regarded as ARGB 1555.
- §3.6.2.4: the 1 by 1 level of a YUV texture is stored as RGB 565.

## Current implementation choice

`level_start` and `PixelFormat::Reserved` in `crates/top-pvr2-format/src/texture.rs`.
