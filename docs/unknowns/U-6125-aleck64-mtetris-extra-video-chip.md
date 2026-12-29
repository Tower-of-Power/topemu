---
system: arcade
component: "Magical Tetris Challenge (E90) extra video chip"
question: "What is the identity, register map, CHR/tile ROM format, and compositing timing of the extra playfield video chip on the Seta E90 PCB?"
impact: high
impact_note: "blocks Magical Tetris Challenge (mtetrisc) from rendering its playfield"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6125 — Magical Tetris Challenge (E90) extra playfield video chip

## Question

What is the part identity, physical memory map, register set, CHR/tile ROM
layout, palette format, priority/transparency rule, and scan-line timing of the
additional playfield video/overlay chip fitted on the Seta E90 motherboard for
*Magical Tetris Challenge* (`mtetrisc`)?

## Why it matters

Without this chip, *Magical Tetris Challenge* draws a black box over the
Tetris playfield. It must be modeled as a separate compositor unit in
`top-arcade-aleck64` rather than hacking `top-rdp`.

## What the references say

- **`ares` v142 release notes** (`single-source`, corroborated by MAME and
  community patch notes) explicitly exclude *Magical Tetris Challenge* because
  it uses an undocumented additional playfield video chip.
- **ROMhacking / community documentation** (`single-source`) notes that an
  external board layer/CHR ROM supplies the playfield tiles rather than the
  standard N64 frame buffer.
- No verified register map, bus address, or pixel-compositing specification
  was read during this session.

## How it could be settled

Inspect high-resolution Seta E90 PCB photographs to identify the video IC and
CHR ROMs, trace its CPU bus chip select and RGB/sync mixing path into the JAMMA
video output, and compare against MAME `aleck64.cpp`.

## Current implementation choice

No driver yet. Plan parks `mtetrisc` as inventory-only until milestone A6,
keeping all 10 E92 titles unblocked.
