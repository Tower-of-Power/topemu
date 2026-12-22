---
system: neogeo
component: "ADPCM-B address latch and tail"
question: "When does the YM2610 read the ADPCM-B start and end blocks (at the start write or at the first fetch), how many nibbles of a sample play (2M-1, 2M-2 or 2M-3 for M..."
impact: medium
impact_note: "every ADPCM-B sample: its length and the time of the first nibble"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2471 — ADPCM-B address latch and tail

- System — `neogeo`
- Impact — medium
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

When does the YM2610 read the ADPCM-B start and end blocks (at the start write or at the first fetch), how many nibbles of a sample play (2M-1, 2M-2 or 2M-3 for M bytes), and how long after the start write does the first nibble sound?

## Why it matters

A one- or two-nibble difference at the end of a sample changes the tail of a looped stream and the loop seam. A late address write works on one model and not the other.

## What the references say

Geolith reads the start block at the $10 write, plays 2M-1 nibbles and decodes the first nibble at the first carry. ymfm and MAME latch at the first access, drop three nibbles at the end of the sample so that 2M-3 are decoded, and start one carry later (ymfm_adpcm.cpp:447-523,570-651,678-740). `FBNeo` plays 2M-2 (ymdeltat.c:528). The Yamaha manual programs the addresses before the start. Static counts, no capture.

## How it could be settled

A test ROM with a sample whose nibbles are all distinct and whose output is captured, on a cartridge board, with the addresses written before and after the start.

## Current implementation choice

The Geolith contract: 2M-1 nibbles, start block read at the $10 write.

## Implementation status (I-NG-OPNB2, #879)

Implemented as the contract: both blocks are read at the start write, a block of M bytes decodes 2M - 1 nibbles, and the first nibble comes at the first phase carry. The MAME run decoded the 511 nibbles of the fixture block identically to the model (correlation 0.999999) over the burst, but the tail nibbles are not separable in a mixed wave, so the tail length stays open.
