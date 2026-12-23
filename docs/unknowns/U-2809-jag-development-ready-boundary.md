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

At which 68000 PC has a development boot ROM other than the two Stubulator ROMs (a user-supplied open ROM, for example) finished its setup, so that an upload can replace its execution? Are the two Stubulator PCs right on hardware?

## Why it matters

Entering too early skips video, GPU or interrupt setup the program relies on, and a PC the ROM never reaches leaves the program unloaded.

## What the references say

ADR-0035 requires a PC qualified against the exact ROM hash. No document gives one. The PCs of Stubulator '93 and '94 were read from a disassembly of each dump and confirmed by running it in this emulator; the sideload module lists them by SHA-1.

## How it could be settled

Trace the ROM from reset to its idle wait for the host, and record the PC with the ROM hash. For the Stubulator ROMs, compare the machine state at that PC with a console waiting for its host.

## Current implementation choice

The two Stubulator ROMs have a built-in row, which a library launch uses. For any other development ROM the launch declares the PC (`--sideload-ready`). The PC is part of the machine identity. Retail ROMs are refused.
