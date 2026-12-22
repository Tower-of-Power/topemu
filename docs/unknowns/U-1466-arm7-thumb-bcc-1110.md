---
system: a2600
component: "ARM7TDMI Thumb branch"
question: "Is the Thumb conditional branch with condition 1110 undefined or an always-taken branch on the ARM7TDMI?"
impact: low
impact_note: "no compiler emits it."
filed_from: "the ARM core implementation (issue #418) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1466 — Thumb conditional branch with condition 1110

- System — `a2600`
- Impact — low
- Source keys and contract — ARM core implementation (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #418

## Question

Is the Thumb format-16 branch with condition 1110 an undefined instruction or an always-taken branch on the ARM7TDMI?

## Why it matters

The ARM header said undefined (condition 1110 is reserved, 1111 is SWI); the public vectors execute it as an always-true branch.

## What the references say

SingleStepTests ARM7TDMI `v1/thumb_undefined_bcc` (generated from NanoBoyAdvance): the branch is taken with a normal offset and no exception. Architecture manuals (recalled, not opened): permanently undefined on later cores. Single-source.

## How it could be settled

Probe on a GBA or LPC2103 with an exception handler installed.

## Current implementation choice

The core takes the branch (condition 1110 is true), following the vectors.
