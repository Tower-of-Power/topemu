---
system: arcade
component: "Hyper Neo Geo 64 Cabinet audio"
question: "Which individual DSP sends feed the DACs, surround matrix, gun speakers and edge connector in each mode?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6423 — Hyper Neo Geo 64 Cabinet audio

## Question

Which individual DSP sends feed the DACs, surround matrix, gun speakers and edge connector in each mode?

## Why it matters

An incorrect downmix loses cabinet-specific cues.

## What the references say

P 248–253, 273–289, 315–317, 381–387 describes distinct amplifier paths. A 307–335 proposes different send assignments for gun and ordinary systems.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Route one synthetic pulse to each output in turn and capture line-level channels with switch and volume settings recorded.

## Current implementation choice

No driver yet. Preserve separate digital stems and qualify the cabinet mix independently.
