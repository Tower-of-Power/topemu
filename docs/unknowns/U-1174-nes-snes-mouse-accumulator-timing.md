---
system: nes
component: "SNES Mouse"
question: "When is motion consumed and how do original revisions saturate and cycle sensitivity?"
impact: medium
impact_note: rapid reads and large movement
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1174 — SNES Mouse displacement and latch timing on NES

- System — `nes`
- Impact — medium for fast polling and high-speed motion
- Spec — [S-NES-PERIPH](../../crates/top-io/src/nes.rs), #849, M-NES epic #353

## Question

Which original SNS-016 revisions consume displacement on latch versus
serial transmission, and how do they handle saturation, power-up
sensitivity and repeated clocks with the latch high?

## Why it matters

An interrupted or corrupted report can lose motion or carry it into the
next poll. Very large displacements and sensitivity probes expose
differences between mouse revisions.

## What the references say

[NESdev's mouse page](https://www.nesdev.org/wiki/Super_NES_Mouse) reports
a 7-bit magnitude field, typical original low-sensitivity measurements up
to 63, and revision-dependent start-up. Pinned Mesen2 starts at zero
sensitivity, caps at 127 before applying sensitivity and preserves the
last sign at zero (spec note 9).

## How it could be settled

Use the same passive adapter on named mouse revisions and an NES with
clock capture. Compare interrupted, completed and closely spaced polls
under repeatable displacement. Sweep strobe and clock intervals, test
successive high-strobe clocks, and drive motion above the published range.

## Current implementation choice

Latch then consume displacement once per report. Use the reference's
saturation, sign retention and sensitivity tables in note 9.
