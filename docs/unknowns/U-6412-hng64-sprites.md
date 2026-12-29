---
system: arcade
component: "Hyper Neo Geo 64 Sprite evaluation"
question: "What are the sprite clear masks, chain limits and depth tie rules in each sort mode?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6412 — Hyper Neo Geo 64 Sprite evaluation

## Question

What are the sprite clear masks, chain limits and depth tie rules in each sort mode?

## Why it matters

Residual characters and overlap order affect HUD and character selection.

## What the references say

M 1118–1164 leaves a palette word intact. S 44–79, 254–358 uses different tie comparisons and skips selected zero values.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Initialize each record word distinctly. Exercise individual clear lanes, equal-depth chains and zero zoom. Inspect RAM and the overlap pixel on both sides of blanking.

## Current implementation choice

No driver yet. Test selective clears separately from rendering and keep sprite depth local.
