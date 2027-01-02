---
system: arcade
component: "PS6807 palette and attenuation"
question: "How do high pen addresses wrap, and do per-head gain controls include the clear colour or independent RGB channels?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6514 — PS6807 palette and attenuation

## Question

How do high pen addresses wrap, and do per-head gain controls include the clear colour or
independent RGB channels?

## Why it matters

Both outputs share colour RAM but should be able to fade independently.

## What the references say

Single-source. W:18–22,83–85,126–129 allows 64 bases spaced by 32 with 256 pens.
D:183–227,540–541 allocates only 2,048 ordinary entries and assumes saturation at 7F.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Draw high pens at the last two palette bases. Sweep all four attenuation bytes with colour
bars and blank areas on one head while sampling both DAC paths.

## Current implementation choice

`crates/top-arcade-psikyo-sh2/src/paired.rs` has one palette of 2,048 colours for both heads.
An index past the last one wraps to the first. Each head has its own attenuation in the low
byte of its register. It scales the three components by (127 - n) / 127 and gives black from
7F on. The other three bytes do nothing. The colour behind the objects is not attenuated.
