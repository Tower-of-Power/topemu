---
system: jag
component: "Tom and Jerry reset"
question: "What do OLP, OBF, OB, HC, VC, ASICTRL, ASICLK and the serial input pins hold after reset?"
impact: low
impact_note: "reads before the program or the console ROM writes the register"
filed_from: "[OP and video specification](../../crates/top-tom/src/op.rs) and [Jerry specification](../../crates/top-jerry/src/lib.rs) (issue #1919)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3700 — Jaguar registers without a recorded reset value

## Question

What do these hold after a power-on or a console reset?

- Tom: the list pointer OLP, the branch flag OBF, the object latch OB0–3 and
  the beam counters HC and VC.
- Jerry: the UART control and baud registers ASICTRL and ASICLK, and the
  levels of the I²S clock, word-select and data inputs with nothing connected.

## Why it matters

A program can read OB, HC, VC, ASISTAT, ASICLK and SSTAT before writing any of
them. A display start before the first OLP write begins at the reset pointer.

## What the references say

The OP and Jerry specifications give no reset value for these registers. They
do give one for CLK1–3, and U-2851 covers SCLK and SMODE. The references have
not been searched again for this question.

## How it could be settled

First check the reset code of the reference emulators and the Technical
Reference Manual in a research session. Then read the registers from the first
instructions of a console ROM replacement, after both a cold start and a reset.

## Current implementation choice

All of them reset to zero. The first beam sample is therefore tick 0 of
halfline 0, OLP zero ends a pass at once as a null cursor, and ASISTAT shows an
empty holding register with every enable clear. The input pins stay low until
the board publishes a sample.
