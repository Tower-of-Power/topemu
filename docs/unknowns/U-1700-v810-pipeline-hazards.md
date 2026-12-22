---
system: pcfx
component: "Pipeline readiness and pairing"
question: "Which producer/consumer pairs delay issue, and how do bus activity and instruction alignment affect that delay?"
impact: high
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1700 — Pipeline readiness and pairing

- System — `pcfx`
- Impact — high
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Which producer/consumer pairs delay issue, and how do bus activity and instruction alignment affect that delay?

## Why it matters

CPU/board synchronization depends on the spacing of flag branches and address-dependent loads.

## What the references say

NEC Architecture §5.4 gives no-hazard minima and load/store pairing. Mednafen 1.32.1 accurate uses operation classes (single-source). FE_game hwtest4 page 3 timed flag and load-address dependencies on a retail PC-FX (hw-measured), but the individual readiness timestamps are a PCFXemu fit.

## How it could be settled

Run a cache-hot matrix of flag producer/consumer pairs and ALU/load/store base dependencies, with 0–4 independent operations and varying alignment.

## Current implementation choice

Use §4's reference class-based timing. Preserve instruction and bus ordering at boundaries, and use the measured cases as independent comparisons.
