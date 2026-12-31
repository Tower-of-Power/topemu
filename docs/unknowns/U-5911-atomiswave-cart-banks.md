---
system: arcade
component: "Atomiswave bank and socket boundaries"
question: "What do partially populated sockets return, and when does a bank write affect an already selected stream?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5911 — Bank and socket boundaries

## Question

What do partially populated sockets return, and when does a bank write affect
an already selected stream?

## Why it matters

A misplaced mirror can substitute an unrelated asset or header near a bank
edge.

## What the references say

M 97–236 inventories flash and mask positions. C 89–127,297–397 describes a
bank latch, but the array model cannot establish chip selects for all
populations.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Use known diagnostic patterns in distinct sockets. Compare the two sides of
each 8, 16, 32 and 128 MiB boundary, before and after bank writes, reselection
and reset.

## Current implementation choice

A DMA from a slot with no cartridge completes and reads `FF` in every byte; no
source states this. For partly populated boards, keep physical population
separate from archive fill. Use the C addressing model for populated data and
flag unverified holes.

A DMA from an absent socket or bank past the last populated byte stops before
the unit moves. A program DMA also stops where the ROMs that follow each other
from address 0 end, and at the data area at the latest. On a Type 1 board with
IC10 fitted, that includes IC10. It raises no error and no completion
interrupt. Any other gap reads the erased value.
