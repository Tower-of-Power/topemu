---
system: arcade
component: "CPS-3 SIMM flash"
question: "Which flash variants, address aliases, program rules and busy responses occur on populated SIMMs?"
impact: high
impact_note: "Flash polling or a torn erase can prevent installation and corrupt the next boot."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5683 — CPS-3 SIMM flash

## Question

Which flash variants, address aliases, program rules and busy responses occur on populated SIMMs?

## Why it matters

Flash polling or a torn erase can prevent installation and corrupt the next boot.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 209–223, 313–337, 2168, 2432–2471] and [F 547–568, 640–736, 926–958] (single-source) describe 29F016A, a programming strobe and simplified writes. [J 299–309, 477–488] corroborates related AMD geometries only.

## How it could be settled

Check package markings and matching datasheets. Capture strobes and polling during a normal installation. On spare blank parts test zero-to-one attempts, sector boundaries, reset during busy and the role of 07FF0048.

## Current implementation choice

No driver yet. Use the 29F016A population for comparison. Leave 29F032 profiles unassigned pending evidence.
