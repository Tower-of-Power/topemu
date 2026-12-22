---
system: jaguar
component: "Bus errata"
question: "Which named retail Tom/Jerry revisions exhibit the documented OP preemption or short-grant errata?"
impact: medium
impact_note: "revision-specific failures under mixed-priority traffic."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2817 — OP preemption and short Jerry grants

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

Which named retail Tom/Jerry revisions exhibit the documented OP preemption or short-grant
errata?

## Why it matters

This affects revision-specific failures under mixed-priority traffic.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 136, 138 and 141 lists
these errata (official). The board applicability and observed timing remain open.

## How it could be settled

Check OP output while shifting a higher-ranked transfer around the fetch boundary. Capture
Jerry grant pulses during closely spaced ordinary requests on the same board revisions.

## Current implementation choice

Use the normal arbitration model until the affected board revisions and effects are
confirmed.
