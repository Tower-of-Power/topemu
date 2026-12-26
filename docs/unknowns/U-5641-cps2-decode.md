---
system: arcade
component: "CPS-2 Address decode"
question: "Which aliases, unpopulated banks and startup values are observable on a production stack?"
impact: medium
impact_note: "Diagnostics and empty-socket behaviour"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5641 — CPS-2 Address decode

## Question

Which aliases, unpopulated banks and startup values are observable on a production stack?

## Why it matters

A spurious mirror can turn a harmless write into a video or sound operation. A bank selector
can address more bytes than the fitted program supplies.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 641–646, 1339–1362, 1809–1813, 8650–8652] maps narrow windows and ignores 8040A0. [J
190–201] selects wider address classes. [V 1594–1605, 2119–2133] assumes scroll banking and
masks base addresses beyond populated GFX RAM. [C 466–477] tests region size only. None
establishes physical pull levels.

## How it could be settled

Compare chip selects and lane activity across the defined windows and aliases. Vary the
previous bus value, bank, populated sockets and reset type. Observe 8040A0 on startup and
probe graphics addresses at population boundaries.

## Current implementation choice

Proposed for the first driver. Use §3's explicit windows, zero volatile RAM at cold start
and preserve recipe fill in empty ROM spans. Use all ones for unassigned reads, ignore
unassigned writes and return transparent pens for missing graphics. Flag these assumptions
in tests.
