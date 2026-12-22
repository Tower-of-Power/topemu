---
system: a2600
component: "ARM7TDMI SWP"
question: "Does the ARM7TDMI assert LOCK during the read half of SWP as well as the write half?"
impact: low
impact_note: "only a bus with a second master observes it."
filed_from: "the ARM core implementation (issue #418) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1467 — SWP bus lock span

- System — `a2600`
- Impact — low
- Source keys and contract — ARM core implementation (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #418

## Question

Does the ARM7TDMI assert the LOCK output during the read half of `SWP` as well as the write half?

## Why it matters

A bus that arbitrates DMA or a second master uses LOCK to keep the pair indivisible. The architecture says the bus is locked across both halves.

## What the references say

The ARM header (recalled from the TRM) says the lock covers read and write. The public vectors flag only the write as locked. Single-source each.

## How it could be settled

Read the TRM bus timing for SWP first-hand (U-1460), or probe with a bus analyser.

## Current implementation choice

The core sets `lock` on both cycles of `SWP`; the vector test ignores the lock flag on the read.
