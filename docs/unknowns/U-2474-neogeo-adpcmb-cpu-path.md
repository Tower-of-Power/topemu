---
system: neogeo
component: "ADPCM-B CPU data path"
question: "What do writes to $18, to the record and speaker bits of $10 and to the low bits of $11 do on a YM2610, and are the generic chip's CPU-driven and record modes reachable?"
impact: low
impact_note: "drivers that write $18 or set ignored bits of $10 and $11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2474 — ADPCM-B CPU data path

- System — `neogeo`
- Impact — low
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

What do writes to $18, to the record and speaker bits of $10 and to the low bits of $11 do on a YM2610, and are the generic chip's CPU-driven and record modes reachable?

## Why it matters

No known game uses them, so a difference would only show in a test ROM.

## What the references say

All three force D5 high and D6 low on a $10 write. A write to $18 in external mode with playback stopped is ignored by Geolith and `FBNeo` and acts as a read in ymfm and MAME (ymfm_adpcm.c:789-833, ymfm_adpcm.cpp:620-640, ymdeltat.c:322-360). The ADPCM-B data port read returns zero in all three.

## How it could be settled

A test ROM that writes $18 and reads $07, on a cartridge board.

## Current implementation choice

Ignored (Geolith).
