---
system: arcade
component: "Model 1 V60 bus decode"
question: "Which ROM selects, mirrors and byte strobes respond outside the confirmed windows?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5760 — V60 bus decode

## Question

Which ROM selects, mirrors and byte strobes respond outside the confirmed windows?

## Why it matters

A wrong bank or fabricated open-bus value can divert reset and diagnostic code.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 779–800, 985–1046] switches the first window on selector 1. Selectors 2 and F and
NetMerc bit 7 lack demonstrated bank effects. [N 12–53] distinguishes the V60 variants.

## How it could be settled

On identified CPU boards read signatures at each bank boundary, vary bit 7 and both byte
enables, and observe chip selects and bus hold across holes.

## Current implementation choice

No driver yet. Use the surveyed 70615 profile and log unmapped cycles separately from
erased media.
