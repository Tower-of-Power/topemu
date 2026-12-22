---
system: neogeo
component: "Z80 bank reset value"
question: "Do the four NEO-ZMC bank registers start at zero on hardware, or does the Z80 see a linear M1 image at reset?"
impact: low
impact_note: "The linear start, as in all three references"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2416 — Z80 bank reset value

- System — `neogeo`
- Impact — low
- Source keys and contract — z80_banking.rs quirk 4; S-NG-CART #840, M-NG epic

## Question

Do the four NEO-ZMC bank registers start at zero on hardware, or does the Z80 see a linear M1 image at reset?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME (`neogeo.cpp:1339-1349`) and Geolith (`geo_z80.c:247-256`) both comment that the real chip starts with every bank at zero, and all three references (MAME, Geolith, FBNeo) start with the windows set to a linear view so that cartridges that never bank still run. The comments quote the community wiki, which was not re-read, and no run log on named hardware is cited.

## How it could be settled

A fixture that reads each window before any bank select, run on a real console or a logic capture. Failing that, any title with M1 above 64 KiB that reads a banked window before selecting a bank would show the difference in all three emulators.

## Current implementation choice

The linear start, as in all three references. `consensus` for the emulation contract; the hardware claim is `single-source` (a quoted comment).
