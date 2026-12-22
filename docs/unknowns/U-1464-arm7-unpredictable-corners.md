---
system: a2600
component: "ARM7TDMI unpredictable corners"
question: "Which of the note-18 behaviours (R15 as base or destination outside a branch, write-back into R15, S-bit write-back, invalid mode patterns, MSR writing T) are what the real ARM7TDMI does?"
impact: low
impact_note: "unreachable from compiled cartridge code."
filed_from: "the ARM core implementation (issue #418) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1464 — Unpredictable corners fixed by the public vectors

- System — `a2600`
- Impact — low
- Source keys and contract — ARM core implementation (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #418

## Question

Which of the behaviours listed in note 18 of the ARM header (R15 as base or destination outside a branch, write-back into R15, S-bit transfers with write-back, invalid CPSR mode patterns, MSR writing T, `MRS PC`, multiply or `SWP` reading R15 plus 12) are what the real ARM7TDMI does?

## Why it matters

They are unpredictable in the architecture manual, so no manual settles them, and cartridge code compiled from C never produces them. A GBA program that does would depend on the reference emulator.

## What the references say

The SingleStepTests ARM7TDMI vectors (generated from NanoBoyAdvance) fix each of them; the vector README itself lists write-back with R15 as a known weak area. Single-source; no second emulator or hardware check.

## How it could be settled

Cross-check with the second GBA emulator the M-GBA plan names, or a probe program on a GBA, one case at a time.

## Current implementation choice

The core reproduces the vectors (note 18) so the GBA contract (NanoBoyAdvance decides) holds. No A26 path depends on them.
