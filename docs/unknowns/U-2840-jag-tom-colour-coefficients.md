---
system: jaguar
component: "Tom colour"
question: "What are the exact CRY coefficients, multiplier rounding and mixed-mode output bits?"
impact: medium
impact_note: "capture digital RGB for all chroma indices and intensity extremes."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2840 — Tom digital colour coefficients

- System — `jaguar`
- Impact — medium
- Source and contract — [Tom OP and video](../../crates/top-tom/src/op.rs)

## Question

What are the exact CRY coefficients and rounding, mixed RGB green bits, and mode 2 direct-output ordering?

## What the references say

The OP spec records RGB16 wiring and the pinned CRY spectrum. Reference output differs in the intensity divisor, some coefficients and mixed-green treatment.

## Current implementation choice

Use the OP spec reference spectrum and zero-fill RGB expansion for presentation profile `jag-cry-rgb/1`. Retain native words and mark fields that sample direct-output mode incomplete.

## How it could be settled

Record digital RGB across all chroma indices, multiple intensities, tagged mixed words and direct-output mode.
