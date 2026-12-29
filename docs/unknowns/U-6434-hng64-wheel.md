---
system: arcade
component: "Hyper Neo Geo 64 Driving controls"
question: "How do startup calibration, limit sensing and motor output affect the wheel and pedal reports?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6434 — Hyper Neo Geo 64 Driving controls

## Question

How do startup calibration, limit sensing and motor output affect the wheel and pedal reports?

## Why it matters

A missing axis can fail boot or give unstable steering.

## What the references say

M 23–30, 1594–1645, 2378–2416 describes centering, three analog channels and a motor byte. W reports a startup check.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Record ADC values, motor command and ready transitions during normal centering, then compare service readings at rest, endpoints and independent gear closures.

## Current implementation choice

No driver yet. Capture commanded output separately from input. Keep calibration in guest state and do not synthesize a ready signal.
