---
system: arcade / cps_changer
component: "CPS-1 Bus decode"
question: "Which mirrors, reset values and undriven bus values occur on original boards?"
impact: medium
impact_note: "CPU probes and invalid GFX pointers"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5600 — CPS-1 Bus decode

## Question

Which mirrors, reset values and undriven bus values occur on original boards?

## Why it matters

A startup probe can read the wrong value. An invalid base must never escape allocated RAM.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Sections 3 and 5, [D 597–662] and [V 2119–2132, 2590–2596] (single-source), describe a 192 KiB
aperture, 18-bit video addressing and assumed initial bases. This leaves 64 KiB without known
backing. The Z80 select logic may also alias addresses outside the listed RAM.

## How it could be settled

On a named stack, log reset and data strobes, change the preceding bus word, read holes with
each lane and select a video base just outside RAM with a synthetic pattern in the last valid
page.

## Current implementation choice

No driver yet. Bound memory access to populated space. Keep reset defaults and open-bus
handling provisional.
