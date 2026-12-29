---
system: arcade
component: "Hyper Neo Geo 64 Display list handoff"
question: "When are list words captured and which transitions drive ready, busy and completion?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6400 — Hyper Neo Geo 64 Display list handoff

## Question

When are list words captured and which transitions drive ready, busy and completion?

## Why it matters

Overwriting a live list or signaling too soon changes the next submission.

## What the references say

G 55–133 accepts batches at the submit write, returns zero status and delays an IRQ by a fixed interval despite several bits being polled.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Vary list length and polygon coverage independently. Rewrite the first and last slots immediately after submission, sample status and timestamp IRQ3 across consecutive batches.

## Current implementation choice

No driver yet. Model packet storage and ordered submission separately from completion. Use the fixed interval only as a comparison.
