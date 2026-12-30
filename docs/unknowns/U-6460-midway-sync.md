---
system: arcade
component: "Raster sync"
question: "Does Wolf hardware produce exactly 506 by 289 dots at 8 MHz?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6460 — Raster sync

## Question

Does Wolf hardware produce exactly 506 by 289 dots at 8 MHz?

## Why it matters

Audio and video phase diverge over a long recording if the nominal clock is wrong.

## What the references say

Midway MK hardware study, lines 133–138 (consensus and hw-measured). The study gives nominal totals by consensus. A Wolf pin survey reports 54.5 Hz.

## How it could be settled

Count dot clocks and lines between sync edges over a calibrated second.

## Current implementation choice

Use the programmed GSP totals and a 150-tick dot. The nominal frame is 21,935,100 ticks.
