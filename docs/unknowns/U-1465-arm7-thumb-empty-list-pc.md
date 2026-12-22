---
system: a2600
component: "ARM7TDMI Thumb block transfer"
question: "After Thumb POP {} and LDMIA with an empty list, is bit 0 of the loaded PC kept in R15?"
impact: low
impact_note: "no compiler emits it."
filed_from: "the ARM core implementation (issue #418) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1465 — Thumb empty-list loads of PC

- System — `a2600`
- Impact — low
- Source keys and contract — ARM core implementation (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #418

## Question

After Thumb `POP {}` and `LDMIA Rn!, {}` (empty list, which transfers R15), is bit 0 of the loaded PC kept in R15?

## Why it matters

It decides the value of R15 after an instruction that no compiler emits.

## What the references say

The public vectors keep bit 0 of the loaded value in R15 for these cases only; every other Thumb PC load drops it. Single-source.

## How it could be settled

Probe on hardware or against a second emulator.

## Current implementation choice

The core drops bit 0 like every other Thumb PC write. The vector test skips these cases.
