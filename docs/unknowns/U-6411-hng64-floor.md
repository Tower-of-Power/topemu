---
system: arcade
component: "Hyper Neo Geo 64 Background line data"
question: "How do the line flags, split coordinates and affine increments take effect relative to the beam?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6411 — Hyper Neo Geo 64 Background line data

## Question

How do the line flags, split coordinates and affine increments take effect relative to the beam?

## Why it matters

Mist, rotated maps and moving floors need distinct absolute and relative behavior.

## What the references say

V 144–245, 269–340, 625–689 infers relative offsets from the low byte and switches layers within a field.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Alternate absolute and displaced rows over numbered cells. Vary only the low byte, then move one write through the line boundary and test both halves of a split.

## Current implementation choice

No driver yet. Compare both table formats per row and preserve the write timestamp.
