---
system: arcade
component: "CPS-1 cabinet DIP banks"
question: "Which settings and factory positions correspond to each DIP switch on the M1 cabinet revisions?"
impact: medium
impact_note: "Operator controls, game difficulty and pricing"
filed_from: "[CPS-1 controls](../research/cps1/README.md#4-controls-and-settings)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5604 — CPS-1 cabinet DIP labels and factory settings

## Question

Which individual and grouped switches in banks A, B and C control each
option on `ffight`, `sf2`, `sf2ee`, `sf2ue` and `sf2ce`? Which positions
did Capcom recommend for each territory and revision?

## Why it matters

A named preset could change credit handling, difficulty or service mode
on a revision whose switches have different meanings.

## What the references say

The [board research](../research/cps1/README.md#3-bus-maps) §§3–4
(single-source, [D] lines 597–662 and 849–888) locates the three cabinet
bytes. It does not establish a complete revision-by-revision list of
factory settings. The Changer's three high bytes are separate evidence.

## How it could be settled

For M2, identify the Capcom operator manual for each PCB and territory.
Compare the switch chart with the service screen and the input port
readings while toggling one switch at a time, including grouped fields.

## Current implementation choice

Keep all 24 cabinet bits available as raw switches. Model an open switch
as high and use all switches open as the initial configuration. This is
a neutral starting position, with no claim about factory settings.
