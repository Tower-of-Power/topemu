<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2428 — Link games without a partner

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-core/src/neogeo/mvs.rs` quirk 26, issue #974, M-NG plan

## Question

What does the real communications MCU return on `200000` and `200001` when nothing is on the cable, and do League Bowling and Thrash Rally poll the same two bytes as Riding Hero?

## Why it matters

On the AES, which has no DIP switches, the game always talks to the MCU. Without an answer Riding Hero runs in slow motion, so every single-cabinet AES profile of the three titles depends on this. A stub that is right for Riding Hero and wrong for the other two would stall them.

## What the references say

- MAME's AES driver says Riding Hero runs in slow motion because the MCU is not emulated, and that enabling link play on the MVS (switch 6) gives the same slow motion (`mame@7713cf71:src/mame/snk/neogeo.cpp:544-548`).
- FBNeo makes Riding Hero run correctly by flipping bit 3 of the value read from `200000`, returning 0 from `200001` and ignoring writes, and notes that returning `80` from the second byte "gives us more" (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2766-2785`). It installs this for Riding Hero only (`d_neogeo.cpp:2829-2845,2877-2885`; League Bowling and Thrash Rally use the plain initialiser at `3442-3452` and `11902-11912`).
- Geolith applies the same stub to the three NGH numbers 006, 019 and 038 (`Geolith@b165a0df:src/geo_neo.c:142-147`, `src/geo_m68k.c:226-236`) and starts the flipped value from the reset state of a shared cartridge register.

## How it could be settled

The same oracle trace as U-2427 run on each of the three games with and without the stub, checking whether and where each game waits on the status bit or the result byte, and what a game does when the second byte returns `80`.

## Current implementation choice

The FBNeo stub on all three titles, tagged `single-source (FBNeo)`; the test that covers it says so.
