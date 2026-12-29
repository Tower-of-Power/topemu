---
system: arcade
component: "Hyper Neo Geo 64 System DMA and bus grants"
question: "Which write starts DMA and when do its beats become visible to competing masters?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6391 — Hyper Neo Geo 64 System DMA and bus grants

## Question

Which write starts DMA and when do its beats become visible to competing masters?

## Why it matters

Program relocation, uncached polls and dirty cache write-back can race.

## What the references say

M 856–905 copies count plus one words on the length write. Later control strobes and a status probe suggest independent start and busy phases.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Issue lengths zero and one with gaps before each control write. Observe target changes, bus grants, status and completion during simultaneous uncached reads and line fills.

## Current implementation choice

No driver yet. Exercise forward word transfers and the inclusive count in isolation. Keep grant, status and trigger timing provisional.
