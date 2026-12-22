---
system: neogeo
component: "NEO-FTC1B four-player splitter"
question: "Which pair of players does each edge player byte carry for each value of select bit 0, how do the start and select bits map, and do other select bits or BIOS re..."
impact: low
impact_note: "Kizuna Encounter four-player mode only"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2461 — NEO-FTC1B four-player splitter

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirk 18, issue #845, M-NG plan

## Question

Which pair of players does each edge player byte carry for each value of select bit 0, how do the start and select bits map, and do other select bits or BIOS revisions change the splitter behaviour?

## Why it matters

The 4-way battle version depends on the splitter; a wrong pairing swaps players and a wrong presence test drops the game to two players.

## What the references say

- MAME and FBNeo give players 1 and 2 for bit 0 = 0 and players 3 and 4 for bit 0 = 1, with the presence test forcing button A or B while select bit 2 is set; MAME names two compatible BIOS images (`mame@7713cf71:src/devices/bus/neogeo_ctrl/kizuna4p.cpp:7-13,122-153`; `mame@7713cf71:src/mame/snk/neogeo.cpp:7315-7327`; `FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:1971-1986`).
- Geolith pairs players 1 and 2 on the P1 byte and 3 and 4 on the P2 byte, with the same presence test (`Geolith@b165a0df:libretro/libretro.c:359-382,517-550`).

## How it could be settled

Run kizuna4p on an MV-1C with a NEO-FTC1B and identify which joystick drives which on-screen player; or read the splitter board wiring.

## Current implementation choice

MAME (players 1/2 then 3/4 across the two bytes).
