---
system: neogeo
component: "Interrupt request lifetime and the power-on level-3 request"
question: "Does the 68000's interrupt acknowledge cycle clear any request, is the power-on level-3 request raised again on a soft or watchdog reset, can a request be set while..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2403 — Interrupt request lifetime and the power-on level-3 request

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Does the 68000's interrupt acknowledge cycle clear any request, is the power-on level-3 request raised again on a soft or watchdog reset, can a request be set while its own flop is still pending (lost edges), and does the raster request survive while the 68000 has the level masked?

## Why it matters

A handler that does not clear its request is re-entered; a lost or duplicated level-3 request changes the BIOS's boot sequence. The Neo Geo CD does clear requests on acknowledge, so reusing its policy is a bug.

## What the references say

MAME holds a pending bit per level and clears it only on the 3C000C write, and sets the level-3 bit at machine start and not at reset (`mame@7713cf71:src/mame/snk/neogeo.cpp:797-815,1555-1559,1659-1671`). Geolith clears a request only on the same write on cartridge systems and raises level 3 only on a hard reset (`Geolith@b165a0df:src/geo_m68k.c:1123-1134,1339-1367`; `Geolith@b165a0df:src/geo.c:482-497`). FBNeo keeps an acknowledge mask, all-acknowledged at reset, and models no level-3 request (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:1846-1866,3853`). The Neo Geo CD contract differs (`crates/top-ngcd/src/irq.rs`). `consensus` on levels, vectors and the clear-by-write rule; `single-source` per emulator on the level-3 request.

## How it could be settled

A test ROM that does not acknowledge each source and counts re-entries, with the mask in each state; a ROM that checks pending levels immediately after reset, after a watchdog reset and after power-on.

## Current implementation choice

Autovector, request cleared only by the 3C000C write, level 3 raised once at power-on and not on soft or watchdog reset (MAME and Geolith).
