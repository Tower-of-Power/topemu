---
system: neogeo
component: "V ROM buses"
question: "What do the ADPCM-A and ADPCM-B buses read past the end of the V ROM, do A and B see the same bytes on a cartridge with one V region, and how are the 24-bit addresses..."
impact: medium
impact_note: "cartridges with a single V ROM region and the behaviour past the end of a ROM"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2475 — V ROM buses

- System — `neogeo`
- Impact — medium
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

What do the ADPCM-A and ADPCM-B buses read past the end of the V ROM, do A and B see the same bytes on a cartridge with one V region, and how are the 24-bit addresses of the two buses formed on each cartridge PCM arrangement?

## Why it matters

Samples that run past the data, and cartridges that share one V region between the two buses, depend on it.

## What the references say

MAME maps exactly the ROM size and falls back from B to A when the cartridge has no B region (neogeo.cpp:1352-1370, ymopn.cpp:181-196). Geolith aliases V2 to V1 and reads zero past the end except for one byte (geo_neo.c:113-122, geo_ymfm.c:43-61). `FBNeo` keeps separate arrays and ends playback past the ROM (neo_run.cpp:4282-4286, ymdeltat.c:512-526). The wiki gives the two address maps (YM2610_ADPCM_bus oldid 9252). The value MAME returns for an unmapped read was not verified in this cut.

## How it could be settled

A cartridge with a sample that runs past its ROM on each board, and the PCM chip documentation for the cartridges that use NEO-PCM.

## Current implementation choice

Two read-only buses, a shared region by recipe, zero past the end.
