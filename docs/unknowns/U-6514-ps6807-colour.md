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

No Psikyo driver yet. Keep one palette and separate clear and attenuation state. Guard the
array boundary.
