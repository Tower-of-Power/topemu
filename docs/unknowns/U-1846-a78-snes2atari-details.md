---
system: a7800
component: "SNES2Atari left jack, data polarity and detection"
question: "Which bits and INPT register does the adapter use on the left jack, is the data line uninverted, and does the documented presence test read the 17th sample as described?"
impact: low
filed_from: "[Atari 7800 I/O specification](../../crates/top-core/src/a7800/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1846 — SNES2Atari left jack, data polarity and detection

- System — `a7800`
- Impact — low
- Source keys and contract — Atari 7800 I/O specification (`crates/top-core/src/a7800/io.rs`, issue #588), M-A78 epic #535

## Question

Which bits and INPT register does the adapter use on the left jack, is the data line uninverted, and does the documented presence test read the 17th sample as described?

## Why it matters

Homebrew with SNES pad support probes for the adapter at start-up and would misdetect the controller.

## What the references say

Only the 7800 Development Wiki describes the adapter, for the right jack, with a driver whose comments are not fully consistent about detection polarity. No emulator reference implements it.

## How it could be settled

Run the wiki's test ROM on a real console with the adapter in each jack; meter the data line through the cable.

## Current implementation choice

Left jack by symmetry (D4 clock, D5 latch, INPT4); INPT D7 equals the pad's data level; 0 from the 17th position.
