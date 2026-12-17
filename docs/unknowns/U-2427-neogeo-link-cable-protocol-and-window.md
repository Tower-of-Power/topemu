<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2427 — Link cable protocol and the 68000 window

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-core/src/neogeo/mvs.rs` quirks 24, 25 and 28, issue #974, M-NG plan

## Question

What does the communicator cable carry between two linked cartridges (conductors, levels, speed, framing, chain or point-to-point), and what is the full command and status protocol the 68000 uses with the cartridge's communications MCU through the bytes at `200000` and `200001`?

## Why it matters

Two-cabinet play cannot be built without the protocol. Single-cabinet play (the no-partner stub, U-2428) only needs the first two bytes of it.

## What the references say

- MAME describes the cable as a stereo headphone lead with a plug at each end, daisy-chained between cartridges, four MVS or two AES, with a report that an MVS and an AES can link (`mame@7713cf71:src/mame/snk/neogeo.cpp:2930-2941`). It says nothing about the signals.
- FBNeo's comments mark a status byte at `200000` and a result byte at `200001`, each with a question mark, and list command high nibbles `00`, `10`, `20`, `40`, `50`, `70`, `B0` and `C0` and above, with only three guessed meanings (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2766-2810`). Geolith repeats the two bytes, names FBNeo as its basis and says more research is required (`Geolith@b165a0df:src/geo_m68k.c:218-249`).
- No reference implements the MCU or the cable; MAME declares the MCU region and wires nothing (`mame@7713cf71:src/mame/snk/neogeo.cpp:3288-3295,11911-11912`).

## How it could be settled

A trace under the oracle of each game's accesses to `200000` and `200001` (reads, writes, program counter, frame) with link play enabled, from boot to the multi-play screen, and a disassembly of the routines that make them; a logic-analyser capture of two real cartridges on the cable; or a user-supplied MCU image run in a model of the part (U-2429).

## Current implementation choice

None for two cabinets. The no-partner stub (U-2428) answers the two bytes and ignores the commands.
