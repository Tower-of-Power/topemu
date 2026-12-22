---
system: neogeo
component: "Palette bank latch polarity"
question: "Does a write to 3A000F select palette bank 1 (Geolith, FBNeo) or bank 0 (the inverse, MAME), and which bank does a write to 3A001F select?"
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2404 — Palette bank latch polarity

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Does a write to 3A000F select palette bank 1 (Geolith, FBNeo) or bank 0 (the inverse, MAME), and which bank does a write to 3A001F select?

## Why it matters

Software that uses the second palette bank shows wrong colours with the wrong polarity. The bank bit is a system-latch output; every other latch bit in the same table has the data bit equal to address bit 4.

## What the references say

MAME wires latch output 7 to the palette bank with a set value selecting bank 1 (`mame@7713cf71:src/mame/snk/neogeo.cpp:1936`; `mame@7713cf71:src/mame/snk/neogeo_v.cpp:82-86`), which makes 3A001F the bank-1 write. Geolith (`Geolith@b165a0df:src/geo_m68k.c:1079-1081,1118-1120`) and FBNeo (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2219-2306`, the cases for 0F and 1F) select bank 1 with 0F and bank 0 with 1F, which is the polarity the community register names use. Two sources against one; the hardware is not known.

## How it could be settled

A test ROM that writes distinct colours into both banks, selects one by each write and reads the palette back, on a console; or MAME-for-ai with the inverted polarity versus a game known to use bank 1.

## Current implementation choice

Geolith and FBNeo polarity: 3A000F selects bank 1, 3A001F selects bank 0.
