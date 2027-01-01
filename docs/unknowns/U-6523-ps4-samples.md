---
system: arcade
component: "PS4 sample banking"
question: "Which sample addresses do the four selectors drive on single-ROM boards and what explains the Lode Runner checksum failure?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6523 — PS4 sample banking

## Question

Which sample addresses do the four selectors drive on single-ROM boards and what explains
the Lode Runner checksum failure?

## Why it matters

Both Lode Runner revisions can fail service diagnostics even when all media hashes match.

## What the references say

Single-source. D:33–47 reports 05A5 instead of 0BB0. D:244–260,293–299,505–512 initializes
four independent 1 MiB pages. D:737–781 shows the 8 MiB and 4 MiB single-device
populations.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Record nibble writes, Yamaha memory reads, address pins and chip enables during both
service checks. Test byte writes, invalid pages, reset defaults and a voice crossing a
bank change.

## Current implementation choice

No Psikyo driver yet. Use the four-window layout as a comparison. Never change the
checksum or the media to force a pass.
