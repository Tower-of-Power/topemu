---
system: jaguar
component: "Tom PIT"
question: "Which counter bits can be read and when do byte or word writes restart phase?"
impact: medium
impact_note: "trace PIT readback and GPU/CPU IRQ during writes around expiry."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2841 — Tom PIT phase and readback

- System — `jaguar`
- Impact — medium
- Source and contract — [Tom OP and video](../../crates/top-tom/src/op.rs)

## Question

Which counter bits can be read and at which edge do byte and word writes load the counters?

## What the references say

The manual documents two write-only reloads. The OP spec records reference counter reads and the restart behavior on either reload write.

## Current implementation choice

Read the reference countdown representation. Sample expiry from old reloads before a same-edge MMIO write, then restart with the merged byte lanes.

## How it could be settled

Capture reads and timed GPU and CPU interrupts around byte and word writes before, on and after expiry.
