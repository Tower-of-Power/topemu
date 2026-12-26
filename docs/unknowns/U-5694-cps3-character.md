---
system: arcade
component: "CPS-3 Character DMA"
question: "How are table changes, run overruns, unknown commands and the last character RAM byte handled?"
impact: high
impact_note: "Excess pixels can overwrite the next character or make a damaged list run forever."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5694 — CPS-3 Character DMA

## Question

How are table changes, run overruns, unknown commands and the last character RAM byte handled?

## Why it matters

Excess pixels can overwrite the next character or make a damaged list run forever.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 1845–1886, 1904–1935, 1940–2008, 2011–2061] (single-source) checks output limits at different stages and references the expansion table in place.

## How it could be settled

Use short streams ending at a pair boundary and inside a run. Vary the table after selection, include count FF, and observe sentinel cells on both sides of the target and at wrap. Seek command documentation for other opcodes.

## Current implementation choice

No driver yet. Bound all transfers. Compare well-formed examples first and report unsupported commands.
