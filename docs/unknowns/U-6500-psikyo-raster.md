---
system: arcade
component: "Psikyo raster clocks and phase"
question: "Which divider, totals, blanking edges and mode controls drive each raster, and do the PS4 heads share phase?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6500 — Psikyo raster clocks and phase

## Question

Which divider, totals, blanking edges and mode controls drive each raster, and do the PS4
heads share phase?

## Why it matters

The CPU budget, TGM2 pace, line writes and PS4 alignment depend on the actual field
boundary.

## What the references say

Single-source. S:185–186,250–251,313–314 lists 15.27 kHz, D:117–118 lists 15.68 kHz. Both
list 60 Hz. S:861–866 and D:543–557 imply 15.36 kHz. S:895–902 reports 16.165 kHz and
61.68 Hz but its 443 by 262 setup gives 16.1605 kHz. V:59–64 and W:15–28 suggest size
fields.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Count crystal edges between syncs and active colour markers across 1,000 fields on each
PCB. Capture both PS4 outputs together. Toggle candidate size bits in blank and in active
display.

## Current implementation choice

`crates/top-arcade-psikyo-sh2/src/profile.rs` keeps the reference ratios as labelled
comparison profiles: 60 Hz with 256 lines, and 443 dots by 262 lines for TGM2. They are not
measurements. Power-on is the entry to vertical blank, so the blank lines open each field
(`clock.rs`). Both PS4 heads share that phase.
