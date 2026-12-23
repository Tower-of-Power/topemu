---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "How long after power-on does the BupChip accept its first command, and does anything but a power cycle reset the board register or the microcontroller?"
impact: low
impact_note: "Only software that sends a command in the first moments after power-on can notice."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3725 — BupChip power-on delay and reset wiring

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **low**

## Question

How long after power-on does the BupChip accept its first command, and does anything but a power cycle reset the board register or the microcontroller?

## Why it matters

A command sent before the microcontroller has started would be lost on hardware and kept by our model. A reset of only one of the two sides would also change which write of a pair is taken.

## What the references say

- The mapper HDL has one reset input for the register, with the byte at 0 and the request line high (official: `souper.v` lines 250-264, `sublet.v` lines 256-268). It does not say what drives that input on the board.
- The author's help file gives the line as high after reset and no start-up time (official).
- The Pocket port reports that music plays on through a console Reset, on that port and on MiSTer (single-source, FPGA only). This agrees with a console Reset that is only an input to the program.

## How it could be settled

On a cartridge, send one Play command at increasing delays after power-on and record the audio pin. Trace the reset input of the mapper chip and of the microcontroller.

## Current implementation choice

[The implementation](../../crates/top-a7800/src/bupchip/mod.rs) is ready at power-on, and only a power cycle resets it.
