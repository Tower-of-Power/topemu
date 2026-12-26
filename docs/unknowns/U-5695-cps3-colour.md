---
system: arcade
component: "CPS-3 Colour effects"
question: "How are upper palette bits, odd transfers, fades and overlapping effect pixels resolved?"
impact: medium
impact_note: "Changing an index bit affects shadows, flashes and entire colour banks."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5695 — CPS-3 Colour effects

## Question

How are upper palette bits, odd transfers, fades and overlapping effect pixels resolved?

## Why it matters

Changing an index bit affects shadows, flashes and entire colour banks.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 25–33, 758–790, 934–966, 1793–1836, 2130, 2503] (single-source) uses OR and a 17-bit index alongside a 64K palette declaration.

## How it could be settled

Display unique ramps at indices differing only in high bits. Overlay effects that clear a previously set bit under replacement. Compare odd starts, carry, bit 15, DMA readback and RGB levels at fade endpoints.

## Current implementation choice

No driver yet. Keep all 17 bits and compare OR against replacement. Treat fade rounding as provisional.
