---
system: arcade
component: "Hyper Neo Geo 64 L7A1045 voice arithmetic"
question: "What sample expansion, interpolation, envelope, filtering and delay arithmetic reaches each output?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6421 — Hyper Neo Geo 64 L7A1045 voice arithmetic

## Question

What sample expansion, interpolation, envelope, filtering and delay arithmetic reaches each output?

## Why it matters

Loop clicks, tails and pitch depend on fractional phase and history.

## What the references say

D 58–131, 316–505, 539–691 models nonlinear ROM, linear RAM and eight-point interpolation. Coefficients, edge padding and delay remain uncertain.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Capture digital output for impulses, signed extrema and a short loop. Sweep fractional phase, cutoff, resonance and send level, including retrigger on a sample edge.

## Current implementation choice

No driver yet. Specify each arithmetic stage separately. Use independently derived coefficients for comparisons and keep delay unqualified.
