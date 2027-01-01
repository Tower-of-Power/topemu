---
system: arcade
component: "Atari System 2 playfield"
question: "At which dot do scroll, playfield bank, palette and window writes reach the picture?"
impact: medium
impact_note: "Split-screen effects one line off"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#63-scroll-registers)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6544 — Atari System 2 playfield

## Question

At which dot do scroll, playfield bank, palette and window writes reach the picture?

## Why it matters

Split-screen effects one line off.

## What the references say

MAME applies the horizontal scroll and both banks from the next line, and the vertical scroll either
at once or from line 0, depending on bit 4. It documents that the horizontal scroll is clocked on
the following line. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Photograph a test picture that changes each register at a known dot.

## Current implementation choice

The line that is being drawn keeps the old horizontal scroll, banks and palette. The next line uses
the new ones. A vertical scroll write with bit 4 clear counts from the line of the write.
