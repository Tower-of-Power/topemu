---
system: jaguar
component: "ROM0 decode"
question: "Where does the fitted 128 KiB console ROM mirror on retail K and M boards?"
impact: medium
impact_note: "correct reset vectors and reads around the console ROM aperture."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2801 — Physical console ROM mirrors

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

Where does the fitted 128 KiB console ROM mirror on retail K and M boards?

## Why it matters

This affects correct reset vectors and reads around the console ROM aperture.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 9–11 describes the ROM0
reset repetition and configured window (official). MAME maps 128 KiB and [Virtual Jaguar
libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
exposes a wider address range (divergent implementations).

## How it could be settled

Capture ROM select and address strobes on K and M boards during normal reset and after
MEMCON1 configuration. Check address boundaries with ordinary reads.

## Current implementation choice

Use the system specification's known ROM region and reference aperture. Keep extra physical
aliases provisional.
