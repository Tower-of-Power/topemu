---
system: arcade
component: "PS6406B scale and coordinates"
question: "What are the sampling origin, precision, zero-step behaviour, crop and supported object transforms?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6511 — PS6406B scale and coordinates

## Question

What are the sampling origin, precision, zero-step behaviour, crop and supported object
transforms?

## Why it matters

TGM2 scaled edges, the Sol Divide left column and row zoom can differ by a pixel.

## What the references say

Single-source. V:95–116,258–277,601–623,888–890,1027–1032 uses ten fractional bits and
questions phase and precision. V:782–850 decodes reflections with no demonstrated angle
field.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Capture a numbered checkerboard at unity and adjacent steps, zero and nonintegral ratios.
Vary clipping and reflection, then sweep unused bits with an asymmetric shape. Compare
every source transition.

## Current implementation choice

`crates/top-arcade-psikyo-sh2/src/picture.rs` keeps ten fractional bits and starts at the corner
of the first source dot. A step of 0 hides the object. Layers scale only across.
