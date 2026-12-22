---
system: jaguar
component: "CPU interrupt routing"
question: "When does IPL1 release or reassert across a level-2 acknowledge if two sources remain pending?"
impact: medium
impact_note: "back-to-back CPU interrupts when two Tom sources overlap."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2805 — IPL1 and interrupt acknowledge timing

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

When does IPL1 release or reassert across a level-2 acknowledge if two sources remain
pending?

## Why it matters

This affects back-to-back CPU interrupts when two Tom sources overlap.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 16–17, 121–122, 135
establishes the pending bits, resume write and vector (official). The board specification
records the unsettled assertion and release edges.

## How it could be settled

Assert two independent Tom interrupt sources and capture IPL1, CPU function codes and
INT1/INT2 writes. Compare both source-clear orders.

## Current implementation choice

Use the board's level-2 vector and independent source latches. Apply the bus specification's
INT2 priority rule.
