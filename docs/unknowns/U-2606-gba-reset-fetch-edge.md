---
system: gba
component: reset timing
question: "How many clocks elapse from reset release to the first observable BIOS fetch on AGB, and what clock origin is visible to the board timers?"
impact: unrated
impact_note: "This changes the timestamp of initial bus activity and timing probes taken around reset."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2606 — Reset to first fetch

- System — `gba`
- Impact — low
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

How many clocks elapse from reset release to the first observable BIOS fetch on AGB, and what clock origin is visible to the board timers?

## Why it matters

This changes the timestamp of initial bus activity and timing probes taken around reset.

## What the references say

G1 initializes dummy pipeline slots and begins with an N fetch at zero. G2 explicitly advances two internal clocks before the reset pipeline reload.

## How it could be settled

Capture reset release and first BIOS fetch on hardware and correlate the first software-visible timer edge.

## Current implementation choice

Start the CPU cycle trace with the G1 N/S reset refill, with the board reset epoch tracked independently.
