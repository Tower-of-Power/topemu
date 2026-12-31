---
system: arcade
component: "NAOMI G1 transfer length"
question: "What reaches RAM when cartridge count, Holly length and available words disagree?"
impact: high
impact_note: "Boot copies and memory corruption beyond a requested range"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5842 — NAOMI G1 transfer length

## Question

What reaches RAM when cartridge count, Holly length and available words
disagree?

## Why it matters

A short boot copy can leave part of a header stale or overwrite the next
structure. The first read after DMA also exposes whether padding consumed more
input.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[B 21–36,105–125] describes block units and a fixed address mode but does not
enforce the count in the model. [G 117–159] rounds short lengths and also
discusses padding. It fills the rest of the range with zeros when the source
ends. Its comment says that one known game needs the tail of an uneven length.

The Flycast revision of the pinned references rounds the Holly length up to 32
bytes (`core/hw/naomi/naomi.cpp:122`). It stores the cartridge count and does
not limit a transfer with it either.

## How it could be settled

Use a project-authored word ramp, guard both sides of RAM, request 2, 30, 32,
34 and 64 bytes with one and two blocks, then repeat at fixed source. Record
final cursor, progress, interrupt and the first word after each request.

## Current implementation choice

The Holly length alone sets the end of a transfer. The cartridge count at
`+0x14` is stored and reads back, and limits nothing.

The G1 channel of `top-holly` moves whole units of 32 bytes and ignores bits 4
to 0 of the length, as the Dreamcast register does. So a length that is not a
multiple of 32 loses its tail here, and both references move it. A length from
1 to 31 is taken as 0, which is the maximum. This difference is open.

A source past the last ROM gives all ones, and the transfer goes on to its
end. The references give zeros there.
