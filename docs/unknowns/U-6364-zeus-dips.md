---
system: arcade
component: "Midway Zeus — MK4 physical switch polarity"
question: "How do physical SW1 and SW2 positions map to the logical DIP word and factory defaults?"
impact: medium
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6364 — MK4 physical switch polarity

## Question

How do physical SW1 and SW2 positions map to the logical DIP word and factory
defaults?

## Why it matters

Wrong defaults change content settings or the source of coin pricing.

## What the references say

M p. 17 assigns violence options to bank 1 and marks them off. B 957–1010
places those options in the high byte with enabled defaults.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Photograph switch orientation on a documented revision, toggle each position
independently and compare switch-test indication and low/high input-byte
changes.

## Current implementation choice

No Zeus driver yet. Preserve switch positions, polarity conversion and options
as separate data. Keep factory mapping unverified.
