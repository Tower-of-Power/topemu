---
system: arcade
component: "NAOMI DIMM GD drive"
question: "Which packet, sense and DMA timing differences separate the arcade drive from the console SPI drive?"
impact: high
impact_note: "Disc detection, density selection and error recovery"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5852 — NAOMI DIMM GD drive

## Question

Which packet, sense and DMA timing differences separate the arcade drive from
the console SPI drive?

## Why it matters

A drive that returns the wrong density or releases its interrupt too soon can
fail before the first game-memory transfer.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[D 380–449,1088–1096] places the drive behind PCI IDE. [DC 187–205] describes
the console packet set. Neither establishes identical drive behaviour.

## How it could be settled

Use a test disc with known geometry. Compare reset signature, inquiry of
status and TOC, reads straddling a track boundary, out-of-range sense and IRQ
timing for PIO and bus-master reads. Record command classes and timings
without payloads.

## Current implementation choice

No NAOMI driver exists at filing. Reuse shared packet semantics where
observed. Keep the arcade IDE adapter and timings independently selectable.
