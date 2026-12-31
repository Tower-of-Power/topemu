---
system: arcade
component: "NAOMI motherboard, SH-4 port A"
question: "What does the NAOMI motherboard put on the pins of SH-4 port A besides the serial EEPROM?"
impact: medium
impact_note: "Which EEPROM type and which video mode the firmware detects"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5845 — NAOMI SH-4 port A pins

## Question

Port A of the main SH-4 has the serial EEPROM of the motherboard: clock, data
in and chip select on pins 2, 3 and 5, and the data output of the 93C46 on
pin 4. What level does the board put on the other pins?

1. Pin 0 tells the type of the EEPROM. Is it a strap on the board?
2. Pins 9 and 8 give the type of the video cable on a Dreamcast. Are they
   connected to anything here?
3. Do the remaining pins have a pull-down, or does the pull-up of the SH-4
   hold them high?

## Why it matters

A program that finds the wrong EEPROM type talks to a part that is not there.
Code that comes from the Dreamcast library can take a video mode from pins 9
and 8, and the monitor switch of the cabinet is on the MIE and not here.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 1221–1239]: with a 93C46, a read of the port returns the data output of the
part on bit 4 and 0 on all other bits. Bit 0 is the type of the part: 0 for a
93C46 and 1 for an X76F100. The monitor switch does not take part, so bits 9
and 8 are 0 in both modes. The Flycast revision of the pinned references
(`core/hw/naomi/naomi.cpp`) also uses bit 0 for the type and bit 4 for the data
output.

The SH7750 manual (chapter 18, `official`) says that an input that nothing
drives is high while its pull-up is on. After a reset all pull-ups are on. So
a pin that is really not connected would read 1, and the 0 of the references
is either a level from the board or a simplification.

## How it could be settled

Measure pins 0, 8 and 9 of the SH-4 port on a motherboard with a 93C46, with
the monitor switch in both positions. Or run the firmware with each value and
compare the EEPROM type and the video mode that it selects.

## Current implementation choice

Every input except the data output of the 93C46 reads 0, in both positions of
the monitor switch. The monitor switch goes only to the MIE.
