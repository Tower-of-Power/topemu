---
system: arcade
component: "Midway Zeus — Invasion optical detection"
question: "Which beam interval and light threshold latch each gun and how do rearm and offscreen reload behave?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6365 — Invasion optical detection

## Question

Which beam interval and light threshold latch each gun and how do rearm and
offscreen reload behave?

## Why it matters

The second Zeus 1 cabinet needs an optical event, including misses, for usable
play.

## What the references say

I pp. 5,28–30 establishes the gun kit and diagnostics. B 767–844,1093–1098
models repeated IRQ windows and horizontal extremes.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Move a bright stripe across a dark field while capturing detector outputs,
INT3 and both acknowledgement bits. Repeat mirrored, both guns firing and
outside the tube.

## Current implementation choice

No Zeus driver yet. Schedule independent beam-relative detectors. Keep the
reference window as a comparison stimulus.
