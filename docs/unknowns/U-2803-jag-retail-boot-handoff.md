---
system: jag
component: "Firmware handoff"
question: "How do stock K and M console ROMs differ in startup timing and register state at normal cartridge handoff?"
impact: medium
impact_note: "stable reset-to-game timing across retail board profiles."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2803 — Retail startup timing and handoff state

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

How do stock K and M console ROMs differ in startup timing and register state at normal
cartridge handoff?

## Why it matters

This affects stable reset-to-game timing across retail board profiles.

## What the references say

The board specification records expected boot milestones and identifies [Virtual Jaguar
libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
as the single-source comparator for handoff residue.

The [hand-over specification](../specs/jag/cartridge-handoff.md) now lists the
register state of both ROMs in both regions, observed in that emulator. What is left here is
the timing, and a check of the state on a console.

## How it could be settled

Compare stock K and M in each region with the same known-good retail cartridge. Record
video, audio, first game fetch and documented device register state at handoff.

## Current implementation choice

Run each profile's stock firmware and use its observed effects at handoff.
