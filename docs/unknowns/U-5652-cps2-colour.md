---
system: arcade
component: "CPS-2 Colour output"
question: "Does the CPS-2 DAC follow the assumed intensity curve, and can legacy mask or control bits change the backdrop or visible pens?"
impact: medium
impact_note: "Fades, blanking and layer composition"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5652 — CPS-2 Colour output

## Question

Does the CPS-2 DAC follow the assumed intensity curve, and can legacy mask or control bits
change the backdrop or visible pens?

## Why it matters

A constant black border and a low-intensity colour are distinct signals. Reusing the CPS-1
priority pass can obscure objects.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[V 498, 2353–2360, 2542–2558, 2641–2680, 3081–3103] models brightness from a schematic
interpretation and forces black on CPS-2. [D 1044–1104] omits the CPS-1 high-pen pass. [M
42–66] compares a selected scroll with OBJ. None gives a voltage sweep.

## How it could be settled

Display fixed channel ramps at every intensity. Change BFF against unoccupied pixels and
toggle each legacy mask, A+22 D1 and scroll gate separately. Capture RGB against blank and
observe the affected pixels.

## Current implementation choice

Proposed for the first driver. Start with §5's integer scale, black backdrop, explicit
enables and no extra high-pen pass. Retain the original palette words for comparison.
