---
system: pcfx
component: disc boot record
question: "How does the console BIOS pick the boot track and which record values does it refuse?"
impact: medium
filed_from: "disc boot record (#703)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1721 — How does the console BIOS pick and check the boot record

- System — `pcfx`
- Impact — medium
- Source keys and contract — [boot record probe](../../crates/top-content/src/disc/family/pcfx.rs), #703, M-PCFX epic #856

## Question

Which data track does the console BIOS boot when a disc has several, and which boot record values does it refuse?

## Why it matters

The disc probe names a boot track and gives a bootability verdict. A wrong rule would report a working disc as broken.

## What the references say

- On three retail discs the marker `PC-FX:Hu_CD-ROM` is at `INDEX 01` of a data track, and the second sector holds a title, a program sector of 2, a count, a load address and an entry address (`single-source (corpus)`).
- One of those discs has an earlier data track that starts with the same copyright text and no marker.
- The v1.00 console BIOS compares all 2,048 bytes of the boot sector with a copyright block in its own ROM and refuses the disc on the first difference (`single-source (firmware inspection)`; a disc that carried only the marker was refused by the menu).

## How it could be settled

Trace the BIOS in the reference with synthetic discs that move the marker and vary each record field.

## Current implementation choice

The first data track with the marker is the boot track. The program must lie inside that track and main RAM. The probe matches the marker only, so it can call a disc bootable that the BIOS refuses. The verdict is advisory.
