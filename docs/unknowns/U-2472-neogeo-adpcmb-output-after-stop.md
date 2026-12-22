---
system: neogeo
component: "ADPCM-B output after a stop"
question: "What level does the ADPCM-B output hold after a sample ends, after a stop write ($10 with D7 clear) and after a reset (D0)?"
impact: low
impact_note: the level left on the output after a sample ends or is stopped
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2472 — ADPCM-B output after a stop

- System — `neogeo`
- Impact — low
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

What level does the ADPCM-B output hold after a sample ends, after a stop write ($10 with D7 clear) and after a reset (D0)?

## Why it matters

A held non-zero level is a DC offset on the mix and a click when it changes.

## What the references say

Geolith clears its accumulators at the end (zero) but holds the interpolated level after a stop write. ymfm and MAME hold the last level in both cases. `FBNeo` outputs zero in both (ymfm_adpcm.c:660-672,626-633, ymfm_adpcm.cpp:447-523, ymdeltat.c:528-545). The YM2610 DAC path is not documented at this level.

## How it could be settled

A recording of the YM3016 or a digital capture of the OP0 serial output after a stop on a cartridge board.

## Current implementation choice

The Geolith behaviour: zero at the end, held after a stop write.

## Oracle observation (I-NG-OPNB2, #879)

MAME 0.289 on the synthetic ADPCM-B fixture holds a non-zero level on both channels after the sample ends (-1,999 in its 48 kHz wave, to the end of the nine-second run). That is the ymfm row above and not the contract, which returns to zero. The implementation keeps the contract (zero at the end, held after a stop write).
