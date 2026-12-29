---
system: arcade
component: "Hyper Neo Geo 64 Interrupt controller"
question: "How are simultaneous sources masked, prioritized, cleared and reasserted?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6392 — Hyper Neo Geo 64 Interrupt controller

## Question

How are simultaneous sources masked, prioritized, cleared and reasserted?

## Why it matters

A lost raster or MCU interrupt can stall boot or move a floor split.

## What the references say

M 928–970, 1920–1957, 2158–2201 selects the lowest pending index on one external line and acknowledges a bitmap. The mask and idle vector remain uncertain.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Offset a list completion across a programmed raster edge. Read the winner before and after masked byte and word acknowledgments, including a held input.

## Current implementation choice

No driver yet. Test the lowest-index winner and write-one acknowledgment as the comparison contract.
