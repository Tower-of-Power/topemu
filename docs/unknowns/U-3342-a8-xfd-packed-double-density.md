---
system: a8
component: "XFD double density with short boot sectors"
question: "Is an XFD of 384 + n * 256 bytes a double-density disk?"
impact: low
impact_note: "rare XFD images"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3342 — XFD double density with short boot sectors

- System — `a8`
- Impact — low — rare XFD images
- Source keys and contract — [media module](../../crates/top-sio/src/media.rs)

## Question

Is an XFD of 384 + n * 256 bytes a double-density disk?

## Why it matters

It decides the sector size of the whole disk.

## What the references say

Altirra treats any length that is not a multiple of 256 as 128-byte sectors. Atari800 treats it as double density with 128-byte boot sectors when above 1040 * 128 bytes.

## How it could be settled

Find such images and check which reading boots.

## Current implementation choice

Altirra's rule.
