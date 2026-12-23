---
system: cdi
component: "CD-i system ROM"
question: "What is the size and layout of the system ROM per player model, and how is a ROM smaller than the select range mirrored?"
impact: medium
impact_note: "firmware identification and reads beyond the populated ROM"
filed_from: "[CD-i board](../../crates/top-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4672 — System ROM size and layout per model

## Question

What is the size and layout of the system ROM per player model, and how is a ROM smaller than
the select range mirrored?

## Why it matters

The firmware table needs one size and one SHA-1 per model, and a read past the end of a small
ROM must return what the board returns.

## What the references say

The MCD212 datasheet gives the ROM select range `0x400000`–`0x4FFBFF` (official). Public
emulator documentation lists ROM file names and digests of another type for a few models,
without sizes (single source each). No SHA-1 list from a documentation-class source was found,
and no firmware is in the project's pool.

## Current behaviour

`board::Device::Rom` reports the offset from `0x400000` and leaves size and mirroring to the
firmware table, which does not exist yet.

## How to resolve

Record size and SHA-1 from the owner's dumps when they arrive; read the service manuals for the
ROM part per model.
