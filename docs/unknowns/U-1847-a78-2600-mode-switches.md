---
system: a7800
component: "Console switches seen by 2600 software"
question: "In 2600 mode, does SWCHB D3 carry the Pause button exactly as in 7800 mode, and do PB2/PB4 keep controlling the pin-6 supply?"
impact: low
filed_from: "[Atari 7800 I/O specification](../../crates/top-core/src/a7800/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1847 — Console switches seen by 2600 software

- System — `a7800`
- Impact — low
- Source keys and contract — Atari 7800 I/O specification (`crates/top-core/src/a7800/io.rs`, issue #588), M-A78 epic #535

## Question

In 2600 mode, does SWCHB D3 carry the Pause button exactly as in 7800 mode, and do PB2/PB4 keep controlling the pin-6 supply?

## Why it matters

2600 games treat D3 as Colour/B&W and some use PB2/PB4 as scratch bits, which could change the fire buttons of a ProLine pad.

## What the references say

The 7800 references share one port-B wiring for both modes; none states the 2600-mode behaviour separately.

## How it could be settled

Run a 2600 SWCHB/INPT viewer on a real 7800, holding Pause and writing PB2/PB4 as outputs.

## Current implementation choice

Same wiring in both modes: B&W only while Pause is held; PB2/PB4 select the button mode.
