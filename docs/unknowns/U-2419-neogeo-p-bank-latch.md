---
system: neogeo
component: "P bank latch reset and write lane"
question: "Does a hardware reset clear the P bank latch, and which data bits and byte lane does the latch decode (even-address byte writes included)?"
impact: low
impact_note: "A write of any width latches `value & 7`; bank 0 (or the base of a 1 MiB P) at power-on; the latch keeps its value on soft reset"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2419 — P bank latch reset and write lane

- System — `neogeo`
- Impact — low
- Source keys and contract — mod.rs quirks 3, 6; S-NG-CART #840, M-NG epic

## Question

Does a hardware reset clear the P bank latch, and which data bits and byte lane does the latch decode (even-address byte writes included)?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME takes the 16-bit data and uses its low three bits with no lane information. Geolith and FBNeo take a byte written at any address in `$2FFFF0..$2FFFFF`. Whether a reset clears the latch is not stated by any reference.

## How it could be settled

A fixture that writes the latch with byte and word writes at even and odd addresses and reads back, on hardware or on a trusted PROG board model.

## Current implementation choice

A write of any width latches `value & 7`; bank 0 (or the base of a 1 MiB P) at power-on; the latch keeps its value on reset (MAME; Geolith and `FBNeo` re-initialise it, see the module header, quirk 3).
