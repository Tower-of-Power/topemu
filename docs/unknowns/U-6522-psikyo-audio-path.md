---
system: arcade
component: "Psikyo DAC and speaker wiring"
question: "Which DAC and serial pairs are populated per revision, and which mix reaches each speaker?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6522 — Psikyo DAC and speaker wiring

## Question

Which DAC and serial pairs are populated per revision, and which mix reaches each speaker?

## Why it matters

A uniform mono sum can hide missing output buses or exchange the PS4 players.

## What the references say

Single-source conflict. S:47,157,229,285 and D:27,67–71,103–109 disagree between YAC513
and YAC516. S:871–876 sums all channels. D:559–571 exchanges left and right when routing
the two heads. The PS3-V1 drawing has an HA13118 amplifier and a volume control
(S:154–205). No source gives the gain of the DAC or of the amplifier.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Read the device markings and trace digital input, clocks and amplifier connections. Route
one tone at a time to each serial channel and measure both speaker outputs before
clipping.

## Current implementation choice

`crates/top-ymf278b` delivers all three serial outputs in every frame. `Frame::mono` and
`Frame::sides` add them without limiting. `crates/top-arcade-psikyo-sh2` sends the mono sum,
limited to 16 bits, to the one speaker of a PS3-V1, PS5 or PS5V2 board and holds each frame
until the next. PS4 has two speakers. That of head 0 gets the sum of the right halves and that
of head 1 the sum of the left ones, as in the comparison, each limited to 16 bits. The left
channel of the host is the speaker of head 0. No DAC or filter is modelled. The level is our
choice: a full 16-bit sum is full scale of the host. Games may sound louder or quieter than in
MAME, which also has no level from a board.
