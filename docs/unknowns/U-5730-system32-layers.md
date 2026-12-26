---
system: arcade
component: "System 32 Layer addressing"
question: "What precision, window bounds and sampling phase govern zoom, row lookup and opaque pen zero?"
impact: medium
impact_note: "Roads, the boxing ring and foreground windows expose single-pixel errors."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5730 — System 32 Layer addressing

## Question

What precision, window bounds and sampling phase govern zoom, row lookup and opaque pen
zero?

## Why it matters

Roads, the boxing ring and foreground windows expose single-pixel errors.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [V 10–33, 742–749, 927–931] raises flip, opacity and centring
problems. [V2 141–148, 661–736, 793–801, 873–885, 1061–1102] adds per-line windows and a
tile qualifier but still questions centre width.

## How it could be settled

Use an asymmetric grid and move centres through signed boundaries on either side of unity.
Toggle name bit 13, flip, one-line windows and register writes across active scan. Compare
the first changed dot.

## Current implementation choice

No driver yet. Use the newer two-condition opacity and line windows with the documented
provisional centre precision. Keep timing assumptions visible in tests.
