---
system: a5200
component: "High resolution in vertical blank"
question: "Which colours and collisions result from playfield codes received in vertical blank, and how far does the picture sync move?"
impact: low
impact_note: "only display lists that run a high-resolution mode into line 248"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1930 — High-resolution data during vertical blank

- System — `a5200`
- Impact — low — only display lists that run a high-resolution mode into line 248
- Source keys and contract — Altirra Hardware Reference Manual pp. 138–141; `crates/top-gtia/src/lib.rs` note 17

## Question

Which colours and collisions result from playfield codes received in vertical blank, and how far does the picture sync move?

## Why it matters

A few programs trigger the effect, mostly by accident.

## What the references say

The manual describes visible playfield data and a sync disturbance (single-source). The exact colour and collision behaviour and the size of the shift were not settled by the references read.

## How it could be settled

A display list that ends inside a high-resolution mode, with collision registers read in vertical blank, on hardware with a capture device.

## Current implementation choice

Process the codes like any active code inside the display window. Do not model the sync disturbance.
