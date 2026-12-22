---
system: neogeo
component: "Fix source switch"
question: "What fix source and Z80 program ROM does an MVS select at power-on, at which instant after a write to $3A000B or $3A001B does the LSPC fetch from the new source, and..."
impact: low
impact_note: "the first frames after a reset on MVS, and AES software that writes the switch"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2479 — Fix source switch

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

What fix source and Z80 program ROM does an MVS select at power-on, at which instant after a write to $3A000B or $3A001B does the LSPC fetch from the new source, and what does a write do on an AES?

## Why it matters

A wrong power-on source shows the wrong tiles before the BIOS writes the latch, and a wrong switch instant shows a mixed line.

## What the references say

MAME ties the source to a system-latch output and ignores the switch on the AES; its power-on value follows the latch reset, which this cut did not read (neogeo.cpp:1133-1138,1992,2131-2140). Geolith selects the cartridge source at load and would select a missing SFIX on an AES write (geo_neo.c:130, geo_m68k.c:1069-1073,1108-1112,1323-1324). No reference states the instant of the switch.

## How it could be settled

A BIOS-less cartridge that writes the latch mid-line and shows both sources, and a logic capture of the system latch at power-on on an MVS.

## Current implementation choice

Board source at power-on on MVS (the BIOS writes the latch early), the switch applies at the next line output event, and the AES ignores it (MAME).
