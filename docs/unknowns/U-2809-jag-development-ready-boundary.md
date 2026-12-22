---
system: jag
component: executable loading
question: "At which PC has each development boot ROM finished its setup?"
impact: medium
impact_note: development uploads only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2809 — Development-ready boundary of the boot ROMs

- System — `jag`
- Impact — medium
- Source keys and contract — [sideload module](../../crates/top-core/src/jag/sideload.rs), [ADR-0035](../adr/0035-atari-jaguar-family.md), M-JAG epic #523

## Question

At which 68000 PC has each development boot ROM (Stubulator '93 and '94, a user-supplied open ROM) finished its setup, so that an upload can replace its execution?

## Why it matters

Entering too early skips video, GPU or interrupt setup the program relies on, and a PC the ROM never reaches leaves the program unloaded.

## What the references say

ADR-0035 requires a PC qualified against the exact ROM hash. No document in the repository gives one.

## How it could be settled

Trace each stock ROM from reset to its idle wait for the host, and record the PC with the ROM hash.

## Current implementation choice

No ROM has a built-in row. The launch declares the PC (`--sideload-ready`) on a development row, and it is part of the machine identity. Retail ROMs are refused.
