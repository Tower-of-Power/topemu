---
system: a8
component: "Layouts a drive can format"
question: "Which PERCOM layouts does the generic double-density drive format, and what does a drive answer to a layout it cannot format?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "drive (issue #1826)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3335 — Layouts a drive can format

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — low — formats other than single, enhanced and double density
- Source keys and contract — drive, quirk 34

## Question

Which layouts does the generic double-density drive format, and what are the
reply and controller status of a drive asked for a layout it cannot format?

## Why it matters

A disk keeps its written contents in a block whose size is fixed at launch, so
a format cannot grow the disk without limit. Guest software could format an
80-track or high-density layout.

## What the references say

The drive module header gives the PERCOM checks and says the drive formats
whatever its PERCOM block says. It gives no mechanical limit.

## How it could be settled

A research pass over the reference drive models, or a measurement on a real
double-density drive of the XF551 class.

## Current implementation choice

The block holds the larger of the image and the largest density of the fitted
drives (double sided double density, 368,640 bytes, for the generic drive and
the XF551; single sided double density, 184,320 bytes, for the US Doubler,
whose 1050 mechanism has one head). A
layout that does not fit ends with `E` and the refused-format frame, and the
controller status is kept.
