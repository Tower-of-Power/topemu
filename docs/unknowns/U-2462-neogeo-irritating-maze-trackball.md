---
system: neogeo
component: "Irritating Maze trackball and outputs"
question: "What width, direction and wrap do the trackball position counters have, which select values return X, Y or the joystick, and what do the 16 serial outputs drive..."
impact: low
impact_note: "The Irritating Maze only"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2462 — Irritating Maze trackball and outputs

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirk 17, issue #845, M-NG plan

## Question

What width, direction and wrap do the trackball position counters have, which select values return X, Y or the joystick, and what do the 16 serial outputs drive?

## Why it matters

The game is unplayable with a wrong axis direction, and its cabinet outputs (air jets) are part of the experience.

## What the references say

- MAME returns X for select bit 0 = 0 and Y for 1, reverses both axes and models a 16-bit serial output register on the header lines (`mame@7713cf71:src/devices/bus/neogeo_ctrl/irrmaze.cpp:20-37,87-126`).
- Geolith reads X and Y the same way with decreasing counters and no outputs (`Geolith@b165a0df:libretro/libretro.c:553-597`).
- FBNeo reads X only for select value 0, Y for 1 and the joystick otherwise, with increasing counters; a comment says the game drives air jets (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:160-178,4251-4276,4782-4799`).

## How it could be settled

Trace the game reading the trackball under the oracle and compare with the cabinet's trackball direction; read the MV-1B header and the cabinet I/O board wiring.

## Current implementation choice

MAME.
