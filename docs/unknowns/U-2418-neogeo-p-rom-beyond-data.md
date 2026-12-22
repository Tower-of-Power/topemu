---
system: neogeo
component: "P ROM beyond the loaded data"
question: "What does the 68000 read from the fixed and banked P windows past the end of the P data, and for a P of 1 MiB or less in the banked window?"
impact: low
impact_note: "MAME: zero fill, bank register ignored for P of 1 MiB or less"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2418 — P ROM beyond the loaded data

- System — `neogeo`
- Impact — low
- Source keys and contract — mod.rs quirks 4, 5, 7; layout.rs quirk 3; S-NG-CART #840, M-NG epic

## Question

What does the 68000 read from the fixed and banked P windows past the end of the P data, and for a P of 1 MiB or less in the banked window?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME leaves the unloaded part of a 1 MiB P region at zero and ignores a non-zero bank when P is at most 1 MiB. FBNeo mirrors a 512 KiB P ROM across the 1 MiB window. Geolith computes an address one MiB past the data for a P of 1 MiB or less. A real board with a single 512 KiB chip likely mirrors (unconnected top address line), but nobody measured it.

## Oracle note (I-NG-ORACLE0, 2026-12-17)

On MAME 0.289 a cartridge whose software list declares a 128 KiB P area gives
bytes past it that differ from run to run (two exploratory runs, not in the manifest). With
the same file in a declared 1 MiB area, one exploratory run read zero past the
data, the 68000 window equalled the region from `$80`, and two runs agreed,
which matches the MAME fill above. A fixture that wants this answer must
declare the full area. Details in the header of
`crates/top-content/tests/neogeo_oracle.rs`.

## How it could be settled

A fixture or a real small-P cartridge that reads $080000 and $200000 on hardware.

## Current implementation choice

MAME: zero fill, bank register ignored for P of 1 MiB or less.
