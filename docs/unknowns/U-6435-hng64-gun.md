---
system: arcade
component: "Hyper Neo Geo 64 Gun stations"
question: "How do the three aim pairs align with trigger sampling, start lamps and recoil pulses?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6435 — Hyper Neo Geo 64 Gun stations

## Question

How do the three aim pairs align with trigger sampling, start lamps and recoil pulses?

## Why it matters

Aim calibration and feedback can be wrong even when digital switches work.

## What the references say

M 1648–1735 models absolute analog pairs. M 2418–2455 reports output bits in RAM without corresponding transitions for some lamps.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Measure ADC endpoints and trigger edges per station against the service crosshair. Correlate individual port transitions with lamp and solenoid driver inputs.

## Current implementation choice

No driver yet. Use timestamped axes and switches with separate output traces. Do not equate every gun bit with a recoil pulse.
