---
system: arcade
component: "Atomiswave cartridge write capability"
question: "Which revisions permit in-system flash programming or contain other writable storage used by game software?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5912 — Cartridge write capability

## Question

Which revisions permit in-system flash programming or contain other writable
storage used by game software?

## Why it matters

Persisting every PIO write could alter immutable program media, while ignoring
a proven save would lose progress.

## What the references say

M 146–158,218–225,265–288 lists flash. C 306–310 and F4 224–228 leave
programming unfinished. S p. 22 (official) documents motherboard credit
storage.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Passively log write strobes and busy polling during normal operator changes and
power cycles. Compare changed-sector hashes separately from base SRAM and the
bank latch.

## Current implementation choice

No driver yet. Implement selector writes separately. Declare cartridge overlays only for
verified writable devices.
