---
system: arcade
component: "CPS-3 Cabinet expansion"
question: "Which I/O revisions connect the development inputs, serial port, lamps, volume and second coin counter?"
impact: medium
impact_note: "Operator tests and auxiliary controls can differ even with the same game."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5710 — CPS-3 Cabinet expansion

## Question

Which I/O revisions connect the development inputs, serial port, lamps, volume and second coin counter?

## Why it matters

Operator tests and auxiliary controls can differ even with the same game.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 306–322, 354–385, 1689–1695, 1750–1759, 2179–2246] (single-source) shows optional parts and two logical counters but only one counter in the edge pinout.

## How it could be settled

Compare service manuals and continuity on early and late boards. Exercise each switch and meter separately in service mode, recording latch phase, LED and volume response and CN3 activity.

## Current implementation choice

No driver yet. Expose established controls and retain raw outputs. Leave optional expansion disconnected until identified.
