---
system: arcade
component: "Atomiswave cartridge checksum gate"
question: "When does the program checksum open the data ROMs, and what does a closed data ROM return?"
impact: low
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5913 — When the program checksum opens the data ROMs

## Question

When does the program checksum open the data ROMs, and what does a closed data
ROM return?

## Why it matters

A program that reads a record before its own transfer is complete, or that
starts a second program transfer, could see another result on the board. A
valid cartridge that the firmware loads in the normal order does not.

## What the references say

C 22–33 says that the gate array adds up the restored program bytes, nibbles
exchanged, while the program is transferred by DMA. The low eight bits must
equal the key, or the access to the data ROMs does not work. The header is
outside the sum. C does not model this. It does not say how the board knows
where the program starts and ends, what clears the sum, whether a PIO read or a
second transfer counts, or what the bus carries while the ROMs are closed.
F has no such check at run time.

See the [source key](../research/atomiswave/README.md#9-references).
C and F are `single-source` where cited.

## How it could be settled

On hardware, read a directory record before the program transfer, after half of
it, after all of it and after a second transfer of one unit. Repeat with one
program byte changed in a flash cartridge.

## Current implementation choice

TopEmu checks the sum once, when it loads the cartridge, over the range that the
header names. It refuses the set when the sum is not the key. A cartridge that
starts has its data ROMs open from reset.
