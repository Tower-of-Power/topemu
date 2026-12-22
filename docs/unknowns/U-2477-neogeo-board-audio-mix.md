---
system: neogeo
component: "Board audio mixer"
question: "What are the calibrated gains and the frequency response of the SSG and FM/ADPCM paths on the AES, the MVS stereo boards and the mono MVS boards, and how does the AES..."
impact: low
impact_note: analogue presentation only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2477 — Board audio mixer

- System — `neogeo`
- Impact — low
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

What are the calibrated gains and the frequency response of the SSG and FM/ADPCM paths on the AES, the MVS stereo boards and the mono MVS boards, and how does the AES headphone path differ?

## Why it matters

A per-board gain profile needs numbers, and the relative SSG level changes the balance of every game.

## What the references say

Geolith mixes with unit weights on every board. MAME uses SSG 0.84 and FM/ADPCM 0.98 per side on stereo boards and SSG 0.84 with FM/ADPCM 0.49 per side on the mono boards. `FBNeo` uses 1.00 for FM and 0.20 for SSG (geo_ymfm.c:106-114, neogeo.cpp:1965-1973,2003-2009, neo_run.cpp:4289-4291). The units are not comparable. The audio path schematics on the wiki are images.

## How it could be settled

A level measurement of the left output for a known SSG tone and a known FM tone on each board.

## Current implementation choice

The unit-weight sum of §6 for every board. A gain profile is a presentation layer.
