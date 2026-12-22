---
system: gba
component: banking
question: "What are the exact conflict edges after LDM^ without PC when Rn is banked, and what does a following MRS of SPSR read within the overlap?"
impact: unrated
impact_note: "A privileged handler can see or overwrite the wrong bank for R8–R14."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2601 — LDM user-bank conflict

- System — `gba`
- Impact — low
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

What are the exact conflict edges after LDM^ without PC when Rn is banked, and what does a following MRS of SPSR read within the overlap?

## Why it matters

A privileged handler can see or overwrite the wrong bank for R8–R14.

## What the references say

G1 uses elapsed clocks and ORs user and active bank reads, with an explicit unconfirmed CPSR/SPSR combination. G2 counts bus access/idle steps for its overlap.

## How it could be settled

Execute LDM^ followed by reads and writes of banked registers and SPSR at multiple bus wait costs. Seed unique values in each bank.

## Current implementation choice

The shared core writes the user bank without a conflict window. The GBA target uses the G1 window and register effects, including the provisional SPSR combination.
