---
system: arcade
component: "Frogger sound output"
question: "What are the measured response, gain and floating input levels on each assembly?"
impact: medium
filed_from: "[Board research](../research/frogger/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5814 — Frogger sound output

## Question

What are the measured response, gain and floating input levels on each assembly?

## Why it matters

Affects tone balance, filter transitions and diagnostic reads.

## What the references say

See the [source list](../research/frogger/README.md#evidence).
Drawings pp. 86 and 89 (official) show switched capacitors and different output circuits. Reference [2] (single-source) assumes unused input levels.

## How it could be settled

Sweep the three DACs through all four filter settings, probe port B and record the loaded output.

## Current implementation choice

Use the nominal 1 kΩ and 5.1 kΩ parallel resistance, a first-order digital approximation at 48 kHz, equal gains and DC removal. Hold port B unused pins at 0x26.
