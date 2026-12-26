---
system: arcade
component: "CPS-3 Raster geometry"
question: "How many active dots and which latch edges define wide mode and the transition between modes?"
impact: high
impact_note: "One cropped column or an accumulating half-dot error affects every wide frame."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5690 — CPS-3 Raster geometry

## Question

How many active dots and which latch edges define wide mode and the transition between modes?

## Why it matters

One cropped column or an accumulating half-dot error affects every wide frame.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 507–552, 1086–1098] (single-source) gives a width of 495 by subtraction. [D 2490–2497] (reported hardware measurements) calls the mode 496. [B 7–18] identifies the operator setting.

## How it could be settled

Capture pixel clock, blanking, sync and alternate line lengths across both settings on 2nd Impact. Count active transitions and locate the first frame with the new geometry.

## Current implementation choice

No driver yet. Keep register width and nominal 496-dot mode distinct. Use the same rational line period for both.
