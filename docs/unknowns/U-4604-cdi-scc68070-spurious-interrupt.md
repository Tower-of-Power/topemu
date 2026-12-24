---
system: cdi
component: "SCC68070 interrupts"
question: "Under which exact condition does changing an interrupt level without resetting the pending bit cause a spurious interrupt, and does a still-true device condition latch again after a pending reset?"
impact: low
impact_note: "interrupt set-up sequences in drivers"
filed_from: "[SCC68070 interrupts](../../crates/top-scc68070/src/interrupts.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4604 — Spurious interrupt on a level change

## Question

Under which exact condition does changing an interrupt level without resetting the pending bit
cause a spurious interrupt, and does a still-true device condition latch again after a pending
reset?

## Why it matters

A driver that reprograms a level could take one interrupt more or less than on hardware.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §9 warns that changing a
level without writing the pending reset can cause a spurious interrupt and does not describe the
mechanism (official, no detail). Its Tables 45 and 47
add that the pending reset does not reset the interrupting status of the peripheral. MAME at
commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`, `src/devices/machine/scc68070.cpp:719-840`,
does not latch a condition again after a pending reset (medium).

## Current behaviour

`interrupts::Interrupts::write` raises nothing on a level change. A request latches when its
event happens, and a condition that stays true does not latch again.

## How to resolve

A test program on a real player; or the reference emulator's behaviour.
