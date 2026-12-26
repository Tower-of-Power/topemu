---
system: arcade
component: "Model 1 Tile and HUD priority"
question: "Which pen, category and mask signals arbitrate between tiles and command 41?"
impact: medium
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5783 — Tile and HUD priority

## Question

Which pen, category and mask signals arbitrate between tiles and command 41?

## Why it matters

Radar marks must cross the panel without hiding grid lines or cockpit struts.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[S 233–519] handles pair masks, split modes and opaque draws. [V 1769–1803, 1863–1888]
estimates overlay visibility from brightness. [D 283–286] identifies priority logic.

## How it could be settled

Cross transparent and opaque pens of identical RGB with both object classes. Change only
RGB, then category, masks, split mode and line scroll at a boundary.

## Current implementation choice

No driver yet. Keep source pen and category until composition. No brightness threshold is
established as a hardware rule.
