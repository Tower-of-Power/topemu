---
system: gba
component: "Which Advance-mode writes to DISPCNT bit 3 can be read back, and when can hardware enter GB compatibility"
question: "Which Advance-mode writes to DISPCNT bit 3 can be read back, and when can hardware enter GB compatibility?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2625 — Which Advance-mode writes to DISPCNT bit 3 can be read back, and when can hardware enter GB compatibility

- System: `gba`
- Component: PPU

## Question

Which Advance-mode writes to DISPCNT bit 3 can be read back, and when can hardware enter GB compatibility?

## Why it matters

Mode selection and register probes near boot.

## What the references say

GBATEK, gbatek.htm:779-798, lists bit 3 as read-only. NanoBoyAdvance, hw/ppu/registers.cc:23-43, stores it without changing the Advance display renderer. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep byte and halfword writes with an Advance test cartridge and compare readback and mode on retail units.

## Current implementation choice

Use stored readback in Advance mode and keep compatibility-mode selection at the system boundary.
