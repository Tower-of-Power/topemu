---
system: gba
component: "Stock GBA handoff and exception state"
question: "What are the per-board CPU bank, I/O, BIOS read latch, and raster phase immediately at cartridge entry? How do unexpected exceptions behave on retail firmware?"
impact: medium
---
# U-2670 — Stock GBA handoff and exception state

## Question

What are the per-board CPU bank, I/O, BIOS read latch, and raster phase immediately at cartridge entry? How do unexpected exceptions behave on retail firmware, and which Thumb fetch updates the BIOS read latch before exit?

## Why it matters

Software can sample the first scanline or a BIOS latch before setting up the machine.

## What the references say

The firmware header cites GBATEK and the NanoBoyAdvance and mGBA skip models. They agree on the game-facing stacks but use different video times and POSTFLG initialization.

## How it could be settled

Capture a GBA program’s first register and I/O snapshot on AGB, AGS, OXY and GBP. Measure exception behavior in a separate recovery-safe run.

## Current implementation choice

Use the architectural entry and open exception policy from the spec, with the NanoBoyAdvance event phase.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
