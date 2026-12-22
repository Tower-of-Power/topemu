---
system: gba
component: "GBA legacy-mode and GBP board handoff"
question: "Which writes and pin timings complete the legacy switch on AGB and AGS, and which GBP host/board signals differ from handhelds?"
impact: medium
---
# U-2672 — GBA legacy-mode and GBP board handoff

## Question

Which writes and pin timings complete the legacy switch on AGB and AGS, and which GBP host/board signals differ from handhelds?

## Why it matters

Legacy boots and GBP accessory support require the correct ownership and reset boundaries.

## What the references say

GBATEK documents the handheld mechanical switch and CGB I/O path. Nintendo’s GBP manual documents supported media and host setup. Neither provides an event trace for GBP.

## How it could be settled

Observe cartridge switch, WAITCNT and bus behavior on supported hardware and correlate against GBP host transactions.

## Current implementation choice

Use explicit board/media selection and documented GBA slot status. Keep native and legacy buses separate.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
