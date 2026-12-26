---
system: arcade
component: "CPS-2 EEPROM population"
question: "Which 93C46 sites participate in operator storage, and what are their read continuation and busy timings?"
impact: medium
impact_note: "Service settings and cold-start persistence"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5642 — CPS-2 EEPROM population

## Question

Which 93C46 sites participate in operator storage, and what are their read continuation and
busy timings?

## Why it matters

Assuming that every package is an independent save device can corrupt cabinet settings. A
polling loop can observe an early completion.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 115–116, 265, 371, 409, 541, 1459–1476, 1835] lists several sites and models one ×16
device. [E 55–76] distinguishes manufacturer behaviour from cartridge-specific read and busy
choices. The installed part's board timing remains unknown.

## How it could be settled

Identify markings and trace CS, SK, DI and DO at each populated site during service changes.
Time a write and erase, continue clocking across the last word and distinguish warm reset
from loss of power.

## Current implementation choice

Proposed for the first driver. Expose one 128-byte ×16 array. Start write protected and use
sequential reads as a provisional generic part profile. Keep durations configurable by
fitted part and busy state in emulated time.
