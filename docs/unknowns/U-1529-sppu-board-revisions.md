---
system: snes
component: "S-PPU1/S-PPU2"
question: "Which named boards differ in digital output after blanking or mid-line brightness changes, and what effect does SETINI.7 have with the external video pins connected?"
impact: low
impact_note: "revision-specific output and diagnostics."
---
# U-1529 — S-PPU revisions, 1CHIP artifacts and external sync

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

Which named boards differ in digital output after blanking or mid-line brightness changes, and what effect does SETINI.7 have with the external video pins connected?

## Why it matters

A version nibble alone cannot select a board model. Revision-specific raster artifacts could affect the interpretation of captured fixtures.

## What the references say

[SNESdev](https://snes.nesdev.org/wiki/Version_differences) lists revision and 1CHIP differences. A [Japanese 1CHIP report](https://forums.nesdev.org/viewtopic.php?t=19441) reads the same 1/3 PPU nibbles as the Mesen2 baseline. [Hardware captures](https://sd2snes.de/blog/archives/75) show a difference in analog edges, and [RetroRGB](https://retrorgb.com/snes1chip.html) documents level differences. Mesen2 decodes the other SETINI controls without an external-sync implementation (`Core/SNES/SnesPpu.cpp:2252–2269`).

## How it could be settled

For each named board record chip markings, register readback and RGB/sync while sweeping blank/brightness writes with identical digital patterns. Separately exercise SETINI.7 with calibrated external video to identify observable effects.

## Current implementation choice

Stage 1 has no logic. Only the evidenced revision and capture rows enter the spec. Board names and RGB behavior stay distinct from arbitrary PPU revision settings.
