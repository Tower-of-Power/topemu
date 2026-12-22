---
system: jaguar
component: "Timing comparison"
question: "How closely do the fitted 68000 and contention costs agree across PAL and additional NTSC boards?"
impact: medium
impact_note: "portable timing validation across retail revisions."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2818 — NTSC and PAL bus timing calibration

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

How closely do the fitted 68000 and contention costs agree across PAL and additional NTSC
boards?

## Why it matters

This affects portable timing validation across retail revisions.

## What the references say

[Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
release notes v3.15.0, lines 3–45, records the single NTSC console fit. The v3.16.0 release
notes list subsequent model corrections (single-source).

## How it could be settled

Repeat identical isolated ROM and DRAM accesses and contended scenarios on PAL and another
NTSC board. Record system clock, waits and master grants.

## Current implementation choice

Use Atari's controller timings and priority ordering. Compare aggregate timing with the
optional fitted Virtual Jaguar mode.
