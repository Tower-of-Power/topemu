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
discusses padding.

## How it could be settled

Use a project-authored word ramp, guard both sides of RAM, request 2, 30, 32,
34 and 64 bytes with one and two blocks, then repeat at fixed source. Record
final cursor, progress, interrupt and the first word after each request.

## Current implementation choice

No NAOMI driver exists at filing. Start with aligned matching counts. Keep
both limits, the last partial burst and the comparison rounding rule visible
in traces.
