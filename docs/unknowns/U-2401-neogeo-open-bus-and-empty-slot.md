---
system: neogeo
component: "Open bus, empty slot and unmapped writes"
question: "What does the 68000 read from an unmapped range (360000, 3A0000, 3E0000, E00000 and above, the AES battery-RAM range, the card window with no card), from an empty..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2401 — Open bus, empty slot and unmapped writes

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

What does the 68000 read from an unmapped range (360000, 3A0000, 3E0000, E00000 and above, the AES battery-RAM range, the card window with no card), from an empty cartridge slot, and what happens on a write to ROM or to an unmapped range?

## Why it matters

The BIOS probes an empty slot and decides whether to show its no-cartridge screen from what the header reads. Unmapped reads also affect software that reads a write-only register.

## What the references say

MAME returns the word at the 68000 program counter (the prefetched next opcode), with a guard that returns 0xFFFF on recursion (`mame@7713cf71:src/mame/snk/neogeo.cpp:1016-1036`), and fills an empty cartridge program region with 0xFF (`mame@7713cf71:src/mame/snk/neogeo.cpp:2375-2394,2402-2423`). Geolith returns 0xFF or 0xFFFF for unmapped reads (`Geolith@b165a0df:src/geo_m68k.c:905-906,976-977`). FBNeo returns all ones and says the data should come from the open bus (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2051-2055`). `single-source` per rule; the physical pull-up behaviour is not known.

## How it could be settled

A test ROM that reads each unmapped range after loading a known word and reports the result, run on a console; the empty-slot header read on an MVS with an empty slot.

## Current implementation choice

An unmapped 68000 read returns the prefetch word IRC, the last instruction word the CPU has taken. A byte read returns the lane of that word (even address high, odd address low). The composition does not re-read program memory, so there is no recursion guard: before the first prefetch completes, IRC is the power-on value 0, which differs from a guard of 0xFFFF. Writes to ROM and unmapped ranges are ignored. An absent cartridge still reads all ones from P, not the prefetch word.
