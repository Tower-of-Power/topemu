---
system: neogeo
component: "System latch power-on state and write widths"
question: "What are the eight latch bits and the battery-RAM and card locks at power-on and after a reset, and what do word writes, even-byte writes and reads do on the 3A0000..."
impact: low
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2413 — System latch power-on state and write widths

- System — `neogeo`
- Impact — low
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

What are the eight latch bits and the battery-RAM and card locks at power-on and after a reset, and what do word writes, even-byte writes and reads do on the 3A0000 and 380000 ranges?

## Why it matters

The BIOS writes the bits it needs, so most software is unaffected; protection checks and homebrew that touch a register before the BIOS does are not.

## What the references say

MAME's latch outputs all start low, which locks the battery RAM and card by inference (`mame@7713cf71:src/mame/snk/neogeo.cpp:1929-1996`); Geolith resets the vector selector and the Z80 ROM source only and leaves the battery RAM and card unlocked (`Geolith@b165a0df:src/geo_m68k.c:1280-1296`). Widths: MAME routes only the odd byte, Geolith ignores word writes to these ranges, and FBNeo's word path uses a splitter that was not inspected (`mame@7713cf71:src/mame/snk/neogeo.cpp:1709-1720`; `Geolith@b165a0df:src/geo_m68k.c:1153-1250`; `FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2309-2349`).

## How it could be settled

A test ROM that reads the effects (writes to battery RAM and the card before touching the latch) on reset and at power-on; word and even-byte writes to each latch address.

## Current implementation choice

Latch cleared at power-on and reset (MAME), odd-byte writes only.
