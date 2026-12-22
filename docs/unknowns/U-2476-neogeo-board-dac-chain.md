---
system: neogeo
component: "Board video DAC chain"
question: "How do the AES and the MVS differ after the RGB resistor ladder (output divider, buffer, encoder), is the dark and shadow pull-down model exact, and which lane does a..."
impact: low
impact_note: analogue presentation only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2476 — Board video DAC chain

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

How do the AES and the MVS differ after the RGB resistor ladder (output divider, buffer, encoder), is the dark and shadow pull-down model exact, and which lane does a byte write to palette RAM store on a cartridge board?

## Why it matters

A presentation profile per board needs the answer, and a byte write that is replicated or split changes a palette entry.

## What the references say

MAME and Geolith use the same resistors and the same model (neogeo_v.cpp:23-113, geo_lspc.c:96-142). The wiki gives the AES divider and the MVS direct output (Video_DAC oldid 6615), and no reference models it. Palette byte writes: MAME's handler takes a word and no byte mask, Geolith picks the lane by word-index parity for both CD and cartridge (geo_lspc.c:413-428), the wiki says the byte is copied to both lanes. Single-source per item.

## How it could be settled

A measurement of the DAC output on an AES and an MVS for the four dark and shadow combinations, and a byte-write test ROM.

## Current implementation choice

Digital contract of §4 for every board. Analogue levels are a presentation profile.
