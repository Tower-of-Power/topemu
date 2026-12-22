---
system: neogeo
component: "Pop 'n Bounce dial"
question: "Which select bits switch each player byte between the dial counter and the joystick, which way does the counter move, and on which bit does the game read the bu..."
impact: low
impact_note: "Pop 'n Bounce only"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2464 — Pop 'n Bounce dial

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirk 19, issue #845, M-NG plan

## Question

Which select bits switch each player byte between the dial counter and the joystick, which way does the counter move, and on which bit does the game read the button in dial mode?

## Why it matters

The game cannot be played with the dial when the select decode or the direction is wrong.

## What the references say

- MAME switches both player bytes on select bit 0 and wires button 1 to bits 4 and 7 (`mame@7713cf71:src/devices/bus/neogeo_ctrl/dial.cpp:19-48,96-126`).
- FBNeo switches the P1 byte on select bits 2..0 being zero and the P2 byte on bits 5..3, and decreases its counters (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2019-2031,4251-4276,4769-4780`). Geolith has no dial.

## How it could be settled

Trace the game's reads of 300000 and 340000 and its writes to 380001 under the oracle; read the cabinet wiring.

## Current implementation choice

MAME.
