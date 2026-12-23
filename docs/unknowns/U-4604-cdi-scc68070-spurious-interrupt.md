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
mechanism (official, no detail).

## Current behaviour

`interrupts::Interrupts::write` raises nothing on a level change.
`Peripherals::refresh_requests` latches a pending bit again whenever the device condition is
still true.

## How to resolve

A test program on a real player; or the reference emulator's behaviour.
