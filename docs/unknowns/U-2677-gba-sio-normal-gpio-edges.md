---
system: gba
component: "GBA Normal and GPIO exact line edges"
question: "What are the first Normal edge relative to the MMIO write, the GPIO synchronization delay, and active mode/data write behavior?"
impact: medium
---
# U-2677 — GBA Normal and GPIO exact line edges

## Question

What are the first Normal edge relative to the MMIO write, the GPIO synchronization delay, and active mode/data write behavior?

## Why it matters

Third-party accessories can depend on live pin polling or exact edge order.

## What the references say

GBATEK and Stair describe edge order. The mGBA suite measures completion through software. The NanoBoyAdvance timer establishes a completion baseline, not pin phases.

## How it could be settled

Capture SC and SO relative to a timed GBA store and independently drive SI while toggling RCNT direction and mode.

## Current implementation choice

Use half-bit phases and timestamped GPIO transitions. Leave unsupported active writes and contention in the transport qualification matrix.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
