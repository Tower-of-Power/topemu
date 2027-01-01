---
system: arcade
component: "Atari System 2 slapstic"
question: "Which CPU signals drive the slapstic select and address pins, and how long does the part keep its bank without accesses?"
impact: high
impact_note: "Every game locks or shows the wrong memory if the sequence tracking differs"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#43-slapstic-connection)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6541 — Atari System 2 slapstic

## Question

Which CPU signals drive the slapstic select and address pins, and how long does the part keep its
bank without accesses?

## Why it matters

Every game locks or shows the wrong memory if the sequence tracking differs.

## What the references say

MAME names the range `0x8000–0x81FF` for the select but compares address bit 15 and the full 14-bit
address. A published description of the part says that its state is dynamic and falls back to the
start bank after some seconds without a clock. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Trace pins 1–19 of the part on a board, or read the schematic page with the 137412 part.

## Current implementation choice

Address pins 13–0 get CPU address bits 14–1. Select is CPU address bit 15. Every bus access clocks
the part. The bank never decays, because the CPU never stops.
