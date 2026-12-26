---
system: arcade / cps_changer
component: "CPS-1 CPS-A and CPS-B"
question: "Which enable combinations, palette base bits and intensity levels work on each ASIC revision?"
impact: medium
impact_note: "Layer dropout, palette updates and brightness"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5610 — CPS-1 CPS-A and CPS-B

## Question

Which enable combinations, palette base bits and intensity levels work on each ASIC revision?

## Why it matters

A wrong enable can erase a layer. Incorrect scaling can obscure a partial fade.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Sections 5, 6 and 8, [V 249–298, 315–365, 485–510, 2661–2669]. The Magic Sword tests (hw-
measured) show a Scroll 1 repeat and uncertain odd palette bases. Overlapping enables,
unassigned bits, FFFF ID reads and the DAC formula are single-source models.

## How it could be settled

Use solid pens on distinct layers. Toggle one control bit at a time and in pairs on known
C-boards, vary both low base bits, read the ID after different bus data and measure a full
intensity ramp.

## Current implementation choice

No driver yet. Label reference masks and channel scaling provisional. Leave unexplained bits
visible in traces.
