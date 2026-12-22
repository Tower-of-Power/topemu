---
system: neogeo
component: "ADPCM-B Delta-N and limit"
question: "What does the YM2610 do for Delta-N 0, does it have an address limit register that the generic chip has, and how does the 24-bit ADPCM-B address wrap?"
impact: low
impact_note: "very low Delta-N values and samples that cross 16 MiB"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2473 — ADPCM-B Delta-N and limit

- System — `neogeo`
- Impact — low
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

What does the YM2610 do for Delta-N 0, does it have an address limit register that the generic chip has, and how does the 24-bit ADPCM-B address wrap?

## Why it matters

A programmable limit would let a driver loop inside a window. Nothing evidences one on the YM2610.

## What the references say

The Yamaha manual's ADPCM-B register list has no limit register (Yamaha OPNB manual, ADPCM-B Register Functions). ymfm holds limit at $FFFF and wraps at 2^24 (ymfm_adpcm.c:429-435,591-600). `FBNeo` holds it at all ones and says it checked the 24-bit register width on a real YM2610 in a source comment, without a capture (ymdeltat.c:560). Delta-N 0 never fires in all three.

## How it could be settled

A test ROM with a sample placed to cross 16 MiB on a large cartridge, or a die analysis of the address counter.

## Current implementation choice

No programmable limit. Wrap at 2^24 bytes. Delta-N 0 never fires.
