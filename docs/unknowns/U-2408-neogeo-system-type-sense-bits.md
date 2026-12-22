---
system: neogeo
component: "System-type and slot-count sense bits"
question: "Which bits of the status registers tell the BIOS the board type, the slot count and the connector type, with which values on each board, and which bits does the..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2408 — System-type and slot-count sense bits

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Which bits of the status registers tell the BIOS the board type, the slot count and the connector type, with which values on each board, and which bits does the Universe BIOS read to tell an AES from an MVS?

## Why it matters

The BIOS and several games show a piracy-style warning when hardware and BIOS disagree, and the BIOS chooses its slot menu from the sense bits.

## What the references say

Status B bit 7 is 0 on AES and 1 on MVS in MAME and Geolith (`mame@7713cf71:src/mame/snk/neogeo.cpp:1813-1860,1887-1903`; `Geolith@b165a0df:src/geo_m68k.c:853-868`). MAME's 300081 bit 6 is low for single-slot JAMMA boards and high for the two-, four- and six-slot boards, while Geolith's comment says "0 = 2 slots, 1 = 4 or 6" and always reports 0 (`mame@7713cf71:src/mame/snk/neogeo.cpp:1855-1857,1875`; `Geolith@b165a0df:src/geo_m68k.c:824-834`). 320001 bit 5 is high for six slots (`mame@7713cf71:src/mame/snk/neogeo.cpp:1850,1882`; `Geolith@b165a0df:src/geo_m68k.c:835-851`). The Universe BIOS needs bits 3 and 4 of 320001 clear on an AES; MAME and Geolith both say so in comments (`mame@7713cf71:src/mame/snk/neogeo.cpp:1896`; `Geolith@b165a0df:src/geo_m68k.c:845-847`). FBNeo selects the board from the BIOS, reports the type in status B bit 7 and the slot count by configuration: bit 6 of 300081 low for one or two slots and high for four or six, bit 5 of 320001 high only for six, the same table as Geolith's comment (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:436-453,4857-4882`).

## How it could be settled

Reads of 300081 and 320001 on an MV-1, MV-2F, MV-4F, MV-6F and AES, with and without the Universe BIOS.

## Current implementation choice

Status B bit 7 = type; 300081 bit 6 low on one- and two-slot boards and high on four- and six-slot boards (Geolith's comment and FBNeo; MAME differs for two slots); 320001 bit 5 high on six-slot boards; bits 3 and 4 of 320001 clear on AES.
