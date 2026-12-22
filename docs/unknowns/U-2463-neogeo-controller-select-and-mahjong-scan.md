---
system: neogeo
component: "Controller select and the mahjong key scan"
question: "What does the mahjong panel return when several row-select bits are set or none, is the port byte ANDed with the edge player byte, what is the select register a..."
impact: low
impact_note: "mahjong titles on MVS and anything that writes unusual select values"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2463 — Controller select and the mahjong key scan

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirks 10, 13 and 16, issue #845, M-NG plan

## Question

What does the mahjong panel return when several row-select bits are set or none, is the port byte ANDed with the edge player byte, what is the select register at power-on, and does the panel have a select key?

## Why it matters

The BIOS and mahjong titles scan the panel row by row; a wrong combination rule or power-on value shows phantom keys.

## What the references say

- MAME ANDs every selected row, returns all ones with no row selected, ANDs the port with the edge byte and starts the select lines at zero (`mame@7713cf71:src/devices/bus/neogeo_ctrl/mahjong.cpp:21-61,122-161`; `mame@7713cf71:src/mame/snk/neogeo.cpp:899-946`).
- FBNeo reads a row only for select values 1, 2 and 4 and the joystick otherwise (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:160-178,4251-4276`). Geolith has no panel (`Geolith@b165a0df:src/geo_neo.c:153-161`).

## How it could be settled

Run a test program on an MVS with a mahjong panel that writes every select value and records 300000 with chosen keys held.

## Current implementation choice

MAME.
