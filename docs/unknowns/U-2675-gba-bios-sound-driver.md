---
system: gba
component: "GBA BIOS sound work area and private entry points"
question: "What are the stock driver’s complete layouts, side effects, callbacks, jump-list entries and fixed-point MIDI rounding?"
impact: medium
---
# U-2675 — GBA BIOS sound work area and private entry points

## Question

What are the stock driver’s complete layouts, side effects, callbacks, jump-list entries and fixed-point MIDI rounding?

## Why it matters

Some titles rely on firmware-driven music and software voices, which need more than the minimal profile.

## What the references say

GBATEK describes the public fields, DMA cadence and mode selectors. The private music player ABI and exact mix/rounding details lack qualification.

## How it could be settled

Run controlled waveforms and sentinel work areas against a real console, using public calls and comparing changed bytes, audio and DMA state.

## Current implementation choice

Implement bias and pitch. Use the silent compatibility profile for driver and private entry points.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
