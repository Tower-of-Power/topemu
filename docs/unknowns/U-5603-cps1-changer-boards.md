---
system: arcade
component: "CPS-1 Changer media"
question: "Which home program revisions and graphics decoders were shipped?"
impact: medium
impact_note: "Identifying home boards without aliasing arcade programs"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5603 — CPS-1 Changer media

## Question

Which home program revisions and graphics decoders were shipped?

## Why it matters

Identifying home boards without aliasing arcade programs depend on this behaviour.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 7, [D 14463–14467, 15183–15188] and [V 2013–2016] (single-source), support a candidate
SFZ63B mapping. The PAL attribution is indirect. The inventory does not identify separate home
sets for Final Fight, Captain Commando or Knights of the Round.

## How it could be settled

Record PCB and PAL markings and program hashes from identified home units. Check graphics chip
selects on both sides of each bank boundary, then compare with the arcade recipe.

## Current implementation choice

No driver yet. Keep the SFZ63B assignment provisional. Do not equate an arcade set with a home
release by title.
