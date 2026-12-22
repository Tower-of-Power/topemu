---
system: a2600
component: "Paddles / TIA inputs"
question: "Are Stella's RC constants (1.8 kΩ, 68 nF, 50 Ω, 379-line trip) and the INPT4/5 latch power-on state correct on silicon?"
impact: medium
impact_note: "paddle position mapping and first-frame fire"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1451 — Paddle RC constants and INPT latch power-on state

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Are Stella's paddle RC constants — R0 = 1.8 kΩ series, C = 68 nF, dump resistance 50 Ω, supply 5 V, trip point defined as 379 scanlines at 1 MΩ — correct for real TIA hardware across chip revisions, and is the INPT4/5 latch's power-on held value (0 until a VBLANK D6=0 write) the hardware state?

## Why it matters

Paddle games time the charge in whole scanlines; a wrong trip point shifts every paddle position. A wrong latch power-on state flips the first frame's fire reading for guests that enable latching before clearing it.

## What the references say

Stella implements the constants above (AnalogReadout) and the latch initialisation in LatchedInput — single-source (Stella). Gopher2600 uses a different linear charge-counter model (resistance clamped 20–200 steps), which disagrees at the extremes; MAME delegates pot values to its TIA device without publishing constants. One Stella header comment also states the INPT comparator polarity opposite to its own code (code: D7=1 above threshold).

## How it could be settled

Hardware-lab test: a paddle test ROM (or logic-analyser capture of pin 5/9 against a known pot) sweeping dump durations and resistances on named TIA revisions; record crossing times in colour clocks and compare with 86,412·(R+1800)/1,001,800. Also capture INPT4 at power-on with VBLANK D6 written 1 before any 0.

## Current implementation choice

Adopt Stella's constants and latch behaviour meanwhile (§3 of io.rs), tagged single-source (Stella) so tests covering them are known to be agreement-with-Stella tests.
