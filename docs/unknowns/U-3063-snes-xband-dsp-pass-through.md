---
system: snes
component: "XBAND DSP pass-through"
question: "Which child DSP signals and effects survive pass-through, including across mode changes?"
impact: high
impact_note: "Super Mario Kart needs working DSP-1 family hardware through the stack"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3063 — Which XBAND cycle qualifications affect the game DSP?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — Super Mario Kart needs working DSP-1 family hardware through the stack.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Standalone DSP-1 board maps from Mesen2, Fullsnes, ares and MAME. Forward unclaimed game-owned cycles through the child mapper.

## Question

Does the SNES XBAND suppress any control signal used by the game DSP during probe, bypass, exception or transition cycles, especially when an internal window overlaps?

## Why it matters

Forwarding only game ROM can identify Super Mario Kart but loses DSP data/status and SRAM. Treating every cycle as a child access can duplicate DSP side effects.

## What the references say

The patent (official design) routes cartridge bus cycles to the selected game and explicitly allows cartridges with RAM and processing elements. Standalone maps agree on the original HiROM DSP-1 aperture, and catalogue rows distinguish some DSP-1 and DSP-1B boards. They do not measure arbitration through the stacked connector.

## How it could be settled

Capture matching synthetic DSP data and status transactions with the board directly inserted and through XBAND. Compare chip select, read/write strobes and data for both bank aliases, then test an overlapping XBAND overlay. Use verified firmware for the selected DSP revision.

## Current implementation choice

Stage 1 only. Preserve standalone DSP behavior for forwarded cycles and bind its verified program and data ROMs as separate roles.
