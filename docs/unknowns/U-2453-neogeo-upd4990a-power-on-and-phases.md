---
system: neogeo
component: "uPD4990A power-on state and output phases"
question: "Is the phase of the 1 Hz and timing-pulse outputs tied to the free-running divider or restarted by a command, which timing pulse does a chip show after a batter..."
impact: medium
impact_note: "RTC seed contents and the timing of TP and 1 Hz edges"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2453 — uPD4990A power-on state and output phases

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/rtc.rs` quirks 5–7, issue #845, M-NG plan

## Question

Is the phase of the 1 Hz and timing-pulse outputs tied to the free-running divider or restarted by a command, which timing pulse does a chip show after a battery-backed power cycle, and what does a fresh chip (new battery) start with?

## Why it matters

The BIOS calendar test watches these outputs, and the sealed RTC seed (plan D8/D9) must hold whatever state the chip keeps across power cycles.

## What the references say

- MAME restarts the 1 Hz and TP square waves at the command strobe, starts with TP low and idle, and starts 64 Hz on register hold if TP was never set (`mame@7713cf71:src/devices/machine/upd1990a.cpp:74-114,254-265,352-375`).
- Geolith ties both outputs to its divider position and starts with 4,096 Hz selected, citing the BIOS calendar test (`Geolith@b165a0df:src/geo_rtc.c:183-237,452-506`).
- FBNeo keeps the phase of its own counter and starts with 64 Hz; its register hold resets TP to 64 Hz (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_upd4990a.cpp:29-65,166-182`).
- MAME's own time-set release treats the divider as free-running (`mame@7713cf71:src/devices/machine/upd1990a.cpp:136-151`), which conflicts with its restart of the outputs.

## How it could be settled

Logic-analyser capture of TP and DATA OUT on an MVS around TP and hold commands, and after a power cycle; the uPD4990A datasheet timing diagrams.

## Current implementation choice

MAME (board reference): outputs restart at the strobe. The whole chip state is part of the sealed RTC seed; default seed = MAME's start (registers zero, TP idle, divider phase 0) with the time from the frontend's seal.

Implemented (I-NG-MVS1, #881): restarted waves (TP, the interval wave and the 1 Hz output) are high for their first half-period, a calendar edge at tick `t` is visible to an access at `t`, the divider phase of the seed is in crystal ticks and places the counter seconds on the MVS grid, and a warm reset leaves the chip, its three input pin levels and its command register untouched. The seed is the whole chip state.
