---
system: a7800
component: "XM audio and IRQ"
question: "How loud are the XM chips, and is any interrupt connected?"
impact: medium
impact_note: "record a level test ROM on hardware."
filed_from: "[HSC and XM specification](../../crates/top-core/src/a7800/expansion.rs) (issue #594) on 2026-12-21"
---
# U-1853 — XM audio levels and interrupt wiring

- System: `a7800`
- Component: XM audio and IRQ
- Impact: **medium**

## Question

What are the POKEY and YM2151 levels against TIA, how are the YM2151 channels summed, and is any chip IRQ or CT output connected?

## Why it matters

Balance is audible in every XM title; an IRQ would change music driver timing.

## What the references say

- A7800@4dbf85ea `xm.cpp:105–111` sums both chips into one mono output at unit gain and wires no IRQ (`single-source`, low).
- MAME@492ba87b `xboard.cpp:119–129` does the same.

## How it could be settled

Record a level test ROM on hardware. Trace the IRQ pins on the board.

## Current implementation choice

Mono, unit gain for each chip before the board mix of issue #585; no IRQ.
