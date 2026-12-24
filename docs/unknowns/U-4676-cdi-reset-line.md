---
system: cdi
component: "CD-i Mono-I board"
question: "Which devices does the board's reset line reach, for how long does the SLAVE hold it, and does the RESET instruction drive the same line?"
impact: low
impact_note: "state of the devices after a software reset"
filed_from: "[CD-i machine](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4676 — Reach and length of the reset line

## Question

Which devices does the board's reset line reach, for how long does the SLAVE hold it, and does
the `RESET` instruction drive the same line?

## Why it matters

After a software reset the system ROM starts again. A device that keeps its state could raise an
interrupt or show a picture that a real player does not.

## What the references say

Philips, *SCC68070 Product specification*, April 1993, §5.6 (official), describes the reset pins
and the pulse of the `RESET` instruction, not the board. MAME at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) answers the SLAVE's reset
message with a reset of the whole machine (`src/mame/philips/cdislavehle.cpp:301-306`), which
also clears the DRAM of plane A (`src/mame/philips/cdi.cpp:204-217`). Its `RESET` instruction
reaches the devices on the processor's chip only (`src/devices/machine/scc68070.cpp:436-444`).

## Current behaviour

`Board::reset` resets every device, the SLAVE's messages included, and holds the processor for
128 clocks. DRAM and battery RAM keep their contents. The `RESET` instruction reaches the on-chip
devices only.

## How to resolve

Read the service-manual schematic of a Mono-I player; measure the pulse with a logic analyser.
