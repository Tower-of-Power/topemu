---
system: arcade
component: "Atomiswave boot flash decoding and persistence"
question: "How are the IC23 and IC48 address lines, protected sectors and write cycles wired?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5902 — Boot flash decoding and persistence

## Question

How are the IC23 and IC48 address lines, protected sectors and write cycles
wired?

## Why it matters

A wrong sector boundary can corrupt boot code or lose operator settings.

## What the references say

M 66–82,500–503,841–850 reports two chip sizes and a repeated load destination.
F3 models a protected half. Neither is a schematic.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Identify the fitted part, trace address pins and observe firmware-initiated
writes and busy reads during Save and Exit. Compare only changed sector indices
across resets.

## Current implementation choice

The driver starts from IC23 and applies command writes to a copy of the dump.
That copy is part of a savestate. No save file holds it yet, so a cold boot
starts again from the dump. Only the battery SRAM has a file. Treat the F3
split as provisional and defer IC48 writes until its wiring is known.
