---
system: arcade
component: "Model 1 List and framebuffer control"
question: "When do page changes, uploads and mode words affect the display and what wraps?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5780 — List and framebuffer control

## Question

When do page changes, uploads and mode words affect the display and what wraps?

## Why it matters

A late swap loses a picture or replays uploads. Invalid indices can destabilise the
renderer.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[V 856–884, 1353–1385, 1466–1735] models alternate-frame toggles and incomplete mode
fields. [H 99–102] infers 128 KiB polygon RAM. [D 999–1002] leaves sync writes unresolved.

## How it could be settled

Alternate coloured pages around blanking. Vary bits 2..6, write sync controls and commands
07/08, sweep upload limits and observe display reads, busy bits and framebuffer swaps.

## Current implementation choice

No driver yet. Bound lists, uploads and unresolved direct fields. Record list progress
independently of presentation.
