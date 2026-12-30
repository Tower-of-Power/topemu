---
system: arcade
component: "Wolf Unit DCS 8K latch"
question: "Which PM lanes and acknowledge strobes are wired at 3000–3003?"
impact: medium
filed_from: "[Midway sound](../research/midway-mk/README.md#44-midway-dcs-sound-board-cratestop-adsp21xx--cratestop-dcs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6473 — Wolf Unit program-space port

## Question

Do all four addresses select the same command and reply pair, and does a
program-space read release IRQ2 on the same edge as a data-space read?

## Why it matters

A read through this window could lose a pending host command.

## What the references say

The Midway MK study §4.4 (D 306–323, single-source) identifies a second
port on the 8K board. The wiring of the low PM lane is unverified.

## How it could be settled

Post walking bits, read each alias with PX preloaded and capture IRQ2,
the PM bus and the host reply during reads and writes.

## Current implementation choice

Use the upper 16 bits and the DM acknowledgement rules. Read the low
byte as zero. Leave these PM addresses open on 2K.
