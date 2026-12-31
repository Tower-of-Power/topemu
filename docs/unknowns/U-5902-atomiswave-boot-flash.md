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

They also keep different parts of the chip. M 500–503 maps the whole 128 KiB as
a writable 29L001 and stores all of it for each set, with the firmware as its
first content. F3 (`nvmem.cpp:285–293,320–326,352–382`) refuses writes to the
lower 64 KiB and stores only the upper 64 KiB, in one file for each game. Both
files hold the plain bytes of the chip, firmware content included, and neither
names the firmware that it came from.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Identify the fitted part, trace address pins and observe firmware-initiated
writes and busy reads during Save and Exit. Compare only changed sector indices
across resets.

## Current implementation choice

The driver starts from IC23 and applies command writes to a copy of the dump.
That copy is part of a savestate. As in both references, each set has its own
file for it, beside the file of the battery SRAM.

The file holds only the bytes that differ from the dump, wherever they are, so
it does not depend on the F3 split. A bit marks each of them and its present
value follows. A XOR with the dump would give the firmware back where a sector
was erased, so the file has none. It names the dump by its SHA-256. A start
with another dump refuses the file and leaves it as it is.

Treat the F3 split as provisional: the driver does not protect the lower half.
Defer IC48 writes until its wiring is known.
