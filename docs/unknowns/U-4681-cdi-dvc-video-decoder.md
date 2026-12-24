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

No official register description was found. MAME at commit `6d6de13e5f38`,
`src/devices/video/mcd251.cpp`, has a working model with registers, a 45 kHz decoder clock, a 30 MHz
frame clock and an interrupt per event (reference behaviour, one witness). It was opened to locate
the evidence and has not been read in full.

## Current behaviour

Nothing is implemented.

## How to resolve

Read the reference model and write its register map in our own words in the header of the cartridge
module, with a confidence for each field. The driver's own accesses then confirm it.
