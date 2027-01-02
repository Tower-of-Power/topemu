---
system: arcade
component: "Psikyo display fetch boundaries"
question: "When are descriptors, lists, register groups, row parameters, zoom and colours sampled for each output?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6504 — Psikyo display fetch boundaries

## Question

When are descriptors, lists, register groups, row parameters, zoom and colours sampled for
each output?

## Why it matters

One field of skew moves objects relative to backgrounds. A mid-line save must preserve
already fetched state.

## What the references say

Single-source. V:821–858,873–901,1091–1097 captures evaluated descriptors at blank but
reads scale and alpha later. F:789–805 buffers 16 KiB after rendering. D:140–147 and
W:59–75 consult RAM per head. These are software choices.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Move one write at a time through the blank and active intervals. Use alternating rows and
palette markers. Observe the first changed pixel and field on both heads with a
synchronized capture.

## Current implementation choice

`crates/top-arcade-psikyo-sh2/src/video.rs` copies the first 16 KiB of the object banks at the
entry to vertical blank. Other banks, colours, zoom and control are live. The copy costs no bus
time. `src/paired.rs` does the same for PS4: it copies the descriptors and the list, 14 KiB,
for both heads at once. Colours, attenuation, flips and the colour behind the objects are live.
