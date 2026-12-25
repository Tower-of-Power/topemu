---
system: dc
component: "Tile accelerator"
question: "What does the tile accelerator do with a polygon whose control word asks for floating colour and the two-volume layout?"
impact: resolved
impact_note: "no documented vertex type; not expected in released software"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5221 — Floating colour with two volumes

## Question

The vertex parameter list has two-volume layouts for packed colour and for intensity only. What happens when the global parameter's control word has the floating colour type and the volume bit set?

## Why it matters

Only a malformed or experimental display list reaches it. It matters for a complete parser and for the illegal-parameter interrupt.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, vertex parameter list: types 9 to 14 cover packed colour and intensity with two volumes; no floating colour type exists (official, confidence high that it is absent).

- lxdream (<https://github.com/lxdream/lxdream>, `test/testta2.data`, case 2.9.3): on the console the polygon is stored like one that uses the previous face colours, each vertex word taken as an intensity, and no error interrupt comes (measured by its author, confidence medium).

## How it could be settled

A hardware test that sends such a list and reads the stored parameter block and the error interrupt status.

## Current implementation choice

`PolygonKind::select` and `VertexKind::select` treat it as intensity with the previous face colours, as measured.
