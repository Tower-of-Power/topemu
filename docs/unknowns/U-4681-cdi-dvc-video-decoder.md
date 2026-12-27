---
system: cdi
component: "MCD251 video decoder"
question: "What are the registers, commands, status and interrupts of the MCD251 as the cartridge's driver uses them?"
impact: high
impact_note: "all full-motion video"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4681 — Registers of the MCD251 video decoder

## Question

What are the registers, commands, status and interrupts of the MCD251 as the cartridge's driver uses
them?

## Why it matters

The driver in the cartridge ROM starts the decoder, feeds it a system stream and waits for its
status. Without the register model no picture appears.

## What the references say

The addresses and names are known: Motorola's summary of the MCD251 lists 25 registers, and that of
the MCD270 lists the control group at the addresses where two emulators and driver traces have it. The
register map with a mark for each field is in [the cartridge specification](../../crates/top-cdi/src/dvc.rs).

Still open, because the bits are only known from MAME and CDi_MiSTer, which are one witness:

1. the bits of the decoder command (`0x088`) and of the input command (`0x08C`);
2. what sets the flags RFB, OVF, DCL, ERDD and ERDV;
3. the slow-motion factor: MAME multiplies by the value, CDi_MiSTer documents the value plus one;
4. video command bit 5: MAME shows the picture, CDi_MiSTer does nothing;
5. the countdown at `0x0AC`: MAME returns what was written, CDi_MiSTer counts it down per field.
6. the phase of the sync interrupt relative to the blanking interval, and which flags
   a byte access to the status register clears.

## Current behaviour

The video interrupt registers and vertical blank input follow the single-source
contract in [quirk 6](../../crates/top-cdi/src/dvc.rs). The board supplies one event at
the start of each MCD212 retrace. A byte read of either half of the status word
clears the whole word. The video timer also supplies the audio poll
([U-4683](U-4683-cdi-dvc-buffering.md)). The other decoder events and commands remain open.

## How to resolve

The complete data sheet, MCD251/D, which the summary names. Without it, the accesses of the cartridge
ROM in a trace, and test programs on a real player for points 3 to 6.
