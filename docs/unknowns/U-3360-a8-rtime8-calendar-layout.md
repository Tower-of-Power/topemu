---
system: a8
component: R-Time 8
question: "Which BCD registers and weekday encoding does R-Time 8 use, and what happens on mixed-direction or boundary strobes?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1835)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3360 — R-Time 8 calendar layout and nibble boundaries

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

What is the exact order of the calendar fields and how do first and
second data strobes interact with the live clock and downstream /CCTL?

## Why it matters

Guest software may read just one calendar field, use date rollover, or
interleave reads and writes across one byte transfer.

## What the references say

The cartridge spec, note 10, records the three-phase nibble protocol and
live registers 0–6 (single-source, Altirra). It leaves their ordering,
weekday numbering and mixed-direction transfers open. U-3356 tracks
writable clock registers and update status.

## How it could be settled

Set a distinctive calendar date, sample the sixteen locations, repeat
near a second boundary and record downstream control strobes on a stacked
cartridge.

## Current implementation choice

Use BCD seconds, minutes, hours, weekday (Sunday = 1), day, month, and
two-digit year, in that order. The launch seed counts Gregorian seconds
from 2000-01-01. Read each nibble from live calendar time at its own
strobe. Scratch bytes start at zero and the high write half starts at
zero for each address selection. The clock owns its eight mirrored
addresses and passes other control strobes to the downstream slot.
