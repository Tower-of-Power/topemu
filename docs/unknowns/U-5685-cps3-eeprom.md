---
system: arcade
component: "CPS-3 Settings EEPROM"
question: "How are word writes, erase, ready state and byte lanes translated to 93C46 cycles?"
impact: medium
impact_note: "Operator settings, including the wide mode, must survive a restart without disturbing adjacent words."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5685 — CPS-3 Settings EEPROM

## Question

How are word writes, erase, ready state and byte lanes translated to 93C46 cycles?

## Why it matters

Operator settings, including the wide mode, must survive a restart without disturbing adjacent words.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 292–294, 1697–1746, 2267–2271, 2502] (single-source) reports an x8 part, a word latch, a possible erase command, zero status and a zero-filled default.

## How it could be settled

Correlate serial select, clock, data and CPU strobes while saving two adjacent settings. Measure busy time, readback after reset and the factory image convention.

## Current implementation choice

No driver yet. Model latch and data separately. Keep the zero-filled comparison image provisional.
