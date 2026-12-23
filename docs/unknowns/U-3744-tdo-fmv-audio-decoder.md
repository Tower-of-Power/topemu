---
system: tdo
component: "FMV cartridge, audio decoder"
question: "Which registers and behaviour of the TMS320AV110 and L64111 does the cartridge depend on, and in what format does PCM return to RAM?"
impact: medium
impact_note: "Video CD sound"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3744 — Audio decoder of the FMV cartridge

## Question

Two audio decoders exist, told apart by bit 0 of `FMVID`. Which cartridges carry which one? What are
their register maps, buffer sizes, start-up delay and synchronization functions, and what are the
width, order and rate of the PCM that the `EXTERNALtoRAM` channel writes?

## Why it matters

Sound needs it, and software may synchronize pictures to the audio decoder's clock.

## What the references say

- Survey §11.2 (`official (vendor source)`): the two parts, a 20 MHz clock, 8-bit registers and
  16-byte FIFOs.
- No public data sheet for either part was found in the searches made for this specification.

## How it could be settled

Find the TI and LSI data sheets, and identify the parts on boards of each cartridge model. The
decoding itself follows ISO/IEC 11172-3.

## Current implementation choice

None. The cartridge is not implemented, and its register window behaves as an empty slot.
