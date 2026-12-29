---
system: arcade
component: "DMA arbitration"
question: "What are the setup, pixel and CPU hold times for the two blitters?"
impact: high
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6462 — DMA arbitration

## Question

What are the setup, pixel and CPU hold times for the two blitters?

## Why it matters

Polling loops, partially visible blits and INT1 depend on the grant schedule.

## What the references say

Midway MK hardware study, lines 192–199,288–289 (single-source). The available timing estimate is 41 ns per output pixel.

## How it could be settled

Capture INT1, ROM strobes, VRAM strobes and CPU grants across many widths and modes.

## Current implementation choice

Charge 246 fifths of a master tick for each output position, including clipped positions. A zero-size command completes on the first beat. No extra GSP holds are established.
