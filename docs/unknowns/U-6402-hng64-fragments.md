---
system: arcade
component: "Hyper Neo Geo 64 Texture sampling and depth"
question: "How are subpages, coverage, perspective, light and equal-depth samples quantized?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6402 — Hyper Neo Geo 64 Texture sampling and depth

## Question

How are subpages, coverage, perspective, light and equal-depth samples quantized?

## Why it matters

Edges, decals and transparent cutouts depend on the exact order of tests.

## What the references say

G 560–666, 1312–1440 uses wrapped pages, a strict depth test and transparent index zero. Several palette and scroll controls are inferred.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Draw a two-color diagonal grid with a transparent hole over a second plane. Sweep subpixel positions, Z differences, negative coordinates and wrap exponents, reversing draw order.

## Current implementation choice

No driver yet. Use strict nearer-wins and preserve Z behind transparent texels in the software comparison.
