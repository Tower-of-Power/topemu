---
system: arcade
component: "Hyper Neo Geo 64 DSP transfer timing"
question: "When do DRQ, busy, cursor advance and atomic register updates occur relative to V53 DMA and playback?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6422 — Hyper Neo Geo 64 DSP transfer timing

## Question

When do DRQ, busy, cursor advance and atomic register updates occur relative to V53 DMA and playback?

## Why it matters

A contention error can overwrite samples or restart a live voice.

## What the references say

A 287–305 connects DMA channel 3. D 49–55, 698–797 uses voice zero, periodic requests and a cleared register for the atomic write.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Trace request, acknowledge and data pins for one and two words under a delayed grant. Read back the cursor and issue nonzero atomic writes between samples.

## Current implementation choice

No driver yet. Use word transfers through the shared cursor and preserve partial register writes. Test zero and repeated-word outcomes separately.
