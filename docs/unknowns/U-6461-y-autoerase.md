---
system: arcade
component: "Y-Unit auto-erase"
question: "When does the template copy become visible to a VRAM reader?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6461 — Y-Unit auto-erase

## Question

When does the template copy become visible to a VRAM reader?

## Why it matters

A sprite drawn during horizontal blank could be lost.

## What the references say

Midway MK hardware study, lines 166–173 (single-source). The selected source row follows destination parity. The write edge lacks a hardware timestamp.

## How it could be settled

Alternate the templates and read the previous line around the blanking edge.

## Current implementation choice

Latch the active line at its start and copy the template immediately after that latch.
