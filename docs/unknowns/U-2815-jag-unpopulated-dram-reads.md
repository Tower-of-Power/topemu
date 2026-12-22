---
system: jaguar
component: "DRAM aperture"
question: "Do reads in the unpopulated DRAM aperture float, alias or terminate differently by master on a retail Jaguar?"
impact: medium
impact_note: "guest behavior outside fitted memory."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2815 — Unpopulated DRAM reads and acknowledgements

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

Do reads in the unpopulated DRAM aperture float, alias or terminate differently by master on
a retail Jaguar?

## Why it matters

This affects guest behavior outside fitted memory.

## What the references say

[Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
gives 68000 all-ones reads and coprocessor read mirrors with discarded writes. The pinned
MAME driver mirrors both reads and writes (divergent implementations).

## How it could be settled

Drive known values, then probe the unpopulated aperture from each master. Record data and
whether the memory controller acknowledges.

## Current implementation choice

Follow the pinned Virtual Jaguar behavior until measured. U-2800 covers the broader board-
level open-bus issue.
