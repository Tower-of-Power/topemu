---
system: jaguar
component: "OP timing"
question: "Where are bus grants, the pass deadline and GPU release sampled?"
impact: high
impact_note: "trace DRAM strobes, GPU IRQ3 and OBF against both display-start edges."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2835 — Jaguar OP bus stalls and pass deadline

- System — `jaguar`
- Impact — high
- Source and contract — [OP spec](../../crates/top-tom/src/op.rs), quirks 1, 5 and 6

## Question

Which edges start or stop individual OP transfers, and what happens to a
pending GPU continuation or partially written object when HDB ends the pass?

## Current implementation choice

Prefetch one image phrase while plotting the current phrase. Use shared DRAM
timing, retain OP priority through a bitmap's local work when RELEASE is clear,
and allow arbitration during GPU suspension. Each HDB revokes the old pass
before tied effects. A posted request without a grant is withdrawn. A granted
beat keeps its reserved time, then expires without further effects. Earlier
beats from a split writeback remain committed. Fixed objects advance DATA and
decrement HEIGHT one row per pass, including in interlace, following the
reference policy described in the OP spec.

## How it could be settled

Correlate DRAM strobes, GPU IRQ3, OBF, line-buffer writes and both HDB edges
with split writeback, RELEASE changes, page misses and interlaced timing.
