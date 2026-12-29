---
system: arcade
component: "Atomiswave address images and reset reads"
question: "Which area images, access widths and Holly reset values survive the change to ROMEO and the later Sega board?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5901 — Address images and reset reads

## Question

Which area images, access widths and Holly reset values survive the change to
ROMEO and the later Sega board?

## Why it matters

POST and homebrew can distinguish a mirror, a timeout and an open bus.

## What the references say

M 497–550 maps more VRAM images but fewer area 0 images than F2 and the DC
comparison T1. F1–2 mask wave RAM to 2 MiB. T2 documents retail CORE defaults
only.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Log cold ID, revision, SPG and RTC reads. Use distinct RAM sentinels through
both CPUs and both VRAM views. Compare adjacent images and the unassigned
ranges with fixed prior bus data and IRQ logging.

## Current implementation choice

No driver yet. Use §2's explicit windows and comparison choices. Preserve width, alias and
hole events in traces.
