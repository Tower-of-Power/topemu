---
system: arcade
component: "Tropical Angel line scroll past the edges"
question: "What does the board show where a line offset points outside the visible sea?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6586 — Tropical Angel line scroll past the edges

## Question

What does the board show where a line offset points outside the visible sea?

## Why it matters

Affects the left and right borders of the horizon.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m57.cpp:273` (single-source) repeats the edge pixel of the visible area. That describes the result, not a circuit.

## How it could be settled

Photograph a board with large offsets, or find the schematic of the M57-B-A board.

## Current implementation choice

Repeat the edge pixel.
