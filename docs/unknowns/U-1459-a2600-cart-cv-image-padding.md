---
system: a2600
component: "CV cartridge"
question: "CV images with non-power-of-two lengths: tile at original length or pad before mirroring?"
impact: low
impact_note: "catalogued CV images are 2048 or 4096 bytes"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1459 — Padding and mirroring for short CV images

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

For CV images with non-power-of-two lengths, should the ROM window tile
the image at its original length or pad it before mirroring?

## Why it matters

The two layouts expose different bytes after the end of a short image.
Every catalogued CV image is 2048 or 4096 bytes.

## What the references say

The R-CART cartridge specification says the CV loader tiles short images.
Section 2 specifies power-of-two zero padding for 2K images and leaves
CV padding unspecified. Confidence in either CV layout is low.

## How it could be settled

Find a documented short CV image and its loader or board layout. A test
image with distinguishable bytes at the start and end could then verify
where the ROM repeats.

## Current implementation choice

Pad the image with zeros to the next power of two before mirroring it
into the 2 KiB ROM window. The 1536-byte synthetic fixture records this
choice.
