---
system: arcade
component: "CPS-3 SS overlay"
question: "Which lanes and scroll, timing and flip fields drive the SS layer?"
impact: medium
impact_note: "The JoJo combo meter and text can move independently of the playfield."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5693 — CPS-3 SS overlay

## Question

Which lanes and scroll, timing and flip fields drive the SS layer?

## Why it matters

The JoJo combo meter and text can move independently of the playfield.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 345–346, 555–581, 1054–1084, 1313–1330, 1762–1787, 2156–2157] (single-source) describes even addresses but selects odd byte lanes in the big-endian map. Only partial scroll is represented.

## How it could be settled

Trace SS SRAM strobes while displaying a numbered glyph grid. Vary row scroll by one, cross the page boundary and change screen flip and aspect. Check which ASIC drives SRAM.

## Current implementation choice

No driver yet. Start from the lane mask and a separate overlay. Do not infer the full register behaviour from one page bit.
