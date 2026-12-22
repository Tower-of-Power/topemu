---
system: nes
component: "Arkanoid Vaus"
question: "How do conversion latency, the ninth bit and trim range vary by revision?"
impact: medium
impact_note: raw paddle reads
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1172 — Arkanoid Vaus conversion and calibration

- System — `nes`
- Impact — medium for raw controller diagnostics and rapid polls
- Spec — [S-NES-PERIPH](../../crates/top-io/src/nes.rs), #849, M-NES epic #353

## Question

How do conversion latency, the repeated ninth bit and the calibration range
vary between NES and Famicom Vaus revisions, especially with prolonged OUT0
high or a second strobe before conversion completes?

## Why it matters

Games generally use eight position bits. Diagnostic software can observe
finer position data or a stale report, and unusual strobe timing can move
the reported position.

## What the references say

[NESTECH](https://www.nesdev.org/wiki/Nestech.txt#Paddles) gives a sampled
decoded range of 98–242. An [NES Vaus teardown](https://forums.nesdev.org/viewtopic.php?t=14032)
reports a trim potentiometer, OUT0-dependent conversion and a repeated
ninth bit. Pinned Mesen2 clamps to `$54..=$F4`, latches on falling OUT0
and returns one after the first eight clocks (spec note 6).

## How it could be settled

Log OUT0, /OE and more than nine position bits for named NES and Famicom
models at both end stops and several trim settings. Sweep time to the first
read and strobe width, then try closely spaced conversions.

## Current implementation choice

Use the pinned reference's eight-bit contract and clamp in note 6.
