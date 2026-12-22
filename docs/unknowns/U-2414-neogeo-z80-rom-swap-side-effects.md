---
system: neogeo
component: "Z80 ROM source swap side effects"
question: "Does the write that switches the Z80's low 32 KiB between the board SM1 and the cartridge M1 reset the Z80, clear the pending command or change the bank windows, and..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2414 — Z80 ROM source swap side effects

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Does the write that switches the Z80's low 32 KiB between the board SM1 and the cartridge M1 reset the Z80, clear the pending command or change the bank windows, and what is the Z80's bank state at reset?

## Why it matters

A swap that keeps stale Z80 state runs the cartridge's driver from the wrong place, and a swap that resets it loses the handshake in progress.

## What the references say

MAME switches the visible ROM without resetting the Z80 on a latch write and resets the Z80 on a slot change (`mame@7713cf71:src/mame/snk/neogeo.cpp:1127-1139,1392-1546`). Geolith switches the pointer only (`Geolith@b165a0df:src/geo_z80.c:309-311`, the helper and the latch handler at `Geolith@b165a0df:src/geo_m68k.c:1069-1071,1108-1111`). FBNeo contains an optional reset-on-swap path that is not enabled in the build (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:101,2250,2288`). Initial banks: MAME sets an identity layout as a hack and says the hardware starts all banks at 0 (`mame@7713cf71:src/mame/snk/neogeo.cpp:1339-1352`); Geolith does the same (`Geolith@b165a0df:src/geo_z80.c:246-262`).

## How it could be settled

A Z80 trace across the swap on the BIOS-to-game handoff, with the Z80 program counter and the pending flag logged.

## Current implementation choice

Switch only the ROM source, no reset on the latch write; reset the Z80 on a slot change.
