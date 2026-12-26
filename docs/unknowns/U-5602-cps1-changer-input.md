---
system: cps_changer
component: "CPS-1 Changer controls"
question: "How do both controller connectors map to home inputs and cabinet straps?"
impact: high
impact_note: "Six-button controls and starting a home game"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5602 — CPS-1 Changer controls

## Question

How do both controller connectors map to home inputs and cabinet straps?

## Why it matters

A swapped action can break six-button play. Treating action 5 as coin can add a false credit.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 4, [S 59–75] (single-source), gives pad order. [C] and [D 3694–3756] (single-source)
establish port type and numbered actions. They do not connect physical legends to numbers,
establish polling phase, or explain DIP and credit wiring.

## How it could be settled

With a stock adapter and identified game board, log latch, clock and controller data alongside
both input words and all DIP reads. Press each key separately on each port and repeat during
reset and start.

## Current implementation choice

No driver yet. Offer numbered bindings. Do not infer free play, a coin pulse or a fixed
face-button layout.
