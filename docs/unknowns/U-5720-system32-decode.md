---
system: arcade
component: "System 32 Bus decode and retention"
question: "Which reads change at D80000, what drives unused lanes and which storage survives loss of power?"
impact: high
impact_note: "Boot diagnostics, service settings and calibration depend on the distinction."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5720 — System 32 Bus decode and retention

## Question

Which reads change at D80000, what drives unused lanes and which storage survives loss of
power?

## Why it matters

Boot diagnostics, service settings and calibration depend on the distinction.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 44–63, 199, 330–337, 404–407, 864–872, 1144–1189, 2250–2261]
shows batteries and both 93C45 and 93C46 markings. Its changing read value, ignored writes
and high unmapped reads do not identify a generator or backup rail.

## How it could be settled

Identify the EEPROM and trace its selects, ready time and supply. Compare unused-lane reads
after opposite bus patterns and repeated D80000 reads and writes across resets. Check
retention with synthetic RAM markers on a lab board.

## Current implementation choice

No driver yet. Persist the serial array only. Use the 64-word model, high holes and
deterministic trace fixtures for the changing port. Leave software requiring an
unidentified generator unverified.
