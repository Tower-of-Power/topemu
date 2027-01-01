---
system: arcade
component: "Traverse USA tunnel priority"
question: "Which signal puts road pixels in front of sprites?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6587 — Traverse USA tunnel priority

## Question

Which signal puts road pixels in front of sprites?

## Why it matters

Decides whether the motorcycle goes behind the tunnel.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `travrusa.cpp:17-22,316` (single-source) makes pens 6 and 7 of colour 15 opaque and calls it a guess that works, because no other scene uses them.

## How it could be settled

Read the priority circuit on a schematic or probe it.

## Current implementation choice

Follow [1].
