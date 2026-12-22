---
system: neogeo
component: "Z80 bank select decode"
question: "Which Z80 I/O addresses select a bank (ports $08..$0B only, or also their mirrors at $18..$1B and above), do the bits above the window width matter, and in which cycle..."
impact: low
impact_note: "Only `$08..$0B` read ports select banks"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2417 — Z80 bank select decode

- System — `neogeo`
- Impact — low
- Source keys and contract — z80_banking.rs quirks 1, 3, 7, 11; S-NG-CART #840, M-NG epic

## Question

Which Z80 I/O addresses select a bank (ports $08..$0B only, or also their mirrors at $18..$1B and above), do the bits above the window width matter, and in which cycle does the new bank take effect?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME ignores bits 4 to 7 of the low port byte for these reads, so `$18..$1B` also select. Geolith and FBNeo decode the whole low byte and select only on `$08..$0B`. MAME writes NMI enable only at `$08`; Geolith also accepts `$09..$0B`. The cycle of the switch is not modelled in any reference we read.

## How it could be settled

A Z80 test that reads `$18..$1B` with a known high byte and then reads a window. Cycle timing needs a logic capture.

## Current implementation choice

Only `$08..$0B` read ports select banks. The bank takes effect at the next fetch after the I/O read completes.
