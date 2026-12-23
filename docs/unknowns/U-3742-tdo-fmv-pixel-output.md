---
system: tdo
component: "FMV cartridge, Woody bridge"
question: "What pixel format, order and timing does the cartridge write to RAM, and how do resampling, dither and the VID1/VID2 geometry work?"
impact: high
impact_note: "decoded pictures cannot be placed in RAM without it"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3742 — Pixel stream from the FMV cartridge to RAM

## Question

What is the layout of 16-bit and 24-bit pixels in the `UNCLEtoRAM` stream? What do the resampling
and skip fields of `FMVCNTL` do, how do `DITHER1` and `DITHER2` apply, what do `VID1`, `VID2` and
`SIZEREG` count, and who generates the sync signals that make the CL450 output a picture?

## Why it matters

The console shows video by drawing these pixels itself. Format or geometry errors are visible in
every frame, and the transfer time takes bus cycles from the rest of the system.

## What the references say

- Survey §8 and §11.2 (`official (vendor source)`): field names, a 256-byte read FIFO, 16-bit
  dithered or 24-bit RGB, optional NTSC/PAL resampling.
- CL450 manual chapter 6 and §9.1.4 (`official`): the chip outputs RGB or YCbCr on a video bus,
  timed by external sync inputs.

## How it could be settled

Vendor driver research as in U-3740, then a capture of one known picture in both formats.

## Current implementation choice

None. The cartridge is not implemented, and its register window behaves as an empty slot.
