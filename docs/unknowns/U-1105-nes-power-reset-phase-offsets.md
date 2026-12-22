---
system: nes
component: "NES CPU/APU/PPU startup phases"
question: "What are the joint CPU/PPU oscillator alignment, get/put phase, APU sequencer position and reset release offsets on each board, including recent power-off and CPU-only reset?"
impact: medium
impact_note: "Early PPU writes, first-frame NMI and DMA timing can distinguish these startup states."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1105 — NES CPU/APU/PPU startup phases

- System — `nes`
- Impact — medium
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

What are the joint CPU/PPU oscillator alignment, get/put phase, APU sequencer position and reset release offsets on each board, including recent power-off and CPU-only reset?

## Why it matters

Early PPU writes, first-frame NMI and DMA timing can distinguish these startup states.

## What the references say

NESdev's warm-up and reset measurements [19] cover representative Nintendo hardware. Mesen2 [5][19] offers a fixed CPU/PPU offset and uses a fixed get/put convention with simulated startup clocks. The sources do not settle the distribution of observable starting phases across boards or short off/on intervals.

## How it could be settled

Capture master, CPU and video timing at repeated cold starts and warm resets across identified boards. Record the first instruction fetch, first permitted PPU writes, first frame IRQ, and phase of first DMA halt.

## Current implementation choice

Use deterministic recorded phase and RAM initializers, preserve the running PPU on CPU-only reset and apply the measured RP2A03G baseline where no more specific boot fixture is selected.
