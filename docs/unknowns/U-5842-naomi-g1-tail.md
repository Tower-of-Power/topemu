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

Sega's *Dreamcast / `Dev.Box` System Architecture* (§8.4.1.3) gives the length
of this channel in bytes: 1 is one byte, and the basic unit is 32 bytes. For
reads of the GD-ROM it fills the part of the last unit past the length with
zeros (§2.6.3, §4.1.1.2). This is `official`, and settles the number of units.
The manual describes the Dreamcast, so the contents of that part stay open for
a cartridge.

Each source below is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[B 21–36,105–125] describes block units and a fixed address mode but does not
enforce the count in the model. [G 117–159] rounds an even length up and sends
the next bytes of the board. It fills the rest of the range with zeros when the
source ends. Its comment names both possibilities, more data or zeros, and says
that one known game needs one of them.

The Flycast revision of the pinned references rounds the Holly length up to 32
bytes and sends the next bytes too (`core/hw/naomi/naomi.cpp:122`). It stores
the cartridge count and does not limit a transfer with it either.

## How it could be settled

Use a project-authored word ramp, guard both sides of RAM, request 2, 30, 32,
34 and 64 bytes with one and two blocks, then repeat at fixed source. Record
final cursor, progress, interrupt and the first word after each request.

## Current implementation choice

The Holly length alone sets the end of a transfer. The cartridge count at
`+0x14` is stored and reads back, and limits nothing.

The G1 channel of `top-holly` keeps all 25 bits of the length and moves whole
units, so 1 to 32 bytes move one unit and 33 move two. The board fills the part
of the last unit past the length with its next bytes, as both references do,
and the next transfer goes on after them. A Dreamcast disc gives zeros there
and keeps its bytes, as the manual says. What a cartridge really sends there is
open.

A source past the last ROM gives all ones, and the transfer goes on to its
end. The references give zeros there.
