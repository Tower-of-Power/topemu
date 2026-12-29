---
system: arcade
component: "Aleck 64 ROM header and PI bus timing"
question: "How do Aleck 64 'Z' category ROM headers differ from retail N64, and do PI Domain 1/2 timing registers and DMA quirks match retail hardware?"
impact: medium
impact_note: "affects header parsing, direct boot initialization, and PI DMA timing"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6118 — Aleck 64 ROM header and PI bus timing

## Question

What fields differ inside the 64-byte `'Z'` category Aleck 64 ROM header
(beyond byte `0x3B = 'Z'`), what Domain 1 and Domain 2 `LAT`/`PWD`/`PGS`/`RLS`
values do titles program, and do PI DMA odd-length/misalignment quirks match
retail `n64_pi_dma_test` measurements?

## Why it matters

`top-n64/src/pi.rs` implements the hardware-verified retail PI DMA buffer
rules and domain routing. Any difference on the Aleck 64 cartridge edge
connector or ROM board could cause corrupt DMA loads or wrong bus timing.

## What the references say

- **N64brew wiki, *ROM Header*** (`consensus`) maps category code `'Z'` at
  offset `0x3B` to Aleck 64 Game Pak.
- Other header bytes (for example entry point offsets or destination codes) and
  E92 cartridge Domain 1/2 timing constants were not verified from primary
  sources during this session.

## How it could be settled

Inspect the 64-byte headers of verified Aleck 64 images (by offset/facts only,
never committing ROM bytes) and run PI DMA tests on real Aleck 64 hardware.

## Current implementation choice

No driver yet. Plan reuses `top-n64/src/pi.rs` unchanged until measurements
show a difference.
