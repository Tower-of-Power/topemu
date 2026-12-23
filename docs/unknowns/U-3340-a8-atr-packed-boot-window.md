---
system: a8
component: "Packed double-density boot sectors in ATR"
question: "Which byte windows identify an ATR whose three boot sectors are stored back to back?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3340 — Packed double-density boot sectors in ATR

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — low — a few badly built 256-byte ATR images
- Source keys and contract — media module

## Question

Which byte windows identify an ATR whose three boot sectors are stored back to back?

## Why it matters

A wrong choice reads sectors 2 and 3 from the wrong offsets and the disk does not boot.

## What the references say

Altirra tests data bytes 144..272 (not all zero) and 528..656 (all zero). Atari800 tests data bytes 384..768 to tell its two other layouts apart and has no packed case. single-source (Altirra).

## How it could be settled

Collect affected images by hash and check which rule boots each.

## Current implementation choice

Altirra's windows (media module, rule 3).
