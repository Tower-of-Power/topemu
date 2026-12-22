---
system: neogeo
component: "LED displays and EL marquee"
question: "Do the display strobes act on the falling edge as MAME models, what do the digit decoders show for nibble values 10 to 15, what do the displays and the marquee..."
impact: low
impact_note: cabinet outputs shown by the frontend only
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2456 — LED displays and EL marquee

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `slots.rs` quirks 8 and 9, issue #845, M-NG plan

## Question

Do the display strobes act on the falling edge as MAME models, what do the digit decoders show for nibble values 10 to 15, what do the displays and the marquee show at power-on, and which displays exist on each board?

## Why it matters

The frontend shows credit displays and the marquee; they never affect the machine, so only presentation depends on this.

## What the references say

- MAME latches data at 380041, loads displays on a 1→0 change of strobe bits 3, 4 and 5 at 380031, complements the data, and maps nibbles 10–14 to decoder-specific shapes and 15 to blank (`mame@7713cf71:src/mame/snk/neogeo.cpp:976-999,1169-1216`).
- FBNeo stores the complemented data and leaves its strobe handling commented out (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2140-2165`). Geolith ignores both registers (`Geolith@b165a0df:src/geo_m68k.c:1021-1026`).

## How it could be settled

Photograph the displays of an MV-1 and an MV-2F while a test program writes each nibble value and each strobe pattern, including right after power-on.

## Current implementation choice

MAME's model; displays and lamps start at zero; outputs only, kept in mutable state.
