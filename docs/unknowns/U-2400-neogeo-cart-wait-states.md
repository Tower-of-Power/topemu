---
system: neogeo
component: "Cartridge and card wait states"
question: "Which wait states do the ROMWAIT, PWAIT0, PWAIT1 and PDTACT cartridge lines add to 68000 accesses of the P ROM, the port window and the bank window, which jumper..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2400 — Cartridge and card wait states

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Which wait states do the ROMWAIT, PWAIT0, PWAIT1 and PDTACT cartridge lines add to 68000 accesses of the P ROM, the port window and the bank window, which jumper settings do real cartridges use, and how many cycles does a memory-card access cost?

## Why it matters

Cartridge-heavy code (the BIOS and any game that runs from ROM) runs a fixed fraction slower on real hardware. A core with the wrong count shifts every raster effect and every timing-sensitive routine by a constant factor per ROM fetch.

## What the references say

The connector table in MAME names the four wait lines (`mame@7713cf71:src/mame/snk/neogeo.cpp:407-410`) and the driver lists cartridge wait states as a known unmodelled issue (`mame@7713cf71:src/mame/snk/neogeo.cpp:32`). FBNeo has no wait model. Geolith calls a timeslice hook with 1 on cartridge ROM reads and on RAM and banked-window writes (`Geolith@b165a0df:src/geo_m68k.c:790-1250`); the hook adds the same amount to its total and remaining cycle counters, so its effect on reported cycles was not verified. MAME and Geolith both charge two cycles on a memory-card access (`mame@7713cf71:src/mame/snk/neogeo.cpp:1074,1086`; `Geolith@b165a0df:src/geo_m68k.c:892,966,1138,1238`). All of this is `single-source` per emulator, not measured.

## How it could be settled

A hardware test that runs a ROM-resident loop of known length with the cartridge jumpers in each setting and counts the period with the raster timer; or MAME-for-ai traces of the same loop. The per-cartridge jumper is a cartridge property (S-NG-CART).

## Current implementation choice

No cartridge wait states; two extra 68000 cycles for each memory-card access. The bus model keeps a per-region wait field so a measured table can be dropped in.
