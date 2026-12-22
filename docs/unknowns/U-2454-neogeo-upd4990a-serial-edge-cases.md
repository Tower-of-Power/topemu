---
system: neogeo
component: "uPD4990A serial edge cases, interval and test modes"
question: "What happens when one write raises CLK and STB together, does CLK shift while STB is high, does the chip answer at 3800D1, and how do the interval commands (12–..."
impact: low
impact_note: "software that drives the chip outside the BIOS pattern"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2454 — uPD4990A serial edge cases, interval and test modes

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `rtc.rs` quirks 2, 8 and 9, issue #845, M-NG plan

## Question

What happens when one write raises CLK and STB together, does CLK shift while STB is high, does the chip answer at 3800D1, and how do the interval commands (12–14) and the test command (15) behave?

## Why it matters

Homebrew, diagnostics and the BIOS calendar test can hit these paths; the three references disagree on each.

## What the references say

- MAME shifts on every rising CLK and applies data, clock and strobe in that order; it leaves commands 12–14 as no-ops and models test mode at 8,192 Hz, calling it untested (`mame@7713cf71:src/mame/snk/neogeo.cpp:957-961`; `mame@7713cf71:src/devices/machine/upd1990a.cpp:377-397,412-452`).
- Geolith executes the strobe first and shifts only while STB is low; it models 12–14 with a 64 Hz interval counter and ignores test mode (`Geolith@b165a0df:src/geo_rtc.c:253-408`).
- FBNeo does the same as Geolith for CLK and STB, models 12–14 differently (13 does not reset the counter, the interval starts low), ignores test mode, and also passes writes at 3800D1 to the chip (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_upd4990a.cpp:166-287`; `FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2191-2195`).

## How it could be settled

The uPD4990A datasheet for the serial timing and modes 12–15; a test ROM that issues each case on an MVS and records DATA OUT and TP.

## Current implementation choice

MAME for the CLK/STB order, codes 8–11 and test mode; Geolith for codes 12–14; only 380051 reaches the chip.

Implemented (I-NG-MVS1, #881): invalid time-set fields load as their minimum, a day above the month length wraps at the next carry, code 12 forces TP high until the interval wave's next falling edge, code 13 restarts the selected interval, code 14 freezes TP, any strobe other than code 15 leaves test mode, and test mode counts every 187,500 grid units and reads DATA OUT as 1. The time-set release waits for the 64th 64 Hz boundary strictly after the strobe.
