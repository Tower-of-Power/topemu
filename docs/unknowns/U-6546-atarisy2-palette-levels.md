---
system: arcade
component: "Atari System 2 palette"
question: "What voltage does each colour and intensity code give at the monitor connector?"
impact: low
impact_note: "Brightness of every colour"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#66-palette)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6546 — Atari System 2 palette

## Question

What voltage does each colour and intensity code give at the monitor connector?

## Why it matters

Brightness of every colour.

## What the references say

MAME uses a base and four weights for the intensity, and a table for the colour steps in which two
pairs are equal. It gives no measurement. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Measure the 16 steps of each gun at full intensity, and the 16 intensities at full white.

## Current implementation choice

The reference values.
