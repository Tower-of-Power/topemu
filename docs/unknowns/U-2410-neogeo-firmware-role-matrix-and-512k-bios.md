---
system: neogeo
component: "BIOS role matrix per board and the 512 KiB BIOS"
question: "Which BIOS images, SM1 and SFIX images does each board row accept and load, do the NEO-MVH MV-1B and MV-1C boards use the system SM1 at all, and does the 512 KiB..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2410 — BIOS role matrix per board and the 512 KiB BIOS

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Which BIOS images, SM1 and SFIX images does each board row accept and load, do the NEO-MVH MV-1B and MV-1C boards use the system SM1 at all, and does the 512 KiB mask-ROM BIOS bank its four 128 KiB images?

## Why it matters

A wrong firmware role matrix refuses a valid console or runs a game on the wrong Z80 ROM; the owner's corpus decides which rows can be tested.

## What the references say

MAME's BIOS table lists 16 MVS images, three AES images and the Universe BIOS series with one SM1/SFIX/L0 set from a NEO-MVH MV1FS board (`mame@7713cf71:src/mame/snk/neogeo.cpp:2204-2423`). The board table says the MV-1B has no SM1 ROM (`mame@7713cf71:src/mame/snk/neogeo.cpp:60-97`); MAME loads SM1 for every MVS row. The two mask-ROM BIOS files are 512 KiB and MAME maps only the first 128 KiB (`mame@7713cf71:src/mame/snk/neogeo.cpp:1722-1740`); Geolith reads the lower 128 KiB (`Geolith@b165a0df:src/geo_m68k.c:898-900,969-971`). CORPUS0 (#824) found every image of those tables, both Irritating Maze BIOS images and nothing else except the `FBNeo`-only NeoOpen BIOS, and exactly one SM1/SFIX pair in each archive that carries system ROMs (the MAME and FBNeo `neogeo` sets and the libretro pack) (`crates/top-content/src/firmware/neogeo.rs`). In the corpus dumps the upper 384 KiB of the two 512 KiB images carry no further code: `sp-45.sp1` repeats one 128 KiB program four times and `sp-j3.sp1` is blank (`0xFF`) after its first 128 KiB (single-source, corpus).

## How it could be settled

The CORPUS0 inventory is done and found no MV-1B-specific firmware. What is left: an MV-1B boot trace showing the Z80 ROM source, and an MV-1C trace looking for accesses above 128 KiB of the BIOS window. The second matters only for undumped images, since the dumped data is the same in every 128 KiB quarter that holds code.

## Current implementation choice

The MAME table in the header, one SM1/SFIX/L0 set for all MVS rows, the first 128 KiB of a 512 KiB image.
