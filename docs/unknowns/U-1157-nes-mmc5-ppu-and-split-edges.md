---
system: nes
component: "MMC5 PPU"
question: "Which PPUMASK transitions, DMA writes and idle intervals clear detection, and exactly how do CL/SL handle initial scroll 240–255 and split-border prefetch?"
impact: high
impact_note: "The IRQ and in-frame flag control raster updates and ExRAM write gating. Border timing affects which fetches receive split or extended attributes."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1157 — MMC5 scanline detector and vertical-split edges

- System — `nes`
- Impact — high
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which PPUMASK transitions, DMA writes and idle intervals clear detection, and exactly how do CL/SL handle initial scroll 240–255 and split-border prefetch?

## Why it matters

The IRQ and in-frame flag control raster updates and ExRAM write gating. Border timing affects which fetches receive split or extended attributes.

## What the references say

[NESdev MMC5](https://www.nesdev.org/wiki/MMC5) documents the fourth-read edge and split wiring. Mesen2's separate frame latch and split sequencing appear in `Core/NES/Mappers/Nintendo/MMC5.h:420-555`.

## How it could be settled

Capture /RD, CHR A0–A2, M2 and /IRQ with controlled matching reads, mask changes and both split wirings.

## Current implementation choice

Use the reported fourth-read event, three-M2 idle termination, explicit NMI-vector reset and CL/SL fine-Y wiring. Track unresolved mask, DMA and scroll-edge ordering.
