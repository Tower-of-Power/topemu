---
system: tdo
component: "FMV cartridge, Woody bridge"
question: "What does each FMVCNTL bit do, and when does the bridge raise and drop its four DMA request lines?"
impact: medium
impact_note: "transfer pacing, reset and flush behaviour"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3743 — Control bits and DMA requests of the FMV cartridge

## Question

What are the exact effects of the `FMVCNTL` bits known only by name (`C13`, `SBOF`, `GPIO`, `NAD`,
`REX`, `SIZE`), what is the reset polarity of the three reset bits, and at which FIFO levels do
`UNCREQW`, `UNCREQR`, `EXTREQW` and `EXTREQR` change?

## Why it matters

Request levels decide the burst size on the console bus and what is lost or kept when software stops
a transfer.

## What the references say

- Survey §8 (`official (vendor source)`): bit positions and names.
- FZ-1 Technical Guide p. 4-12 (`official`): request and acknowledge pairs, active high.
- CL450 manual §8.3.1 (`official`): the chip asks for data while its 16-word FIFO has room.
- U-1077 asks for the same thresholds as part of the survey.

## How it could be settled

Logic capture of the connector during a transfer, or vendor driver research for the control bits.

## Current implementation choice

None. The cartridge is not implemented, and its register window behaves as an empty slot.
