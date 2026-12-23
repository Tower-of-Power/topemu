---
system: tdo
component: "FMV cartridge"
question: "Where do the 40 MHz and 20 MHz clocks come from, and how long does the CL450 take to decode a picture?"
impact: medium
impact_note: "audio and video drift, picture skipping"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3745 — Clocks and decoding time of the FMV cartridge

## Question

Are the decoder clocks derived from the console's `X25M` or from a crystal on the cartridge? What is
the real frequency? How many clocks does the CL450 need for I, P and B macroblocks?

## Why it matters

The clock reference counter is the CL450 clock divided by 444, so its drift against the disc and the
audio clock decides when pictures repeat or drop.

## What the references say

- FZ-1 Technical Guide p. 4-12 (`official`): the connector supplies a 25 MHz clock.
- CL450 manual §1.2.1, §13.3.1 and §15.3.2 (`official`): 40 MHz nominal, 90,090 Hz counter, and
  about 55% of a B picture ready at its first line. It gives no clock count per macroblock.

## How it could be settled

Board photographs show a crystal if there is one. Timing of the picture interrupt with known streams
gives the decoding time.

## Current implementation choice

None. The cartridge is not implemented, and its register window behaves as an empty slot.
