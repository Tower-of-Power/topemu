---
system: 32x
component: "M92 cartridge scan timing and wide-map addressing"
question: "How long do object DMA and IR2 last on a physical Leo-compatible PRO cartridge? Which tiles appear in the second half of a wide map starting at the last video RAM page? Which video latches survive a warm reset?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0964 · M92 cartridge scan timing and wide-map addressing

## Question

How long do object DMA and IR2 last on a physical Leo-compatible PRO
cartridge? Which tiles appear in the second half of a wide map starting
at the last video RAM page? Which video latches survive a warm reset?

## Why it matters

Software synchronizing to object readiness or changing scroll on a raster
interrupt can shift a split by a line. The selected map can also extend
beyond the end of video RAM.

## What the references say

See the [pinned board sources](../specs/m92-board.md#scope-and-evidence).

- **Single-source, cartridge model.** F:1607–1642,1993–2058,2142–2212
  and P:23–33 use 256 lines, complete DMA at a line end and leave IR2
  asserted until reprogrammed (F:1529–1534). Reset clears RAM but some
  derived renderer state has a lifetime separate from that memory.
- **Single-source, arcade model.** M:232–249,928–938 and V:82–138,287–288
  use 262 lines, timed DMA and a pulsed compare interrupt.
- **Unknown.** F:1418–1432,2025–2027 and V:209–214,263–275 describe
  the map base and tile index without establishing physical address-line
  behaviour beyond the last page. Neither is a measurement of the FPGA.

## How it could be settled

Use a synthetic guest with distinct first and last pages. Scroll across
the middle of a wide map based at byte offset `C000`, then repeat after
warm reset without rewriting controls. Count line events between the DMA
trigger and ready transition and sample PIC requests after compare with
no further register writes. Compare the cartridge and arcade board separately.

## Current implementation choice

Use the cartridge schedule from the board spec as the reference target.
Keep playfield accesses within the 64 KiB video RAM. Physical wrap and
warm-reset retention remain unverified. No title-specific workaround.
