---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "What is the shortest time between two writes to the BupChip port that the firmware still takes, does it queue commands, and how long after the falling edge does a command act?"
impact: low
impact_note: "Audible only as a shift of a few milliseconds, unless real software sends commands too fast."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3726 — BupChip command spacing and latency

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **low**

## Question

What is the shortest time between two writes to the BupChip port that the firmware still takes, does it queue commands, and how long after the falling edge does a command act?

## Why it matters

Two commands in quick succession, such as volume and play, could lose one on hardware. A fixed latency would shift music against the picture.

## What the references say

- Two writes per command and the falling edge are official (author's help file, "SOUPER Cartridges"). No minimum spacing is given.
- In the author's engine a command is a request that acts at the next 240 Hz tick, and the last request of one kind wins (official, `coretone.c` lines 93-150). The code between the port and those requests is firmware and is not published.
- The MiSTer core queues 32 commands and keeps up to 4,096 frames of audio ahead, about 85 ms (single-source, its own design).

## How it could be settled

On a cartridge, send pairs with shrinking distance and count the commands that act. Record the port strobe and the audio pin together to measure the delay.

## Current implementation choice

[The implementation](../../crates/top-a7800/src/bupchip/mod.rs) takes every falling edge at once, and the command acts at the next engine tick.
