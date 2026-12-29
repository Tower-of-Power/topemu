---
system: arcade
component: "Midway Zeus — External timer inputs"
question: "What drives each TCLK pin and how is it phased to reset?"
impact: medium
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6342 — External timer inputs

## Question

What drives each TCLK pin and how is it phased to reset?

## Why it matters

An external counter may pace polls or peripheral transfers even if the
internal divider is correct.

## What the references say

T pp. 12-4–12-8 describes synchronized external input. B 645–685 assumes 10
MHz and uses time since restart for counter reads.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Probe TCLK0, TCLK1 and H1 while switching one timer at a time between internal
and external sources. Count transitions during hold and compare with counter
deltas.

## Current implementation choice

No Zeus driver yet. Implement the documented input synchronizer and use
externally supplied edges in tests. Keep 10 MHz provisional.
