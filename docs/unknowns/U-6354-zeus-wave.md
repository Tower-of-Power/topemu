---
system: arcade
component: "Midway Zeus — Zeus 1 wave addressing"
question: "Which aliases and carry rules apply at wave boundaries and during simultaneous access?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6354 — Zeus 1 wave addressing

## Question

Which aliases and carry rules apply at wave boundaries and during simultaneous
access?

## Why it matters

A lost address carry can corrupt the next model, palette or displayed page.

## What the references say

V 87–144,201–223,649–697 folds several address formats but increments the raw
host address. It supplies no arbiter timing.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Write unique lane patterns to adjacent rows around column 511 and the final
row. Compare auto-step with explicit addressing while scanning and fetching
from the same bank.

## Current implementation choice

No Zeus driver yet. Keep expanded, compact and texture decodes separate. Bound
every access and record unresolved aliases.
