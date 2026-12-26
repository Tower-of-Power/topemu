---
system: arcade
component: "Frogger raster"
question: "Where are the line-buffer and background edges and what are the loaded RGB levels?"
impact: medium
filed_from: "[Board research](../research/frogger/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5807 — Frogger raster

## Question

Where are the line-buffer and background edges and what are the loaded RGB levels?

## Why it matters

Affects sprite clipping, split alignment and brightness.

## What the references say

See the [source list](../research/frogger/README.md#evidence).
Drawings pp. 89–91 (official) sample 128H with 8H. Reference [2] (single-source) reports a split at 128 despite the apparent pipeline delay.

## How it could be settled

Sweep single dots and PROM inputs on each revision, recording sync and analog RGB.

## Current implementation choice

Split at 128. Use the reference sprite offsets and clip, latch sprite attributes per line, sample tile RAM per dot and normalize conductances against full red. Blue background uses level 71.
