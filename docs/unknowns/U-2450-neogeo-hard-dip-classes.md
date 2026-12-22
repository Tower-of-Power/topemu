---
system: neogeo
component: "Hard DIP classes and BIOS sampling"
question: "Which of the eight MVS DIP switches does each BIOS sample only at boot and which does it read while a game runs, what exactly does the freeze switch do, and doe..."
impact: medium
impact_note: "frontend DIP changes and movie validity on MVS"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2450 — Hard DIP classes and BIOS sampling

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirks 1–3 and the DIP table, issue #845, M-NG plan

## Question

Which of the eight MVS DIP switches does each BIOS sample only at boot and which does it read while a game runs, what exactly does the freeze switch do, and does any board latch a switch?

## Why it matters

Plan D8 classifies every switch as a live input or a boot input. A wrong class either lets a movie change a switch the BIOS never rereads (a silent no-op) or forces a reset for a switch the BIOS polls.

## What the references say

- All three emulators read the switches on every access and latch nothing (`mame@7713cf71:src/mame/snk/neogeo.cpp:899-927,1814-1837`; `Geolith@b165a0df:src/geo_m68k.c:812-823`; `FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:1988-2017`).
- Names agree on bit positions and differ on meaning: MAME calls bit 1 the cabinet (normal or versus) and its `kizuna4p` set uses it for the player count; Geolith calls it one or two chutes; FBNeo calls it the coin chute count and reads bits 3..5 as one 3-bit link setting (`mame@7713cf71:src/mame/snk/neogeo.cpp:1814-1837,2999-3006`; `Geolith@b165a0df:src/geo_m68k.c:812-823`; `FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:807-841`).
- The neogeodev wiki (single-source) describes switch 1 as a boot-time check and switch 8 as a software pause done by the system ROM; it says nothing about when the others are read.

## How it could be settled

A CPU trace of each MVS BIOS (oracle, I-NG-MVS1) logging reads of 300001 at boot, in attract mode, during play and in the service menu; then a run with each switch toggled mid-game.

## Current implementation choice

All eight switches are one timestamped level input in the core. Freeze (bit 7) and free play (bit 6) are live; the others are boot inputs, changed by the frontend only with a reset.

Implemented (I-NG-MVS1, #881): `Input::Dips` changes only bits 7 and 6 live; a boot-class bit that differs from the boot byte is refused at submit and in a restored queue. The boot-class bits and the board wiring are part of the machine identity; the full boot byte is a boot input sealed with the movie header.
