---
system: nes
component: "Zapper"
question: "How do the sensor and trigger timings vary by gun, CRT and console revision?"
impact: high
impact_note: "light-gun detection windows"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1170 — NES Zapper optical decay and trigger timing

- System — `nes`
- Impact — high for light-gun timing
- Spec — [S-NES-PERIPH](../../crates/top-io/src/nes.rs), #849, M-NES epic #353

## Question

How do the sensor's onset and release times vary with aperture, colour,
phosphor and console region? How long does D4 remain high when the trigger
leaves half pull on release or full pull, and what re-arms each revision?

## Why it matters

Software samples light at particular raster positions and may use a falling
D4 edge to start target detection. The first and last active dots affect
which targets register on small patches near the edge of the screen.

## What the references say

[NESdev's Zapper page](https://www.nesdev.org/wiki/Zapper) reports 19–26 scanlines
of optical persistence for different grays and roughly 100 ms of trigger
release. [Trigger observations](https://forums.nesdev.org/viewtopic.php?t=23570)
describe the full-pull detent and release. These observations lack a
revision-by-revision same-clock calibration. The two emulator models give
different optical windows and both use a Boolean trigger (spec notes 2–3).

## How it could be settled

Record the canonical PPU raster, composite output and controller D3/D4 on a
shared timing trace for named NES and Famicom guns, CRTs and consoles. Repeat
with gray and colour patches of varying size and brightness, outside the
screen, and through a slow half pull, full pull, release and repeated pull.
Record the trigger contacts alongside D4 to separate the switch from the RC tail.

## Current implementation choice

Stage 2 uses the integer beam deadline and the nominal trigger release
deadline in notes 2–3. The timings are model parameters pending captures.
